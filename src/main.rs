//! ZECTRIX Note 4 像素宠物（WorkBuddy 版）。
//!
//! 复用 zectrix-agent-pet 的状态模型、布局与音效逻辑，把原来的 Hub 运行时替换为
//! 本机光栅化 + zectrix-sdk 局域网直连，并把 Codex 会话跟随换成 WorkBuddy 跟随。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};
use ai_desktop_pet::{
    device, layout,
    model::{Event as TaskEvent, Model, Settings as PetSettings, Status, Task},
    raster::{self, Fonts},
    sound,
    sprite::Skin,
    uia, voice,
    workbuddy::{open_readonly_db, Watcher},
};
use zectrix_sdk::{Device, ImageFormat};

fn now() -> i64 {
    chrono::Local::now().timestamp()
}

fn data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    let dir = base.join("zectrix-ai-desktop-pet");
    // 从更名前的 zectrix-workbuddy-pet 升级上来时把用户数据搬过来（只复制、不删源），
    // 这样设置、任务历史与录音不会因为换目录而丢。已有新目录就不动。
    if !dir.join("state.json").exists() {
        let old = base.join("zectrix-workbuddy-pet");
        if old.join("state.json").is_file() {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::copy(old.join("state.json"), dir.join("state.json"));
            copy_dir_best_effort(
                &old.join("out").join("recordings"),
                &dir.join("out").join("recordings"),
            );
        }
    }
    dir
}

/// 递归复制旧目录里的用户数据（目前是录音）；失败不影响主流程。
fn copy_dir_best_effort(from: &Path, to: &Path) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    let _ = std::fs::create_dir_all(to);
    for entry in entries.flatten() {
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_dir_best_effort(&src, &dst);
        } else if src.is_file() {
            let _ = std::fs::copy(&src, &dst);
        }
    }
}

fn state_path() -> PathBuf {
    data_dir().join("state.json")
}

fn out_dir() -> PathBuf {
    data_dir().join("out")
}

fn workbuddy_root() -> PathBuf {
    if let Ok(p) = std::env::var("PET4_WORKBUDDY_ROOT") {
        return PathBuf::from(p);
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".workbuddy").join("projects")
}

/// tasklist `/FO CSV` 输出里是否列着 WorkBuddy 主进程。
/// 5.13.2 起主程序改名为 `WorkBuddy-app.exe`，旧版仍是 `WorkBuddy.exe`，两个都认；
/// 名字里带 workbuddy 的插件辅助进程（workbuddy-cu / workbuddy-cua）不算。
fn workbuddy_process_listed(csv: &str) -> bool {
    csv.lines().any(|line| {
        let name = line
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .to_ascii_lowercase();
        name == "workbuddy.exe" || name == "workbuddy-app.exe"
    })
}

/// 本机是否还有 WorkBuddy 在跑。只看进程名，不读任何对话内容。
fn workbuddy_running() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("tasklist")
            .args(["/NH", "/FO", "CSV"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        match out {
            Ok(o) => workbuddy_process_listed(&String::from_utf8_lossy(&o.stdout)),
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 豆包工作窗口还在不在。只看窗口标题，不建可访问性树（几毫秒）。
/// 用户可能只开豆包、不开 WorkBuddy：待命和占用都不能只认 WorkBuddy 进程。
fn doubao_running() -> bool {
    ai_desktop_pet::uia::window_title_matching("豆包工作").is_some()
}

// 路径解析统一走 lib::autostart，后台的开机自启开关用的也是这份，避免两处写法漂移。
fn startup_dir() -> Option<PathBuf> {
    ai_desktop_pet::autostart::startup_dir()
}

fn autostart_entry() -> Option<PathBuf> {
    ai_desktop_pet::autostart::entry_path()
}

fn watch_script() -> PathBuf {
    data_dir().join("watch.cmd")
}

/// 自启、计划任务统一指向这份副本：`target\release` 会被 `cargo clean` 抹掉，
/// 拿构建目录当安装目录，早晚会出现「自启项还在、exe 没了」的静默失效。
fn guard_bin() -> PathBuf {
    data_dir().join("bin").join("ai-desktop-pet.exe")
}

fn heartbeat_path() -> PathBuf {
    data_dir().join("daemon.hb")
}

fn lock_path() -> PathBuf {
    data_dir().join("daemon.lock")
}

fn supervise_heartbeat_path() -> PathBuf {
    data_dir().join("watchdog.hb")
}

/// 停用标记：`autostart off` 时先落这个文件，`watch.cmd` 的循环看到它就退出。
/// 否则 `off` 杀掉守护后，那个每 10 秒重启一次的批处理还会把它拉回来。
fn stop_flag() -> PathBuf {
    data_dir().join("stopped.flag")
}

/// 心跳多久算新鲜。守护每 5 秒写一次，留 4 倍余量，避免一次磁盘抖动误判为死。
const HEARTBEAT_FRESH: i64 = 20;

/// 看门狗 10 秒一次检查，留同样的余量。
const SUPERVISE_FRESH: i64 = 40;

/// 心跳文件内容：第一行 PID，第二行时间戳。
fn parse_heartbeat(text: &str) -> Option<(u32, i64)> {
    let mut it = text.lines();
    let pid = it.next()?.trim().parse().ok()?;
    let ts = it.next()?.trim().parse().ok()?;
    Some((pid, ts))
}

fn write_heartbeat() {
    let body = format!("{}\n{}", std::process::id(), now());
    // 心跳写失败不影响推送：它只用于「有没有守护在跑」的判断。
    let _ = std::fs::write(heartbeat_path(), body);
}

fn write_supervise_heartbeat() {
    let body = format!("{}\n{}", std::process::id(), now());
    let _ = std::fs::write(supervise_heartbeat_path(), body);
}

/// 心跳是否够新。这条路径被看门狗每 10 秒走一次，所以不查进程表——
/// 只看时间戳，避免每 10 秒拉起一次 tasklist。真正的「进程还在不在」由
/// `daemon.lock` 里的 PID 在启动时判定。
fn heartbeat_fresh(path: &Path, fresh: i64) -> Option<(u32, i64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (pid, ts) = parse_heartbeat(&text)?;
    (now() - ts <= fresh).then_some((pid, ts))
}

fn guard_alive() -> bool {
    heartbeat_fresh(&heartbeat_path(), HEARTBEAT_FRESH).is_some()
}

fn supervise_alive() -> bool {
    heartbeat_fresh(&supervise_heartbeat_path(), SUPERVISE_FRESH).is_some()
}

/// 更严格的一份判断：心跳新鲜 **且** 该 PID 确实是本程序。
/// 给一次性命令用（`autostart on/status`、`ensure`）——这些场景几十毫秒不算贵，
/// 但结论必须准：刚被结束的进程心跳还会新鲜 20 秒，只看心跳会误报「在运行」。
fn process_running(path: &Path, fresh: i64) -> bool {
    match heartbeat_fresh(path, fresh) {
        Some((pid, _)) => pid_is_ours(pid),
        None => false,
    }
}

fn guard_running() -> bool {
    process_running(&heartbeat_path(), HEARTBEAT_FRESH)
}

fn supervise_running() -> bool {
    process_running(&supervise_heartbeat_path(), SUPERVISE_FRESH)
}

/// 该 PID 是否确实是本程序。只在启动抢锁与 `autostart off` 时调用，频率很低，
/// 所以用 tasklist 而不是引入更多 Win32 依赖。
#[cfg(windows)]
fn pid_is_ours(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(out) = std::process::Command::new("tasklist")
        .args(["/NH", "/FI", &format!("PID eq {pid}")])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return false;
    };
    String::from_utf8_lossy(&out.stdout)
        .to_ascii_lowercase()
        .contains("ai-desktop-pet.exe")
}

#[cfg(not(windows))]
fn pid_is_ours(_pid: u32) -> bool {
    false
}

/// 把锁写盘：`autostart off` 和状态查询靠它找 PID。互斥体本身不依赖这个文件。
fn write_lock_file() {
    let _ = std::fs::write(
        lock_path(),
        format!("{}\n{}", std::process::id(), now()),
    );
}

/// 抢占单实例锁：同一时刻只允许一份守护连设备。
///
/// Windows 上必须用内核互斥体，不能「读 lock → 写 lock」：`ensure` 拉起守护的
/// 同一秒，看门狗的第一拍也可能拉起一份，两个进程都读到空 lock、都写、都往下跑。
/// 两份守护共用一台设备时只能互相抢连接——设备端看到的是「连上又断开」，
/// 日志里是刷不完的「设备忙碌」。互斥体由内核保证唯一，进程退出自动释放，
/// 也就不存在陈旧锁把重启挡在门外的问题。
fn claim_instance() -> bool {
    #[cfg(windows)]
    {
        use windows::core::w;
        use windows::Win32::Foundation::{CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;

        // 句柄要活到进程结束：存静态变量，不 CloseHandle。
        static HELD: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
        if HELD.get().is_some() {
            return true;
        }
        let Ok(handle) = (unsafe {
            CreateMutexW(None, BOOL(1), w!("Local\\zectrix-ai-desktop-pet-daemon"))
        }) else {
            return false;
        };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return false;
        }
        let _ = HELD.set(handle.0 as isize);
        write_lock_file();
        true
    }
    #[cfg(not(windows))]
    {
        if let Ok(text) = std::fs::read_to_string(lock_path()) {
            if let Some((pid, _)) = parse_heartbeat(&text) {
                if pid != std::process::id() && pid_is_ours(pid) {
                    return false;
                }
            }
        }
        write_lock_file();
        true
    }
}

/// 结束某个 PID（`autostart off` 用）。仅当它确实是本程序才动手，
/// 否则心跳里的旧 PID 被系统复用时会误杀别人的进程。
fn stop_pid(pid: u32) -> bool {
    // 心跳文件里可能残留刚退出进程的 PID，而 Windows 会复用 PID——
    // 万一副本恰好拿到同一个号，这里就会把自己杀掉。先挡住。
    if pid == std::process::id() {
        return false;
    }
    if !pid_is_ours(pid) {
        return false;
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
                return false;
            };
            let ok = TerminateProcess(handle, 0).is_ok();
            let _ = CloseHandle(handle);
            ok
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 停掉守护与看门狗。**先停看门狗**，否则它会在 10 秒内把守护再拉起来。
fn stop_running() {
    for path in [supervise_heartbeat_path(), heartbeat_path()] {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Some((pid, _)) = parse_heartbeat(&text) {
                if stop_pid(pid) {
                    println!("已结束进程 pid {pid}");
                }
            }
        }
        let _ = std::fs::remove_file(&path);
    }
    let _ = std::fs::remove_file(lock_path());
}

/// 拉起守护：优先走 `watch.cmd`（它自带 10 秒重启循环，崩溃能自愈），
/// 没有脚本时直接起本进程的 `watch`。两种方式都在后台、无窗口、脱离当前会话。
/// 常驻进程一律用已安装副本：从 `target\release` 里跑起来的那份，
/// 会在 `cargo clean` 后变成指向空气的进程。
fn installed_exe() -> PathBuf {
    ai_desktop_pet::autostart::installed_exe()
}

fn append_log() -> Result<(std::fs::File, std::fs::File)> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(data_dir().join("watch.log"))?;
    let err = log.try_clone()?;
    Ok((log, err))
}

fn detach(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW 不弹黑框；DETACHED_PROCESS 让它不随当前控制台退出。
        // 注意这两个标志**不能**让它脱离作业对象（job）：`ensure` 被 WorkBuddy 的
        // hook 调用时，子进程会跟着进同一个 job，回合结束 job 关闭就被一起清掉，
        // 日志里连一句收尾都没有。真要脱离，得让服务进程代为创建（见 `task_register`）。
        cmd.creation_flags(0x0800_0000 | 0x0000_0008);
    }
}

/// 承载看门狗的计划任务名。
#[cfg(windows)]
const TASK_NAME: &str = "zectrix-ai-desktop-pet";

/// 更名前的安装标识。升级时若不清掉，旧自启项/计划任务每分钟还会拉起旧看门狗，
/// 新旧两份守护用不同互斥体、抢同一台设备——屏幕上就是「连上又断开」。
#[cfg(windows)]
const LEGACY_TASK_NAME: &str = "zectrix-workbuddy-pet";
#[cfg(windows)]
const LEGACY_EXE_NAME: &str = "workbuddy-pet.exe";

/// 清掉旧版自启项、计划任务与进程。幂等，只在 autostart on/off 里调用。
#[cfg(windows)]
fn legacy_cleanup() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if let Some(dir) = startup_dir() {
        let old = dir.join("zectrix-workbuddy-pet.vbs");
        if old.is_file() {
            let _ = std::fs::remove_file(&old);
            println!("已移除旧版自启项：{}", old.display());
        }
    }
    let _ = powershell(&format!(
        "Stop-ScheduledTask -TaskName '{LEGACY_TASK_NAME}' -ErrorAction SilentlyContinue; \
         Unregister-ScheduledTask -TaskName '{LEGACY_TASK_NAME}' -Confirm:$false -ErrorAction SilentlyContinue"
    ));
    let _ = schtasks(&["/end", "/tn", LEGACY_TASK_NAME]);
    let _ = schtasks(&["/delete", "/tn", LEGACY_TASK_NAME, "/f"]);

    // 旧守护/看门狗还在跑时会继续占着设备；先停掉再装新的。
    let out = std::process::Command::new("tasklist")
        .args(["/NH", "/FI", &format!("IMAGENAME eq {LEGACY_EXE_NAME}")])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    if let Ok(out) = out {
        for pid in String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|line| line.split_whitespace().nth(1))
            .filter_map(|pid| pid.parse::<u32>().ok())
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/f", "/pid", &pid.to_string()])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            println!("已结束旧版进程 pid {pid}");
        }
    }
}

/// 任务注册成功后落的标记。判断「有没有装过任务」只读这个文件，不再去调
/// `schtasks /query`：那个调用在受限环境里会被安全策略拦掉，连调用者一起终止，
/// 一个读状态的动作不该有这种副作用。
fn task_marker() -> PathBuf {
    data_dir().join("task.installed")
}

fn task_installed() -> bool {
    task_marker().is_file()
}

/// 调 `schtasks`，不弹窗。返回原始输出，由调用方判断成败。
#[cfg(windows)]
fn schtasks(args: &[&str]) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .output()
}

/// 跑一段 PowerShell，不弹窗。
///
/// 存在的理由只有一个：`schtasks.exe` 在部分受管环境里被安全策略拉黑，而且
/// **连调用它的进程一起终止**，程序根本没机会拿到错误码。`Register-ScheduledTask`
/// 走的是任务计划 COM 接口，不受那条黑名单影响，实测可用。
#[cfg(windows)]
fn powershell(script: &str) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .output()
}

/// 隐藏启动脚本：让看门狗在没有窗口的情况下跑起来。
///
/// 任务计划直接执行 `ai-desktop-pet.exe`（控制台子系统）会**必然**分配一个控制台
/// 窗口——用户正看着屏幕，突然弹出一个黑框写着「看门狗已启动」，这不能接受。
/// 任务计划本身没有「隐藏窗口」选项，只能借 `wscript.exe`：它是 GUI 子系统，
/// 不建控制台，再用 `WScript.Shell.Run(cmd, 0, False)` 以窗口样式 0 启动 cmd。
///
/// 用 `cmd /c ... >> supervise.log 2>&1` 而不是直接 Run exe，是为了保住看门狗
/// 自己的日志。**注意不能重定向到 `watch.log`**：cmd 的 `>>` 会以独占方式持有
/// 那个文件，看门狗随后 `append_log()` 往同一个文件追加就会拿到
/// `os error 32（另一个程序正在使用此文件）`，而且这个错误会被 display 成
/// 「拉起守护失败」——看起来像 exe 被锁，实际是日志被锁，排查了半天。
/// 所以这里单独用一个文件。
#[cfg(windows)]
fn hidden_launcher() -> PathBuf {
    data_dir().join("supervise-hidden.vbs")
}

#[cfg(windows)]
fn write_hidden_launcher(exe: &Path) -> Result<PathBuf> {
    let path = hidden_launcher();
    let log = data_dir().join("supervise.log");
    // 全部用 ASCII：.vbs 由 wscript 按系统代码页读，写 UTF-8 中文注释会变乱码。
    // 引号一律用 Chr(34) 拼，避免 VBS 字符串与 shell 引号互相打架。
    let script = format!(
        "' generated by ai-desktop-pet: launch the watchdog without a console window\r\n\
         Dim sh, cmd\r\n\
         Set sh = CreateObject(\"WScript.Shell\")\r\n\
         cmd = \"cmd /c \" & Chr(34) & Chr(34) & \"{}\" & Chr(34) & \" supervise --managed >> \" & Chr(34) & \"{}\" & Chr(34) & \" 2>&1\" & Chr(34)\r\n\
         sh.Run cmd, 0, False\r\n",
        exe.display(),
        log.display()
    );
    std::fs::write(&path, script).context("写隐藏启动脚本失败")?;
    Ok(path)
}

/// 注册计划任务：每分钟触发一次看门狗（隐藏窗口）。
///
/// 触发频率选 1 分钟，是因为它同时承担「首次启动」和「被杀后自愈」两件事，
/// 而 Task Scheduler 默认的多实例策略是 IgnoreNew——看门狗已经在跑时，
/// 这一分钟的触发**不会**再创建进程，只有它不在了才会起一份。
/// 恢复窗口因此是 1 分钟，代价接近零。
///
/// 关键在于：任务由任务计划服务（svchost）创建进程，父进程不是调用方，
/// 不继承 WorkBuddy 给 hook 的那个作业对象。直接 `spawn` 的看门狗会被
/// 回合结束时的 job 清理连带杀掉——日志里连一句收尾都没有，这正是
/// 「守护每隔几分钟消失一次」的根因。
///
/// `--managed` 是给看门狗看的：任务计划**也会**给任务实例建 job，所以那里
/// 不能用 `in_job()` 判断「我是不是被 WorkBuddy 拉起来的短命进程」。
#[cfg(windows)]
fn task_register(exe: &Path) -> Result<()> {
    // 先落隐藏启动器：任务动作指向它，而不是 exe 本身。
    let launcher = write_hidden_launcher(exe)?;
    let launcher_lit = launcher.display().to_string().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         $a=New-ScheduledTaskAction -Execute 'wscript.exe' -Argument '//nologo \"{launcher_lit}\"'; \
         $t=New-ScheduledTaskTrigger -Once -At (Get-Date).Date.AddMinutes(1) \
            -RepetitionInterval (New-TimeSpan -Minutes 1); \
         $s=New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew \
            -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries \
            -ExecutionTimeLimit (New-TimeSpan -Days 3650); \
         Register-ScheduledTask -TaskName '{TASK_NAME}' -Action $a -Trigger $t -Settings $s \
            -Description 'WorkBuddy 宠物：托管看门狗，使守护不被 WorkBuddy 回合清理' \
            -Force | Out-Null"
    );
    let mut done = false;
    if let Ok(out) = powershell(&script) {
        done = out.status.success();
    }
    if !done {
        // 退回 schtasks：老环境更稳，不依赖 PowerShell 是否可用。
        // 这条路径用 exe 直连，会弹一次控制台窗口——能跑起来优先于好看。
        let tr = format!("\"{}\" supervise --managed", exe.display());
        let out = schtasks(&[
            "/create", "/tn", TASK_NAME, "/tr", &tr, "/sc", "minute", "/mo", "1", "/f",
        ])
        .context("调用 schtasks 失败")?;
        if !out.status.success() {
            // schtasks 的输出是控制台代码页（中文系统为 GBK），原样转 UTF-8 只会是
            // 乱码，这里只保留退出码；要看具体原因，用户跑一次同样的命令即可。
            anyhow::bail!("注册计划任务失败（schtasks 与 PowerShell 都没成功）");
        }
    }
    // 标记必须在任务真的建成之后写，否则 status 会谎报「已托管」。
    let _ = std::fs::write(task_marker(), TASK_NAME);
    Ok(())
}

/// 停任务并删除。先 `end` 再 `delete`：只删不体会留下一个正在跑的实例。
///
/// 同样两条路都走一遍——`schtasks` 被拉黑时它连错误都不返回（进程可能直接被
/// 终止），只有 PowerShell 那条能把任务真正删掉，否则 `autostart off` 会
/// 「停不掉」：任务每分钟又把看门狗拉回来。
#[cfg(windows)]
fn task_remove() {
    let script = format!(
        "Stop-ScheduledTask -TaskName '{TASK_NAME}' -ErrorAction SilentlyContinue; \
         Unregister-ScheduledTask -TaskName '{TASK_NAME}' -Confirm:$false -ErrorAction SilentlyContinue"
    );
    let _ = powershell(&script);
    let _ = schtasks(&["/end", "/tn", TASK_NAME]);
    let _ = schtasks(&["/delete", "/tn", TASK_NAME, "/f"]);
    let _ = std::fs::remove_file(task_marker());
    let _ = std::fs::remove_file(hidden_launcher());
}

/// 当前进程是否在某个作业对象里。
///
/// hook 调 `ensure` 时，WorkBuddy 会把这一串进程塞进 job，回合结束整组清掉。
/// 看门狗要是从这种环境启动，就一定活不长——它得让位给计划任务拉起的那份。
#[cfg(windows)]
fn in_job() -> bool {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::System::JobObjects::IsProcessInJob;
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut result = BOOL(0);
    unsafe { IsProcessInJob(GetCurrentProcess(), None, &mut result).is_ok() && result.as_bool() }
}

fn start_guard() -> Result<()> {
    use std::process::{Command, Stdio};

    std::fs::create_dir_all(data_dir())?;
    let mut cmd = Command::new(installed_exe());
    cmd.arg("watch").stdin(Stdio::null());
    // 日志打不开不该拖累启动：`watch.log` 可能被别的东西以独占方式占着
    // （历史上就被 `cmd >> watch.log` 锁过一次），这种情况下宁可丢日志，
    // 也要把守护拉起来——设备没画面比日志不全严重得多。
    match append_log() {
        Ok((log, err)) => {
            cmd.stdout(log).stderr(err);
        }
        Err(e) => {
            eprintln!("守护日志打不开（{e}），本次不记录输出");
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    if let Some(t) = load_store().target {
        cmd.arg("--target").arg(t);
    }
    detach(&mut cmd);
    cmd.spawn().context("拉起守护进程失败")?;
    Ok(())
}

/// 直接拉起看门狗（常驻，发现守护不在就补一份）。
///
/// 这条路径只在「计划任务还没装」或「调用方本来就干净」时用。装过任务之后，
/// 常驻那份由任务计划服务每分钟检查一次，被杀了也不会超过 1 分钟没人管。
fn start_supervise() -> Result<()> {
    use std::process::{Command, Stdio};
    std::fs::create_dir_all(data_dir())?;
    let (log, err) = append_log()?;
    let mut cmd = Command::new(installed_exe());
    cmd.arg("supervise")
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err);
    detach(&mut cmd);
    cmd.spawn().context("拉起看门狗失败")?;
    Ok(())
}

/// 复制 exe，遇到「文件被占用」（ERROR_SHARING_VIOLATION / ACCESS_DENIED）时重试：
/// 刚被结束的守护进程还要几百毫秒才释放映像，一次性 copy 会误判成「覆盖不了」。
fn copy_with_retry(from: &Path, to: &Path, budget: std::time::Duration) -> std::io::Result<()> {
    let deadline = std::time::Instant::now() + budget;
    loop {
        match std::fs::copy(from, to) {
            Ok(_) => return Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(32) | Some(5)) => {
                if std::time::Instant::now() >= deadline {
                    return Err(e);
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            Err(e) => return Err(e),
        }
    }
}

fn write_autostart(target: Option<&str>) -> Result<()> {
    // 先清旧版残留，否则它和新版用不同互斥体，会两份一起抢设备。
    #[cfg(windows)]
    legacy_cleanup();
    let current = std::env::current_exe().context("无法定位 ai-desktop-pet.exe")?;
    let log = data_dir().join("watch.log");
    std::fs::create_dir_all(data_dir())?;
    // 旧版本用 watch.cmd + stopped.flag 做自愈，现在由看门狗接管，删掉以免残留生效。
    let _ = std::fs::remove_file(watch_script());
    let _ = std::fs::remove_file(stop_flag());

    // 自启项指向这份副本，不指向构建目录：`cargo clean`、换仓库位置
    // 都会让指向 target\release 的自启项变成「还在，但一启动就找不到 exe」。
    let installed = guard_bin();
    let mut exe = current.clone();
    if current != installed {
        if let Some(dir) = installed.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // 副本可能正被看门狗或守护执行，而 Windows 不允许覆盖运行中的 exe。
        // 不先停掉的话，「下载新 exe 再跑一次 autostart on」这条升级路径会静默
        // 留在旧版本——用户以为换了版本，实际还在跑上一版。
        if installed.is_file() && (supervise_running() || guard_alive()) {
            println!("检测到旧版本仍在运行，先停掉再替换副本…");
            stop_running();
        }
        match copy_with_retry(&current, &installed, std::time::Duration::from_secs(5)) {
            Ok(_) => exe = installed.clone(),
            Err(e) if installed.is_file() => {
                // 进程刚被杀时映像还要一会儿才释放，重试也没成功就沿用旧副本。
                eprintln!("无法覆盖已安装副本（{e}），继续使用 {}", installed.display());
                eprintln!("要换版本：先 `ai-desktop-pet autostart off`，再执行一次 on。");
                exe = installed.clone();
            }
            Err(e) => {
                eprintln!("复制 exe 到 {} 失败（{e}），自启将指向 {}", installed.display(), current.display());
            }
        }
    }

    let entry = autostart_entry().context("找不到启动文件夹（%APPDATA%）")?;
    // 登录时拉起的是**看门狗**而不是守护本身：看门狗常驻，发现守护不在就补一份，
    // 所以守护被结束、或被更新覆盖后，不用等下一次登录就能回来。
    let vbs = format!(
        "' Generated by \"ai-desktop-pet autostart on\": start the watchdog hidden at login.\r\n\
         CreateObject(\"WScript.Shell\").Run \"\"\"{}\"\" supervise\", 0, False\r\n",
        exe.display()
    );
    std::fs::write(&entry, vbs)?;

    // 登录自启交给启动文件夹；计划任务只负责「由服务进程创建看门狗」。
    // 注册失败不致命（vbs 仍能让它开机起来），但要说明后果：
    // 没有任务时，hook 补起来的看门狗仍在 WorkBuddy 的作业对象里，会被回合清理。
    #[cfg(windows)]
    match task_register(&exe) {
        Ok(()) => println!("已注册计划任务：{TASK_NAME}（由任务计划服务托管，不受 WorkBuddy 回合影响）"),
        Err(e) => {
            eprintln!("注册计划任务失败：{e:#}");
            eprintln!("　守护仍能开机自启，但被 WorkBuddy 的 hook 补起来那几份活不过一个回合。");
        }
    }

    if let Some(t) = target.filter(|t| !t.trim().is_empty()) {
        // 记住目标，之后 info/status 与自动发现都不会因为没带参数而失效。
        let mut store = load_store();
        store.target = Some(t.to_string());
        save_store(&store)?;
    }
    println!("已设置自启：{}", entry.display());
    println!("守护程序：{}", exe.display());
    println!("日志：{}", log.display());
    Ok(())
}

/// `keep_alive`：只摘掉「开机自启」，不动正在跑的进程。
///
/// 后台设置页的开关走这条——用户关掉「开机随启」的意思是「下次重启别再自动起」，
/// 不是「现在就关掉后台」，所以不能顺手把正在服务的守护杀掉。
fn clear_autostart(keep_alive: bool) -> Result<()> {
    #[cfg(windows)]
    legacy_cleanup();
    // 先删计划任务：它每分钟就会再起一份看门狗，先停进程等于白停。
    #[cfg(windows)]
    if task_installed() {
        task_remove();
        println!("已删除计划任务：{TASK_NAME}");
    }
    if let Some(entry) = autostart_entry() {
        match std::fs::remove_file(&entry) {
            Ok(()) => println!("已移除自启项：{}", entry.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("没有设置过自启。"),
            Err(e) => return Err(e.into()),
        }
    }
    // 顺序要紧：看门狗先停，否则它会在 10 秒内把守护再拉起来。
    if keep_alive {
        println!("已关闭开机自启（当前进程继续运行）。");
    } else {
        stop_running();
        let _ = std::fs::remove_file(watch_script());
        println!("已停止看门狗与守护进程。");
    }
    Ok(())
}

fn cmd_autostart(args: &Args) -> Result<()> {
    let action = args
        .get("action")
        .or_else(|| args.get("arg0"))
        .unwrap_or("status")
        .to_ascii_lowercase();
    let store = load_store();
    // 屏幕实际用的是 per-agent 的 skin（pet_skin 只在没配 agent 时兜底），
    // 直接读 pet_skin 会在两者不一致时报出一只屏幕上行不存在的猫。
    let skin = Skin::parse(&store.model.settings.agent("workbuddy").skin).unwrap_or_default();
    let target = args.get("target").map(str::to_string).or(store.target);
    match action.as_str() {
        "on" | "enable" | "install" => {
            write_autostart(target.as_deref())?;
            // 装完立刻起来，别让用户等到下次登录——「跟随 WorkBuddy」不该有这段空窗。
            if supervise_running() {
                println!("看门狗已在运行，未重复启动。");
            } else {
                start_supervise()?;
                println!("已立即启动看门狗；它会维持守护，WorkBuddy 一出现即可跟随。");
            }
        }
        "off" | "disable" | "uninstall" => clear_autostart(args.has("keep-alive"))?,
        "status" => {
            let entry = autostart_entry();
            println!(
                "自启项：{}",
                match entry.as_ref().map(|p| p.exists()) {
                    Some(true) => format!("已启用（{}）", entry.unwrap().display()),
                    _ => "未设置".into(),
                }
            );
            #[cfg(windows)]
            println!(
                "计划任务：{}",
                if task_installed() {
                    format!("已注册（{TASK_NAME}，每分钟检查一次，由任务计划服务托管）")
                } else {
                    "未注册（重跑 autostart on 可让守护不受 WorkBuddy 回合影响）".into()
                }
            );
            println!(
                "守护程序：{}",
                if guard_bin().is_file() {
                    guard_bin().display().to_string()
                } else {
                    "未安装（尚未执行 autostart on）".into()
                }
            );
            match heartbeat_fresh(&supervise_heartbeat_path(), SUPERVISE_FRESH) {
                Some((pid, ts)) if pid_is_ours(pid) => println!(
                    "看门狗：运行中（pid {pid}，心跳 {} 秒前）",
                    now() - ts
                ),
                Some((_, ts)) => println!(
                    "看门狗：已停止（最后心跳 {} 秒前）",
                    now() - ts
                ),
                None => println!("看门狗：未运行"),
            }
            match heartbeat_fresh(&heartbeat_path(), HEARTBEAT_FRESH) {
                Some((pid, ts)) if pid_is_ours(pid) => println!(
                    "守护进程：运行中（pid {pid}，心跳 {} 秒前）",
                    now() - ts
                ),
                Some((_, ts)) => println!(
                    "守护进程：已停止（最后心跳 {} 秒前）",
                    now() - ts
                ),
                None => println!("守护进程：未运行（没有心跳文件）"),
            }
            println!(
                "保存的目标：{}",
                target.unwrap_or_else(|| "（自动发现）".into())
            );
            println!("当前造型：{}（{}）", skin.name(), skin.id());
            println!(
                "WorkBuddy 进程：{}",
                if workbuddy_running() {
                    "正在运行"
                } else {
                    "未运行"
                }
            );
        }
        other => anyhow::bail!("未知动作 {other}，可用 on / off / status"),
    }
    Ok(())
}

/// 看门狗：常驻，每隔 10 秒确认守护还在，不在就补一份。
/// 为什么需要它——启动文件夹只在登录那一刻执行一次，进程被结束、被更新覆盖、
/// 或者自启装好之后根本没重新登录，都会出现「WorkBuddy 在跑、却没人推」。
/// 它自己也是本程序，心跳写 `watchdog.hb`，`autostart status` 与 `off` 都看这个。
async fn cmd_supervise(args: &Args) -> Result<()> {
    if supervise_taken() {
        // 已有看门狗在跑：直接退出，不打印——登录自启与手动启动会同时触发，
        // 安静的第二次启动才不会在日志里制造「启动了两份」的错觉。
        return Ok(());
    }
    // 装了计划任务、而自己正处在作业对象里：这份活不过一个回合，占位反而会把
    // 真正长命的那份挡在门外（`supervise_taken` 只看心跳新鲜）。
    //
    // 但 `in_job()` 不能单独作为判据：**任务计划服务也会给任务实例建作业对象**，
    // 由它启动的看门狗同样在 job 里。第一版没区分，结果计划任务每次触发都被这份
    // 逻辑劝退（退出码 0、无输出），于是「任务注册好了却一个进程都起不来」。
    // 现在由服务拉起的实例带 `--managed`，明确表示「我知道自己在 job 里，但那是
    // 任务计划的 job，不是 WorkBuddy 回合的 job」。
    #[cfg(windows)]
    if task_installed() && in_job() && !args.has("managed") {
        return Ok(());
    }
    println!(
        "看门狗已启动（每 10 秒检查守护）：{}",
        chrono::Local::now().format("%H:%M:%S")
    );
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        write_supervise_heartbeat();
        if guard_alive() {
            continue;
        }
        match start_guard() {
            Ok(()) => println!(
                "[{}] 守护不在，已拉起",
                chrono::Local::now().format("%H:%M:%S")
            ),
            Err(e) => eprintln!("拉起守护失败：{e}"),
        }
    }
}

/// 看门狗自己判断「是否已有一份在跑」，也给 `ensure` 用。
///
/// Windows 上要求心跳新鲜**且** PID 确实是本程序：一个刚死掉的看门狗会留下
/// 最长 20 秒的假心跳，只看心跳的话，紧接着被拉起的这一份会立刻自我否决、
/// 直接退出，于是「谁都没在跑」。非 Windows 平台没有 PID 核验手段，
/// 退回只看心跳，宁可漏启动一次也不重复常驻。
fn supervise_taken() -> bool {
    if cfg!(windows) {
        supervise_running()
    } else {
        supervise_alive()
    }
}

/// 一次性检查：守护不在就拉起。给脚本/人工用，幂等，几十毫秒结束。
fn cmd_ensure(args: &Args) -> Result<()> {
    let verbose = args.get("verbose").is_some();
    let mut started = Vec::new();

    // 计划任务装好、而当前又身处作业对象时，什么都不要拉：
    // 从这里 spawn 出去的看门狗会被塞进 WorkBuddy 的 hook job，回合结束整组清掉，
    // 反而是「起来了又消失」。交给任务计划服务，它每分钟检查一次，最多 1 分钟接管。
    #[cfg(windows)]
    if task_installed() && in_job() {
        if verbose {
            println!("计划任务已托管守护（每分钟检查一次），本进程在作业对象里，不另起一份。");
        }
        return Ok(());
    }

    if !guard_running() {
        start_guard()?;
        started.push("守护");
    }
    // 看门狗才是兜底：它不在，守护一死就只能等下一次 hook 或登录。
    // 以前这里只看守护，结果 hook 每次都能把守护拉回来，却永远补不上看门狗。
    if !supervise_taken() {
        start_supervise()?;
        started.push("看门狗");
    }
    if started.is_empty() {
        if verbose {
            println!("看门狗与守护都在运行，无需拉起。");
        }
        return Ok(());
    }
    println!(
        "[{}] 已拉起{}",
        chrono::Local::now().format("%H:%M:%S"),
        started.join("、")
    );
    Ok(())
}


/// 本机持久化：只存状态缓存、设置与设备目标，不含任何会话正文。
#[derive(Clone, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    model: Model,
    #[serde(default)]
    target: Option<String>,
    #[serde(default = "default_format")]
    format: String,
    /// 已经提醒过的指纹（见 `sound::notice_sig`）。持久化是为了让「补提醒」
    /// 在设备超时重连、守护重启后依然不重复响——同一次等待只吵人一次。
    /// 存一组（而不是一个槽位）：多个会话同时等待时，后一个指纹不会把前一个
    /// 挤掉，重连后不会因为「指纹被覆盖」再响一遍。旧版本存的是字符串，
    /// `de_announced` 负责兼容读取。
    #[serde(
        default,
        deserialize_with = "de_announced",
        skip_serializing_if = "Vec::is_empty"
    )]
    announced: Vec<String>,
    /// `announced` 最后一次写入的时刻。父子两个进程各持一份 state.json 快照，
    /// 合并时按时间取新——否则父进程回写会把子进程刚响过的指纹盖回旧值，
    /// 下一轮重连又响一次（实测一次等待响 4 遍）。
    #[serde(default, skip_serializing_if = "is_zero")]
    announced_at: i64,
    /// 上次交还设备的时刻（秒）。释放后安静一会儿再允许重新占用，
    /// 避免「释放→新记录→立刻重占→再释放」的抖动（实测 20 分钟 13 轮）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    released_at: Option<i64>,
    /// 守护模式下，最后一个任务结束到交还设备之间保留多久（秒）。规则是
    /// 「任务完成后 5 分钟内没有新任务就解除占用」。`None` = 还没人设过，
    /// 跟随 `default_idle_grace()`——这样「显式设成 300」和「默认 300」能区分开，
    /// 否则写入合并时会把它当成默认值又让磁盘旧值盖回去。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    idle_grace: Option<u32>,
    /// 极趣云开放 API 配置。API Key 只存本机 state.json，不写日志。
    #[serde(default)]
    cloud: ai_desktop_pet::cloud::CloudSettings,
    /// 图片卡片定时数据源（微信读书等）。
    #[serde(default)]
    cards: ai_desktop_pet::cards::CardSettings,
    /// 本次 save 是否要**显式**写入造型。守护内存里的 store 是启动时快照，
    /// 若整份回写会把 `skin set` 刚改的造型盖回去；只有 `skin set` 自己置 true。
    #[serde(skip)]
    skin_explicit: bool,
}

/// 从磁盘读当前造型：守护每帧刷新一次，换肤后最多 2 秒就能上屏，
/// 不必重启守护，也不会被它内存里的旧快照覆盖。
fn disk_pet_skin() -> Option<String> {
    let bytes = std::fs::read(state_path()).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v["model"]["settings"]["pet_skin"]
        .as_str()
        .map(str::to_string)
}

/// 从磁盘读整份展示配置。Web 后台直接改 state.json，守护每帧读回，
/// 不必重启也不会被内存里的旧快照盖掉。
fn disk_settings() -> Option<PetSettings> {
    let bytes = std::fs::read(state_path()).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    serde_json::from_value(v.get("model")?.get("settings")?.clone()).ok()
}

/// 任务完成后多久没有新任务就交还设备：5 分钟。
fn default_idle_grace() -> u32 {
    300
}

fn default_format() -> String {
    "gray16".into()
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

/// 兼容旧版 `state.json` 里的 `"announced": "…"`（单个字符串）与新版数组。
/// 直接换成 `Vec<String>` 会让旧文件整份解析失败——那会把任务缓存一起丢掉，
/// 相当于把所有历史重放一遍，代价太大。
fn de_announced<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Raw {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Option::<Raw>::deserialize(deserializer)? {
        None => Vec::new(),
        Some(Raw::One(s)) => vec![s],
        Some(Raw::Many(v)) => v,
    })
}

/// 提醒指纹最多留几条：覆盖多会话同时等待，又不会把 state.json 撑大。
const ANNOUNCED_KEEP: usize = 12;

/// 交还设备后，设备要大约 8 秒才释放独占租约：这段时间内重连只会拿到
/// 「设备忙碌」，还会把日志刷满。
const RELEASE_LEASE: i64 = 8;

/// 会话文件多久没动算「已停笔」。释放设备前必须满足它，否则会在对方
/// 还在写日志的时候把连接撤掉，下一次扫描又把它拉起来。
const WRITING_WINDOW: i64 = 30;

/// 刚连上时的静音期：音频通路还没就绪就开播，喇叭容易「咔」一声。
const SOUND_SETTLE: i64 = 3;

impl Default for Store {
    fn default() -> Self {
        Self {
            model: Model::default(),
            target: None,
            format: default_format(),
            announced: Vec::new(),
            announced_at: 0,
            released_at: None,
            idle_grace: None,
            cloud: ai_desktop_pet::cloud::CloudSettings::default(),
            cards: ai_desktop_pet::cards::CardSettings::default(),
            skin_explicit: false,
        }
    }
}

impl Store {
    /// 实际生效的宽限秒数：没设过就用默认 5 分钟。
    fn idle_grace(&self) -> i64 {
        self.idle_grace.unwrap_or_else(default_idle_grace) as i64
    }
}

fn load_store() -> Store {
    let path = state_path();
    let mut store = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice::<Store>(&bytes).unwrap_or_else(|e| {
            eprintln!("配置无法解析，使用默认值（原文件未改动）: {e}");
            Store::default()
        }),
        Err(_) => Store::default(),
    };
    // 缓存版本过旧时重建跟随任务；此前从未调用过迁移，旧的序号式轮次 ID
    // 会一直留在缓存里挡住新事件。
    if store.model.migrate_cache() {
        // 迁移只该改任务缓存和 cache_version，不能把磁盘上刚写的展示配置
        // 用一份旧快照盖回去。落盘前重新读一次 settings。
        if let Ok(fresh) = std::fs::read(&path) {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&fresh) {
                if let Some(s) = v.get("model").and_then(|m| m.get("settings")) {
                    if let Ok(settings) = serde_json::from_value::<PetSettings>(s.clone()) {
                        store.model.settings = settings;
                    }
                }
            }
        }
        let _ = save_store(&store);
    }
    store
}

fn save_store(store: &Store) -> Result<()> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // 守护与交互命令共用一份 state.json。守护内存里的 store 是启动时的快照，
    // 若整份回写，会把别处（init / autostart / run）刚保存的设备地址覆盖成 None。
    // 写入前合并一次：设备地址与格式以「磁盘上的非空值」为准，除非本次显式改了。
    let disk = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Store>(&b).ok());
    let mut out = store.clone();
    if let Some(disk) = disk {
        if out.target.is_none() {
            out.target = disk.target;
        }
        if out.format == default_format() && disk.format != default_format() {
            out.format = disk.format;
        }
        // 提醒指纹是「谁新谁说了算」：父子进程各持一份快照，只有按时间合并
        // 才不会让慢半拍的那份把刚响过的指纹盖回去（盖回去 = 下轮重连再响）。
        if disk.announced_at > out.announced_at {
            out.announced = disk.announced;
            out.announced_at = disk.announced_at;
        }
        if out.released_at.is_none() {
            out.released_at = disk.released_at;
        }
        if out.idle_grace.is_none() {
            out.idle_grace = disk.idle_grace;
        }
        // 造型以磁盘为准：守护可能还抱着几分钟前的内存快照。
        // 只有 `skin set`（skin_explicit）才有权把它写回去。
        if !store.skin_explicit {
            out.model.settings.pet_skin = disk.model.settings.pet_skin;
        }
        // Web 后台改的 per-agent 配置 / 文案 / 字段开关以磁盘为准。
        // 守护的内存快照只负责任务状态，不该把后台刚改的展示配置盖回去。
        // 但 `skin set` / 设备换肤是显式写，必须允许它同步 per-agent 皮肤。
        if !store.skin_explicit {
            out.model.settings.agents = disk.model.settings.agents;
        }
        out.model.settings.labels = disk.model.settings.labels;
        out.model.settings.fields = disk.model.settings.fields;
        // 云端配置由 Web 后台改，和展示配置一样以磁盘为准。
        out.cloud = disk.cloud;
        out.cards = disk.cards;
        // 卡片设置以磁盘为准，但 last_run / bili_history 是守护运行时写出来的。
        // 以前整份 cards 被磁盘盖回去，last_run 永远是 0，定时器每次循环都会
        // 误以为没跑过、反复拉上游 API（正是要防的封 IP 场景）。这里只把这俩
        // 运行时字段从内存快照取较新的值，其余设置仍然是后台说了算。
        for (id, cfg) in out.cards.cards.iter_mut() {
            if let Some(mem) = store.cards.cards.get(id) {
                if mem.last_run > cfg.last_run {
                    cfg.last_run = mem.last_run;
                }
                if mem.bili_history.len() > cfg.bili_history.len() {
                    cfg.bili_history = mem.bili_history.clone();
                }
            }
        }
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(&out)?;
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

struct Args {
    cmd: String,
    flags: Vec<(String, String)>,
}

impl Args {
    fn parse(argv: Vec<String>) -> Self {
        let mut cmd = String::from("help");
        let mut flags = vec![];
        let mut it = argv.into_iter().peekable();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                let (name, value) = match name.split_once('=') {
                    Some((n, v)) => (n.to_string(), v.to_string()),
                    None => {
                        let next = it.peek().cloned();
                        let value = match next {
                            Some(n) if !n.starts_with("--") => {
                                it.next();
                                n
                            }
                            _ => "true".into(),
                        };
                        (name.to_string(), value)
                    }
                };
                flags.push((name, value));
            } else if cmd == "help" {
                cmd = a;
            } else {
                flags.push((format!("arg{}", flags.len()), a));
            }
        }
        Self { cmd, flags }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(k, _)| k == name)
    }
}

/// v0.4.0 实验：设备录音 → 本机转写 → 投递到 WorkBuddy 输入框。
///
/// - `voice probe`：定位输入框，只读，不动界面
/// - `voice paste --text ... [--send]`：把文字贴进输入框（可选回车发送）
/// - `voice say --wav ...`：对一个 WAV 跑转写（验证 ASR 命令是否可用）
fn cmd_voice(args: &Args) -> Result<()> {
    match args.get("arg0").unwrap_or("probe") {
        "probe" => println!("{}", voice::probe()?),
        "paste" => {
            let text = args
                .get("text")
                .context("用法：voice paste --text \"要投递的文字\" [--send]")?;
            voice::deliver(text, args.has("send"))?;
            println!(
                "已投递到输入框{}",
                if args.has("send") {
                    " 并回车发送"
                } else {
                    "（未发送）"
                }
            );
        }
        "windows" => {
            for line in voice::list_windows() {
                println!("{line}");
            }
        }
        "focus" => println!("{}", voice::focus_probe()?),
        // 诊断：屏幕上「↑↓ 换会话」到底能换到哪些会话，顺序是否和预期一致。
        "targets" => {
            let store = load_store();
            let list = voice_targets(&store.model, now());
            if list.is_empty() {
                println!("没有可投递的会话（会直接贴到当前输入框）");
            }
            for (i, t) in list.iter().enumerate() {
                println!("{:>2}. {}  [{}]", i + 1, t.title, t.session);
            }
        }
        // 环境自检：转写跑不起来时先看这条，能一次说清是缺解释器、
        // 缺脚本、还是缺模型（以及要等多久）。
        "doctor" => {
            let python = voice::python_exe();
            let script = voice::worker_script()?;
            println!(
                "解释器：{}（{}）",
                python.display(),
                if python.exists() { "存在" } else { "不存在" }
            );
            println!("脚本：{}", script.display());
            let started = std::time::Instant::now();
            let mut asr = voice::Asr::spawn()?;
            println!(
                "模型 {} 已就绪，用时 {:.1} 秒（只在第一段音频前付一次）",
                asr.model,
                started.elapsed().as_secs_f32()
            );
            match args.get("wav") {
                Some(wav) => {
                    let t = std::time::Instant::now();
                    let text = asr.transcribe(Path::new(wav))?;
                    println!(
                        "试转写：{:.2} 秒 → {}",
                        t.elapsed().as_secs_f32(),
                        if text.is_empty() { "（空）" } else { &text }
                    );
                }
                None => println!("加 --wav 路径可以顺带试转一段音频"),
            }
        }
        "say" => {
            let wav = args.get("wav").context("用法：voice say --wav 路径")?;
            let path = Path::new(wav);
            println!("音频：{}", voice::describe_wav(path)?);
            let mut asr = voice::Asr::spawn()?;
            let t = std::time::Instant::now();
            let text = asr.transcribe(path)?;
            println!("识别结果（{:.2} 秒）：{text}", t.elapsed().as_secs_f32());
        }
        // 本地渲染语音确认页，不连设备：调版式和做文档配图都用它。
        // 默认按日常形态渲染（一个会话），`--two` 才出多会话切换的样子。
        "preview" => {
            let text = args
                .get("text")
                .unwrap_or("把今天的会议纪要整理成三条要点，发到项目群里。");
            let title = args.get("session").unwrap_or("WorkBuddy 宠物");
            let mut targets = vec![voice::Target {
                session: "demo-a".into(),
                title: title.to_string(),
                source: "workbuddy".into(),
            }];
            if args.has("two") {
                targets.push(voice::Target {
                    session: "demo-b".into(),
                    title: "写周报".into(),
                    source: "opencode".into(),
                });
            }
            let mut d = voice::Draft::new(text.to_string(), 3.2, targets, now());
            // `--pasted`：渲染「已粘贴，等发送」那一版，用于出文档图与调版式。
            if args.has("pasted") {
                d.pasted = true;
                d.expires_at = now() + voice::SEND_SECS;
            }
            let scene = layout::voice(&d, now(), None);
            let fonts = Fonts::load()?;
            let png = raster::to_png(&scene, &fonts)?;
            let path = args
                .get("out")
                .map(PathBuf::from)
                .unwrap_or_else(|| out_dir().join("voice.png"));
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, png)?;
            println!("已生成：{}", path.display());
        }
        other => anyhow::bail!(
            "未知子命令 voice {other}，可用 doctor / say / paste / probe / windows"
        ),
    }
    Ok(())
}

/// 豆包状态推送：`doubao push --session <id> --status working|done|... [--title 标题]`
/// 脚本/Web 后台都走同一个 inbox，守护下一拍（≤2 秒）就能上屏。
fn cmd_doubao(args: &Args) -> Result<()> {
    use ai_desktop_pet::doubao::{append_push, inbox_path, read_inbox, title_session, Push};
    let path = inbox_path(&data_dir());
    match args.get("arg0").unwrap_or("status") {
        "push" | "set" => {
            let session = args
                .get("session")
                .context("用法：doubao push --session <会话标识> --status <状态> [--title 标题]")?;
            let status = args.get("status").context("缺少 --status")?;
            // 先校验状态，别把错误值写进 inbox 让守护每拍都报错。
            Status::parse(status).with_context(|| format!("未知状态 {status}"))?;
            let push = Push {
                session: session.into(),
                status: status.into(),
                title: args.get("title").unwrap_or("").into(),
                seq: args.get("seq").and_then(|v| v.parse().ok()).unwrap_or(0),
            };
            let seq = append_push(&path, push)?;
            println!("已推送豆包状态：{session} → {status}（seq={seq}）");
            println!("守护下一拍读走；`doubao status` 可看队列。");
        }
        "status" | "inbox" => {
            let inbox = read_inbox(&path)?;
            println!("已处理到 seq={}，队列里还有 {} 条", inbox.last_seq, inbox.pushes.len());
            for p in &inbox.pushes {
                println!("  #{} {} → {} ({})", p.seq, p.session, p.status, p.title);
            }
            let wins: Vec<String> = voice::list_windows();
            match title_session(&wins) {
                Some(s) => println!("窗口标题兜底：豆包会话「{s}」仍在"),
                None => println!("窗口标题兜底：没看到豆包工作窗口（可能未启动/最小化）"),
            }
            match uia::snapshot("豆包工作") {
                Some(snap) => {
                    println!(
                        "界面快照：计时={:?}｜阶段={:?}｜确认卡={}",
                        snap.elapsed, snap.phase, snap.confirm
                    );
                    if !snap.suspect.is_empty() {
                        println!("疑似确认原文：{}", snap.suspect.join("｜"));
                    }
                    println!("判定：{:?}（节奏：界面读数优先，读不到才看节点数）", classify_snapshot(&snap));
                }
                None => println!("界面快照：读不到（窗口最小化或未启动）"),
            }
        }
        other => anyhow::bail!("未知豆包子命令 {other}，可用 push / status"),
    }
    Ok(())
}

/// `opencode status`：直接打印这次读库得到的东西，用来核对屏幕判定对不对。
/// 读的是 CLI 与桌面端共用的那份本地库，所以两端都在这张清单里。
fn cmd_opencode(args: &Args) -> Result<()> {
    match args.get("arg0").unwrap_or("status") {
        "status" | "sessions" => {
            let at = now();
            let path = ai_desktop_pet::opencode::db_path();
            match &path {
                Some(p) => println!("数据库：{}", p.display()),
                None => println!("数据库：找不到（可能没装 opencode）"),
            }
            if let Some(conn) = ai_desktop_pet::opencode::open_db() {
                let sessions = ai_desktop_pet::opencode::recent_sessions(&conn, at, 24 * 3600);
                let perms = ai_desktop_pet::opencode::pending_permissions(&conn);
                println!(
                    "最近 24 小时：{} 个顶层会话，{} 条待批权限",
                    sessions.len(),
                    perms.len()
                );
                for p in &perms {
                    println!("  权限 {} {}", p.action, p.resource);
                }
                for s in &sessions {
                    let name = if s.title.trim().is_empty() {
                        &s.directory
                    } else {
                        &s.title
                    };
                    let ask = ai_desktop_pet::opencode::pending_question(&conn, &s.id);
                    match ai_desktop_pet::opencode::classify(s, &perms, ask.as_deref(), at, 24 * 3600) {
                        Some((status, detail)) => {
                            let tail = if detail.is_empty() {
                                String::new()
                            } else {
                                format!("（{detail}）")
                            };
                            println!("  {}：{name}{tail}  [{}]", status.label(), s.id);
                        }
                        None => println!("  （跳过）：{name}  [{}]", s.id),
                    }
                }
                println!(
                    "库文件 90 秒内动过：{}",
                    if ai_desktop_pet::opencode::recently_active(90) {
                        "是"
                    } else {
                        "否"
                    }
                );
            } else {
                println!("打开失败（库被独占，或路径不对）");
            }
        }
        other => anyhow::bail!("未知 opencode 子命令 {other}，可用 status"),
    }
    Ok(())
}

fn parse_status(value: &str) -> Result<Option<Status>> {    let v = value.trim();
    if matches!(v.to_ascii_lowercase().as_str(), "idle" | "none" | "off") {
        return Ok(None);
    }
    Status::parse(v)
        .map(Some)
        .ok_or_else(|| anyhow::anyhow!(
            "未知状态 {v}，可用 working / waiting / done / error / stopped / interrupted / unknown / idle"
        ))
}

/// 读各会话的上下文占用。来源：`~/.workbuddy/workbuddy.db` 的 session_usage 表，
/// `used` 是已用 token、`size` 是窗口大小（如 300000）。
///
/// 读库走 `open_readonly_db()`（先直连只读，失败退回复制副本）。
/// 结果缓存 15 秒：上下文随每轮对话增长，刷新太快只会让墨水屏频繁刷新。
fn read_contexts() -> std::collections::HashMap<String, (u32, u32)> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    type Map = std::collections::HashMap<String, (u32, u32)>;
    static CACHE: std::sync::OnceLock<Mutex<(Instant, Map)>> = std::sync::OnceLock::new();
    let cache =
        CACHE.get_or_init(|| Mutex::new((Instant::now() - Duration::from_secs(3600), Map::new())));
    let Ok(mut guard) = cache.lock() else {
        return Map::new();
    };
    if guard.0.elapsed() < Duration::from_secs(15) {
        return guard.1.clone();
    }
    let mut map = Map::new();
    if let Some(conn) = open_readonly_db() {
        let _ = conn.busy_timeout(Duration::from_millis(300));
        if let Ok(mut stmt) =
            conn.prepare("select session_id, used, size from session_usage")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            }) {
                for (id, used, size) in rows.flatten() {
                    if used > 0 && size > 0 {
                        map.insert(id, (used as u32, size as u32));
                    }
                }
            }
        }
    }
    *guard = (Instant::now(), map.clone());
    map
}

fn scan_into(model: &mut Model, watcher: &mut Watcher) -> (Vec<TaskEvent>, bool) {
    let mut applied = vec![];
    match watcher.scan() {
        Ok(events) => {
            for (ev, at) in events {
                let keep = ev.clone();
                if model.apply(ev, "workbuddy", at).unwrap_or(false) {
                    applied.push(keep);
                }
            }
        }
        Err(e) => eprintln!("读取 WorkBuddy 会话失败: {e}"),
    }
    let mut changed = !applied.is_empty();
    // 定时任务（后台自动化）会话不上屏、不参与占用判定：已跟踪的旧轮次
    // 要从模型里清出去，否则设备会一直停在它的画面上交还不了。
    // 每次扫描都全量对一遍——state.json 里持久化的旧任务也能在重启后被清掉。
    for stem in watcher.automations() {
        if model.forget_session("workbuddy", stem) {
            changed = true;
            println!("[跟随] 定时任务会话不上屏：{stem}");
        }
    }
    // 用户在侧边栏删掉的会话同样要退场。它的 jsonl 还在磁盘上，被删时若停在
    // 未答复的提问上就会一直算「等你处理」——等待优先于已完成，画面会长期停在
    // 一条已经不存在的任务上。每次扫描全量对一遍，state.json 里持久化的旧任务
    // 也能在重启后被清掉。只查模型里出现过的 id，别拿整张删除表去套。
    if !watcher.deleted().is_empty() {
        let deleted = watcher.deleted();
        let mut victims: Vec<String> = model
            .tasks
            .iter()
            .filter(|t| t.source == "workbuddy")
            .filter_map(|t| t.event.thread_id.clone())
            .filter(|id| deleted.contains(id))
            .collect();
        victims.sort();
        victims.dedup();
        for stem in victims {
            if model.forget_session("workbuddy", &stem) {
                changed = true;
                println!("[跟随] 会话已删除，退场：{stem}");
            }
        }
    }
    // 状态没变但会话还在写：把「最后活动时间」推上去。
    // `event()` 只在展示内容变化时才产出事件，同一轮里状态长期不变时
    // updated_at 会停在状态切换那一刻——5 分钟释放规则据此误判成「已经没人了」，
    // 于是任务还在跑、设备却被交还，紧接着新记录又把它叫回来，来回抖。
    let tick = now();
    for (task_id, at) in watcher.activity() {
        if let Some(t) = model
            .tasks
            .iter_mut()
            .find(|t| t.source == "workbuddy" && t.event.task_id == task_id)
        {
            let at = at.min(tick);
            if at > t.updated_at {
                t.updated_at = at;
                changed = true;
            }
        }
    }
    // 主卡跟着「已经显示的那条」走：两个会话并行时不来回抢屏。
    model.auto_focus(tick);
    // 左下角的上下文占用跟着「当前展示的会话」走：切任务、对话变长都能反映出来。
    // 只在整数百分比变化时触发推送——每 1% 刷一次墨水屏已足够，再多就是闪。
    let now = now();
    let ctx = model
        .current(now)
        .and_then(|t| t.event.thread_id)
        .and_then(|id| read_contexts().get(&id).copied());
    let (used, size) = match ctx {
        Some((u, s)) => (Some(u), Some(s)),
        None => (None, None),
    };
    let pct = |u: Option<u32>, s: Option<u32>| {
        u.zip(s).map(|(u, s)| (u as f32 / s as f32 * 100.0) as i32)
    };
    if pct(model.ctx_used, model.ctx_size) != pct(used, size) {
        changed = true;
    }
    model.ctx_used = used;
    model.ctx_size = size;
    (applied, changed)
}

fn render(model: &Model, frame: usize) -> Result<Vec<u8>> {
    let fonts = Fonts::load()?;
    let scene = layout::draw(model, now(), frame);
    raster::to_png(&scene, &fonts)
}

/// 设备占用闸门：只有「确实该占着」的时候才握着这条独占连接。
///
/// - 有任务在跑（Working）→ 占着，它随时会换画面。
/// - 有确认/提问在等你（Waiting）→ 也占着：设备就是那条「回电脑处理」的通知，
///   到点撒手会让提示和连接一起消失。实测一条写入确认等 18 分钟，旧规则
///   5 分钟就释放，随后新记录又把它拉回来，20 分钟里抖了 13 轮。
/// - 一轮对话结束（完成 / 已停止）→ 从最后一次活动起算，静默 `grace` 秒就交还。
///
/// 判定用「最后一个任务多久没动静」而不是内存计时器：重启、重连后依然成立，
/// 也天然覆盖「任务在断开期间结束」的情况。超过 `stale_minutes` 没更新的
/// Working 已经算「状态待确认」，同样不再占着设备。
fn should_hold(model: &Model, at: i64, grace: i64) -> bool {
    let active = model.running(at);
    if active.iter().any(|t| t.status() == Status::Working) {
        return true;
    }
    if active.iter().any(|t| t.status() == Status::Waiting) {
        return true;
    }
    // 宽限期只看「真实发生过」的活动：比现在还晚的时间戳（重启时系统时间跳错留下的）
    // 不能当最后一次活动，否则 at - last 是负数，设备永远等不到释放。
    match model.tasks.iter().map(|t| t.updated_at).filter(|&u| u <= at + 60).max() {
        Some(last) => at.saturating_sub(last) < grace.max(0),
        // 一个任务都没有（比如手动 run --standby）：没有可等的，不必占用。
        None => false,
    }
}

/// 是否该交还设备。与 `should_hold` 同源，避免「占用」和「释放」两处判定漂移。
fn may_release(model: &Model, at: i64, grace: i64) -> bool {
    !should_hold(model, at, grace)
}

/// 扫描一次会话：只有真实状态变化才落盘、打日志、响提示音。
/// `allow_chime` 用于抑制首次导入历史时的一串提示音。
async fn scan_and_report(
    model: &mut Model,
    watcher: &mut Watcher,
    store: &mut Store,
    dev: &Device,
    allow_chime: bool,
) -> bool {
    let before: Vec<(String, Option<Status>)> = model
        .tasks
        .iter()
        .filter(|t| t.source == "workbuddy")
        .map(|t| (t.event.task_id.clone(), Some(t.status())))
        .collect();
    let (mut events, mut changed) = scan_into(model, watcher);
    // 豆包推送：外部脚本/Web 后台把状态写进 inbox，这里转成统一事件。
    // 只读增量（last_seq），守护重启不会重放旧推送。
    let inbox_path = ai_desktop_pet::doubao::inbox_path(&data_dir());
    if let Ok(inbox) = ai_desktop_pet::doubao::read_inbox(&inbox_path) {
        let tick = now();
        let mut max_seq = inbox.last_seq;
        for push in &inbox.pushes {
            if push.seq <= inbox.last_seq {
                continue;
            }
            match ai_desktop_pet::doubao::to_event(push, tick) {
                Ok(ev) => {
                    let keep = ev.clone();
                    if model.apply(ev, "doubao", tick).unwrap_or(false) {
                        events.push(keep);
                        changed = true;
                    }
                    max_seq = max_seq.max(push.seq);
                }
                Err(e) => eprintln!("[豆包] 推送格式错误：{e}"),
            }
        }
        if max_seq > inbox.last_seq {
            if let Err(e) = ai_desktop_pet::doubao::acknowledge(&inbox_path, max_seq) {
                eprintln!("[豆包] 确认推送失败：{e}");
            }
        }
    }
    if changed {
        store.model = model.clone();
        if let Err(e) = save_store(store) {
            eprintln!("配置保存失败: {e}");
        }
    }
    for (i, ev) in events.iter().enumerate() {
        let previous = before
            .iter()
            .find(|(id, _)| *id == ev.task_id)
            .and_then(|(_, s)| *s);
        println!(
            "[状态] {} · {} → {}",
            ev.title,
            ev.task_id,
            ev.status.label()
        );
        // 同一批记录里可能先出现「完成」又立刻回到「工作」（上一轮完成记录
        // 延迟补写的场景），提示音只认每个任务的最终状态，中间态不响铃。
        let is_final = !events[i + 1..].iter().any(|e| e.task_id == ev.task_id);
        if is_final && sound::should_chime(allow_chime, previous, ev.status) {
            let target = model
                .tasks
                .iter()
                .find(|t| t.source == "workbuddy" && t.event.task_id == ev.task_id)
                .cloned();
            if let Some(task) = target {
                announce(dev, model, store, &task).await;
            }
        }
    }
    changed
}


/// 豆包的自动跟随状态。窗口在不在前台无所谓——它在后台生成时照样能看出来。
struct DoubaoTrack {
    /// 上次上屏的会话名。
    session: String,
    /// 上次往 state.json 推送的时间（秒）。
    last_push: i64,
    /// 上一次采样到的 UIA 节点数。
    last_count: Option<usize>,
    /// 上一次判定是否「正在生成」。
    generating: bool,
    /// 上次上屏的进度文案（`已处理4分`）。只在变化时重推，别让秒数天天刷屏。
    detail: String,
    /// 下一次允许采样界面计时的时刻（秒）。整棵树几百个节点，不用每拍都扫。
    next_sample: i64,
    /// 上一次抓到的「疑似确认」原文。只用于日志去重，不参与判定。
    suspect: String,
    /// 上一拍是否判定成「等你确认」。确认卡首次出现要立刻推，不能等文案变化。
    waiting: bool,
    /// 上一次读到的计时原文（`已处理 23 秒`）。数字一直不动说明计时器早停了。
    elapsed_raw: String,
    /// 这串原文第一次出现的时刻（秒）。超过 `FROZEN_SECS` 还不变就按已结束处理。
    elapsed_since: i64,
}

/// 计时原文原地不动多久算「界面卡住了」。真实在跑时，秒级文案每拍都在变；
/// 只有轮次早就结束、界面把上一次的字留在那儿时，才会一动不动。
const FROZEN_SECS: i64 = 180;

/// 豆包这一拍的产物：有没有状态变化，以及需要用户知道、值得响一声的任务
/// （等你确认 / 刚跑完）。
#[derive(Default)]
struct DoubaoOutcome {
    changed: bool,
    notify: Vec<Task>,
}

/// 快照读出的任务处境：活跃 / 等用户确认 / 已结束 / 读不到。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DoubaoSignal {
    Active,
    Waiting,
    Terminal,
    Unknown,
}

/// 算「正在干活」的阶段词白名单。只认实测见过的几种，宁可漏也不误读。
const PHASE_ACTIVE: [&str; 5] = [
    "继续处理任务中",
    "正在处理任务",
    "正在生成",
    "正在思考",
    "正在执行",
];

/// 界面计时与阶段词给出的处境判定。`已处理…` 是本轮还在跑，`共用时…` 是上一轮已结束。
/// 确认卡（同时有允许/拒绝按钮）优先：它出现时计时往往还停在「已处理」，别当成在跑。
fn classify_snapshot(snap: &uia::Snapshot) -> DoubaoSignal {
    if snap.confirm {
        return DoubaoSignal::Waiting;
    }
    if let Some(elapsed) = snap.elapsed.as_deref() {
        if elapsed.starts_with("已处理") {
            return DoubaoSignal::Active;
        }
        if elapsed.starts_with("共用时") {
            return DoubaoSignal::Terminal;
        }
    }
    if let Some(phase) = snap.phase.as_deref() {
        if phase.starts_with("等待你的确认") {
            return DoubaoSignal::Waiting;
        }
        if PHASE_ACTIVE.iter().any(|p| phase.starts_with(*p)) {
            return DoubaoSignal::Active;
        }
        if phase.starts_with("任务已完成") || phase.starts_with("已停止") {
            return DoubaoSignal::Terminal;
        }
    }
    DoubaoSignal::Unknown
}

/// 从界面上读一条进度文案：优先计时（`已处理 4 分 27 秒`），读不到再退阶段词。
/// 读不到就返回空串——不编造。
fn detail_from(snap: Option<&uia::Snapshot>) -> String {
    let Some(snap) = snap else { return String::new() };
    if let Some(elapsed) = snap.elapsed.as_deref() {
        let compact = compact_elapsed(elapsed);
        if !compact.is_empty() {
            return compact;
        }
    }
    snap.phase.clone().unwrap_or_default()
}

/// `已处理 4 分 27 秒` → `已处理4分`。有分钟就把秒丢掉：
/// 秒级变化会让电子墨水屏每分钟刷六十次，而这一行只需要一个量级感。
fn compact_elapsed(label: &str) -> String {
    let mut out: String = label.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(idx) = out.find('分') {
        if out.contains('秒') {
            out.truncate(idx + '分'.len_utf8());
        }
    }
    out
}

/// 这一拍要不要写盘上屏。确认卡第一次出现必须无条件推：那时计时文案往往
/// 还写着「已处理N分」，只按文案变化限流会把「轮到你出手」整个吞掉。
fn should_push_detail(stale_push: bool, detail_changed: bool, asking_now: bool) -> bool {
    stale_push || detail_changed || asking_now
}

/// 豆包没法和 WorkBuddy 一样「读库跟随」：会话存在加密的本地库里，对话内容
/// 虽然在 UIA 树里能读到，但没有稳定的「任务开始/结束」事件。
///
/// 更要紧的一条限制：豆包工作只有一个主窗口，多个会话共用一棵 UIA 树。
/// 树里只有**当前标签那一个会话**的计时与阶段文案；切走的会话只剩侧边栏一行
/// 名字，没有任何状态文本。所以后台会话「还在不在跑」是读不到的，不能继续
/// 声称它「正在工作」——由 `reconcile_doubao` 降级标注为「未确认」。
///
/// 判定优先级：界面自己写的话 > 节点数涨落。
/// - 快照写着 `已处理…` / 活跃阶段词 → 正在干活
/// - 快照写着 `共用时…` / `任务已完成` → 结束（切标签、滚动也会让节点数上涨，
///   不能让节点数盖过界面自己给的结论）
/// - 快照读不到（最小化等）→ 退回节点数：比上一拍涨 5 以上算在生成
///
/// 进度文案（`已处理4分` / `共用时1分`）是同一棵树里读出来的：挑每轮回答头部的
/// 计时按钮，压到分钟级。见 `detail_from` / `compact_elapsed`。
fn track_doubao(
    model: &mut Model,
    store: &mut Store,
    track: &mut Option<DoubaoTrack>,
) -> DoubaoOutcome {
    let Some(count) = ai_desktop_pet::uia::descendant_count("豆包工作") else {
        // 窗口不在了（用户已退出豆包）：任何豆包状态都无从核实，立即撤下，
        // 不再用「未确认」占着屏幕 30 分钟。
        *track = None;
        let changed = retire_doubao(model, store);
        return DoubaoOutcome { changed, notify: Vec::new() };
    };

    let at = now();
    let snap = uia::snapshot("豆包工作");
    let mut signal = snap.as_ref().map(classify_snapshot).unwrap_or(DoubaoSignal::Unknown);
    // 计时器僵死：原文（含秒）连着 3 分钟一个字都没变，说明这轮早就停了，
    // 界面只是把上一次的「已处理 N 秒」留在那儿。真在跑时秒数每拍都在跳。
    let raw = snap
        .as_ref()
        .and_then(|s| s.elapsed.clone())
        .unwrap_or_default();
    let prev_raw = track.as_ref().map(|t| t.elapsed_raw.clone()).unwrap_or_default();
    let prev_since = track.as_ref().map(|t| t.elapsed_since).unwrap_or(0);
    let elapsed_since = if raw.is_empty() || raw != prev_raw {
        at
    } else if prev_since > 0 {
        prev_since
    } else {
        at
    };
    if !raw.is_empty() && raw.starts_with("已处理") && at - elapsed_since >= FROZEN_SECS {
        signal = DoubaoSignal::Terminal;
    }
    // 抓样：把「允许/拒绝/请确认」这类原文抄进日志。确认卡真正的按钮文案见一次就够，
    // 下次改版或换措辞能凭日志直接补白名单，不用再猜。只在内容变化时写，不刷屏。
    let suspect = snap
        .as_ref()
        .map(|s| s.suspect.join("｜"))
        .unwrap_or_default();
    if !suspect.is_empty() && track.as_ref().is_none_or(|t| t.suspect != suspect) {
        println!("[豆包] 疑似确认原文：{suspect}");
    }

    // 会话名优先取前台标题（此时用户正看着），退而求其次读窗口自己的标题；
    // 两个都拿不到就沿用上次的名字。
    let title = ai_desktop_pet::uia::foreground_title()
        .filter(|t| t.contains("豆包工作"))
        .or_else(|| ai_desktop_pet::uia::window_title_matching("豆包工作"));
    let session = title
        .map(|t| {
            t.split(" - 豆包工作")
                .next()
                .unwrap_or(t.as_str())
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty() && s != "豆包工作")
        .unwrap_or_else(|| {
            track
                .as_ref()
                .map(|t| t.session.clone())
                .unwrap_or_else(|| "当前会话".to_string())
        });

    // 窗口标题读不到、也没有上一拍留下的名字时，只能兜一个「当前会话」。
    // 这个名字没有身份，登记上去就是屏上一条永远等不到完成的假任务
    // （守护重启后的第一拍最容易撞上）。等真读到会话名那一拍再登记。
    if session == "当前会话" && track.is_none() {
        return DoubaoOutcome::default();
    }

    // 切了标签，节点数是另一棵树的了，跨会话比大小必然误判成「涨了」。
    let switched = track.as_ref().is_some_and(|t| t.session != session);
    let prev_count = track.as_ref().and_then(|t| t.last_count);
    // 涨 5 个节点以上才算「正在生成」：翻页/加载历史偶尔也会让节点数变一两个，
    // 但生成回答时每拍稳定涨十几个，5 这个阈值把噪音和真信号分得开。
    let grew = !switched && prev_count.is_some_and(|prev| count > prev + 5);
    let generating = match signal {
        DoubaoSignal::Active | DoubaoSignal::Waiting => true,
        DoubaoSignal::Terminal => false,
        DoubaoSignal::Unknown => grew,
    };
    let was_generating = track.as_ref().is_some_and(|t| t.generating);
    let was_waiting = track.as_ref().is_some_and(|t| t.waiting);
    // 确认卡第一次出现必须当场推：计时文案这时往往没变（还写着「已处理N分」），
    // 只按文案变化限流会把「轮到你出手」整个吞掉——屏幕还停在「正在工作」。
    let asking_now = signal == DoubaoSignal::Waiting && !was_waiting;
    let known_active = model.tasks.iter().any(|t| {
        t.source == "doubao"
            && t.event.thread_id.as_deref() == Some(session.as_str())
            && t.status().active()
    });

    if generating {
        // 界面计时 15 秒采一次；还没拿到文案时每拍都试，别让第一帧空着。
        // 读空了就沿用上一条：窗口最小化时整棵树会缩成只剩边框，空值不该顶掉已有文案。
        let prev_detail = track.as_ref().map(|t| t.detail.clone()).unwrap_or_default();
        let prev_next = track.as_ref().map(|t| t.next_sample).unwrap_or(0);
        let detail = if at >= prev_next || prev_detail.is_empty() {
            let fresh = detail_from(snap.as_ref());
            if fresh.is_empty() { prev_detail.clone() } else { fresh }
        } else {
            prev_detail.clone()
        };
        let detail_changed = detail != prev_detail;
        // 同一个会话 5 分钟推一次就够：只为把 updated_at 推后，别让闲置隐藏
        // 把还在生成的会话撤掉。每拍都写 state.json 纯属磨损磁盘。
        let stale_push = track
            .as_ref()
            .is_none_or(|t| t.session != session || at - t.last_push >= 300);
        let push = should_push_detail(stale_push, detail_changed, asking_now);
        if push {
            let status = if signal == DoubaoSignal::Waiting {
                Status::Waiting
            } else {
                Status::Working
            };
            let ev = doubao_event(&session, status, &detail, at);
            let _ = model.apply(ev, "doubao", at);
            store.model = model.clone();
            if let Err(e) = save_store(store) {
                eprintln!("配置保存失败: {e}");
            }
            let tail = if detail.is_empty() {
                String::new()
            } else {
                format!("（{detail}）")
            };
            let what = if status == Status::Waiting { "等你确认" } else { "正在生成" };
            println!("[豆包] {what}：{session}{tail}");
        }
        *track = Some(DoubaoTrack {
            session: session.clone(),
            last_push: if push { at } else { track.as_ref().map(|t| t.last_push).unwrap_or(at) },
            last_count: Some(count),
            generating: true,
            detail: detail.clone(),
            next_sample: at + 15,
            suspect: suspect.clone(),
            waiting: signal == DoubaoSignal::Waiting,
            elapsed_raw: raw.clone(),
            elapsed_since,
        });
        let mut notify = reconcile_doubao(model, store, Some(&session), at);
        // 等你确认：球在用户这边，屏幕上要显示，也该响一声。指纹去重保证
        // 同一张确认卡反复上报只响一次。
        if push && signal == DoubaoSignal::Waiting {
            if let Some(task) = latest_task(model, &session, Status::Waiting) {
                notify.insert(0, task);
            }
        }
        return DoubaoOutcome { changed: push || !notify.is_empty(), notify };
    }

    // 界面说结束了（或刚才还在生成、现在稳住了）→ 补一条 done。
    // 这一下不走限流：用户正等着看结果，让他马上知道「跑完了」。
    if was_generating || (signal == DoubaoSignal::Terminal && known_active) {
        // 完成这一刻界面头部会换成「共用时 X 分 Y 秒」，正好当本次用时的交代。
        // 快照读不到（最小化）就留空，绝不编造。
        let detail = detail_from(snap.as_ref());
        let ev = doubao_event(&session, Status::Done, &detail, at);
        let _ = model.apply(ev, "doubao", at);
        store.model = model.clone();
        if let Err(e) = save_store(store) {
            eprintln!("配置保存失败: {e}");
        }
        let tail = if detail.is_empty() {
            String::new()
        } else {
            format!("（{detail}）")
        };
        println!("[豆包] 生成结束：{session}{tail}");
        // last_push 清零：紧接着再生成时 working 要立刻上屏，
        // 不能被 5 分钟限流误挡住（限流只为避免重复写盘，不该吞掉状态翻转）。
        *track = Some(DoubaoTrack {
            session: session.clone(),
            last_push: 0,
            last_count: Some(count),
            generating: false,
            detail,
            next_sample: 0,
            suspect,
            waiting: false,
            elapsed_raw: String::new(),
            elapsed_since: 0,
        });
        let mut notify: Vec<Task> = latest_task(model, &session, Status::Done).into_iter().collect();
        // 顺手把后台那些「读到共用时就结束了」的会话也收尾，它们同样值得响一声。
        notify.extend(reconcile_doubao(model, store, Some(&session), at));
        DoubaoOutcome { changed: true, notify }
    } else {
        // 没在生成、刚才也没在生成：只更新计数，不动任务。
        *track = Some(DoubaoTrack {
            session: session.clone(),
            last_push: track.as_ref().map(|t| t.last_push).unwrap_or(0),
            last_count: Some(count),
            generating: false,
            detail: track.as_ref().map(|t| t.detail.clone()).unwrap_or_default(),
            next_sample: 0,
            suspect,
            waiting: false,
            elapsed_raw: raw,
            elapsed_since,
        });
        let notify = reconcile_doubao(model, store, Some(&session), at);
        DoubaoOutcome { changed: !notify.is_empty(), notify }
    }
}

/// opencode 的跟随状态：每个会话上次推的完整指纹（状态 + 文案）。
/// 只用来判断「这一拍有没有真变化」，不参与状态推导。
#[derive(Default)]
struct OpencodeTrack {
    keys: std::collections::HashMap<String, String>,
    /// 每个会话上次看到的 time_idle（毫秒）。time_idle 推进 = 一轮真的结束了，
    /// 用它独立补报完成，避免 10 秒扫描窗口错过「结束→立刻开下一轮」。
    idles: std::collections::HashMap<String, i64>,
    /// 上次真读库的时刻。库有 500 MB，没必要跟豆包一样 2 秒一拍。
    scanned_at: i64,
}

/// opencode 采样间隔：10 秒足够看清「开始 / 结束」的翻转，又不至于一直读大库。
const OPENCODE_SCAN_SECS: i64 = 10;

/// 本轮是否刚结束：上次见过 idle 且它推进了才算。首次见到会话不报，
/// 避免守护重启后把旧完成翻出来当成「刚结束」再响一声。
fn opencode_turn_completed(prev_idle: Option<i64>, idle_ms: i64) -> bool {
    idle_ms > 0 && prev_idle.is_some_and(|p| idle_ms > p)
}

/// 一轮结束后撤掉该会话残留的 Working / Waiting 记录。新完成用独立 task_id，
/// 不会覆盖旧记录；而 current() 优先挑 Working，不清就会一直显示「正在工作」。
fn retire_opencode_active(model: &mut Model, session: &str) {
    model.tasks.retain(|t| {
        !(t.source == "opencode"
            && t.event.thread_id.as_deref() == Some(session)
            && matches!(t.status(), Status::Working | Status::Waiting))
    });
}

/// 跟随 opencode（CLI 与桌面端共用同一份本地库）。
///
/// 和豆包不同，这里不用读界面：`session_v2` 明写了本轮开始 / 结束时间，
/// `permission` 表有行就是有确认在等你。判定逻辑在 `opencode::classify`，
/// 本函数只负责把结论转成事件、写盘、挑出值得响一嗓的那几条。
fn track_opencode(
    model: &mut Model,
    store: &mut Store,
    track: &mut Option<OpencodeTrack>,
) -> DoubaoOutcome {
    let at = now();
    if let Some(t) = track.as_ref() {
        if at.saturating_sub(t.scanned_at) < OPENCODE_SCAN_SECS {
            return DoubaoOutcome::default();
        }
    }
    let Some(conn) = ai_desktop_pet::opencode::open_db() else {
        return DoubaoOutcome::default();
    };
    let sessions = ai_desktop_pet::opencode::recent_sessions(&conn, at, 24 * 3600);
    let permissions = ai_desktop_pet::opencode::pending_permissions(&conn);
    // 24 小时只用来圈候选；这一轮还算不算「刚结束」，跟豆包同一个宽限期：
    // 完成态超过 idle-grace 就不再上屏，免得旧任务一直挂在三行里。
    let grace = store.idle_grace().max(60);
    // 以旧指纹为底再覆盖：会话暂时滑出窗口时保留它上次的样子，
    // 下次回到窗口里就不会被误当成「新变化」再响一次。
    let mut keys = track
        .as_ref()
        .map(|t| t.keys.clone())
        .unwrap_or_default();
    let mut idles = track
        .as_ref()
        .map(|t| t.idles.clone())
        .unwrap_or_default();
    let mut out = DoubaoOutcome::default();

    // opencode 用量取最近更新的顶层会话：左下角要的是它界面里那个
    // Context / %used（当前会话输入 token ÷ 模型窗口），不是五项累计总量。
    // 预览读的是 state.json，所以用量一变就得落盘，不能等任务变化。
    // 没采样到会话时保留上次的值，别让 WorkBuddy 每拍清 ctx_used 把它抹掉。
    if let Some(s) = sessions.first() {
        if s.tokens > 0 {
            model.opencode_tokens = Some(s.tokens);
        }
        if s.ctx_used > 0 {
            if model.opencode_ctx_used != Some(s.ctx_used) {
                model.opencode_ctx_used = Some(s.ctx_used);
                out.changed = true;
            }
            if let Some(size) = s.ctx_size {
                if model.opencode_ctx_size != Some(size) {
                    model.opencode_ctx_size = Some(size);
                    out.changed = true;
                }
            } else if model.opencode_ctx_size.is_some() {
                // 目录里查不到当前模型的窗口时，宁可不显示百分比，也不能继续
                // 拿上一只模型的窗口去除这一只的 token（会算出 60% 这种错数）。
                model.opencode_ctx_size = None;
                out.changed = true;
            }
        }
    }

    for (i, session) in sessions.iter().enumerate() {
        // time_idle 推进 = 一轮真的结束了。它是独立的完成信号：10 秒扫描窗口
        // 可能刚好错过「结束 → 立刻开下一轮」，之后 busy 又超过 idle，状态就
        // 一直是「正在工作」，完成提示也永远发不出来。这里按 idle 补报一次。
        let idle_ms = session.idle_at;
        let prev_idle = idles.get(&session.id).copied();
        idles.insert(session.id.clone(), idle_ms);
        let just_completed = opencode_turn_completed(prev_idle, idle_ms);

        let title = if session.title.trim().is_empty() {
            if session.directory.trim().is_empty() {
                "opencode".to_string()
            } else {
                session.directory.clone()
            }
        } else {
            session.title.clone()
        };

        if just_completed {
            let done_status = match session.outcome.as_str() {
                "failed" => Status::Error,
                "cancelled" | "canceled" => Status::Interrupted,
                _ => Status::Done,
            };
            let summary = if done_status == Status::Done {
                ai_desktop_pet::opencode::last_assistant_text(&conn, &session.id)
                    .map(|s| ai_desktop_pet::workbuddy::plain_text(&s))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            retire_opencode_active(model, &session.id);
            // 每轮一个独立 task_id，否则同一会话的上一轮终态会挡住这一轮。
            let ev = TaskEvent {
                task_id: format!("oc-{}-{idle_ms}", session.id),
                thread_id: Some(session.id.clone()),
                seq: at.max(1) as u64 * 1000 + i as u64 + 1,
                status: done_status,
                title: title.clone(),
                detail: String::new(),
                agent: "opencode".into(),
                summary,
            };
            if model.apply(ev, "opencode", at).unwrap_or(false) {
                println!("[opencode] 补报完成：{title}（{}）", done_status.label());
                out.changed = true;
                if let Some(task) = latest_task_of(model, "opencode", &session.id, done_status) {
                    out.notify.push(task);
                }
            }
        }

        // opencode 弹选择题时不会写 permission 表，而是在 tool part 里留一个
        // 没跑完的 `question`；先问一句再判定，否则卡片会一直写「正在调用工具」。
        let ask = ai_desktop_pet::opencode::pending_question(&conn, &session.id);
        let Some((status, detail)) =
            ai_desktop_pet::opencode::classify(session, &permissions, ask.as_deref(), at, grace)
        else {
            continue;
        };
        // 工作态把「手里在干什么」顶到实施状态那行；只写日期式的「已处理1分」
        // 太空。活动从库里的 tool part 读，拿不到就退回原来的用时文案。
        let activity = if status == Status::Working {
            ai_desktop_pet::opencode::last_activity(&conn, &session.id)
        } else {
            None
        };
        let detail = match activity {
            Some(a) if !a.is_empty() => format!("{a} · {detail}"),
            _ => detail,
        };
        // 完成态取助手最后一句回复当总结，和 WorkBuddy 走同一套清理/翻页逻辑。
        // 总结正文不落盘，重启后第一拍才补得进来，所以也进变化指纹。
        let summary = if status == Status::Done {
            ai_desktop_pet::opencode::last_assistant_text(&conn, &session.id)
                .map(|s| ai_desktop_pet::workbuddy::plain_text(&s))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let key = format!("{:?}|{}|{}", status, detail, !summary.is_empty());
        keys.insert(session.id.clone(), key.clone());
        // 完成已被 idle 补报覆盖：保留指纹防止后续重复，但不再发一遍事件/响铃。
        if just_completed
            && matches!(status, Status::Done | Status::Error | Status::Interrupted)
        {
            continue;
        }
        let prev = track
            .as_ref()
            .and_then(|t| t.keys.get(&session.id))
            .cloned();
        if prev.as_deref() == Some(key.as_str()) {
            continue;
        }
        let ev = TaskEvent {
            task_id: format!("oc-{}", session.id),
            thread_id: Some(session.id.clone()),
            seq: at.max(1) as u64 * 1000 + i as u64 + 1,
            status,
            title: title.clone(),
            detail: detail.clone(),
            agent: "opencode".into(),
            summary,
        };
        if model.apply(ev, "opencode", at).unwrap_or(false) {
            let tail = if detail.is_empty() {
                String::new()
            } else {
                format!("（{detail}）")
            };
            println!("[opencode] {}：{title}{tail}", status.label());
            out.changed = true;
            // 值得让人抬头看的两类：要你点头、这一轮刚结束。
            if matches!(status, Status::Waiting | Status::Done | Status::Error | Status::Interrupted)
            {
                if let Some(task) = latest_task_of(model, "opencode", &session.id, status) {
                    out.notify.push(task);
                }
            }
        }
    }

    *track = Some(OpencodeTrack {
        keys,
        idles,
        scanned_at: at,
    });
    if out.changed {
        store.model = model.clone();
        if let Err(e) = save_store(store) {
            eprintln!("配置保存失败: {e}");
        }
    }
    out
}

/// opencode 最近还在动（库里 90 秒内有过写入）：CLI 或桌面端任意一端在用。
/// 进程名在 CLI / 桌面端 / node 启动三种形态下都不一样，读库文件时间最稳。
fn opencode_running() -> bool {
    // 优先认进程：CLI、serve、桌面端、pty 的进程名都以 opencode 开头。
    // 之前只看库文件 mtime（90 秒内动过），长时间思考或跑一条慢命令时
    // 库不写就被误判成「已退出」，待命直接结束，等下一次写入才重新跟上——
    // 表现就是任务早开始了、墨水屏迟迟不占用。
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(out) = std::process::Command::new("tasklist")
            .args(["/NH", "/FO", "CSV"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            if text.lines().any(|l| l.trim_start().starts_with("\"opencode")) {
                return true;
            }
        }
    }
    // 桌面端若换了进程名，仍用库文件时间兜底。
    ai_desktop_pet::opencode::recently_active(90)
}

/// DSH 的跟随状态：每个会话上次推的完整指纹（状态 + 文案）。
#[derive(Default)]
struct DshTrack {
    keys: std::collections::HashMap<String, String>,
    scanned_at: i64,
}

/// DSH 采样间隔：缓存 7 KB 一个、每拍全量重读也没成本，6 秒足够。
const DSH_SCAN_SECS: i64 = 6;

/// 跟随 DSH。判定逻辑在 `dsh::classify`，这里只把结论转成事件。
fn track_dsh(model: &mut Model, store: &mut Store, track: &mut Option<DshTrack>) -> DoubaoOutcome {
    let at = now();
    if let Some(t) = track.as_ref() {
        if at.saturating_sub(t.scanned_at) < DSH_SCAN_SECS {
            return DoubaoOutcome::default();
        }
    }
    let sessions = ai_desktop_pet::dsh::recent_sessions(at, 24 * 3600);
    let grace = store.idle_grace().max(60);
    let mut keys = track.as_ref().map(|t| t.keys.clone()).unwrap_or_default();
    let mut out = DoubaoOutcome::default();

    // 左下角：取最近写的会话的上下文占比，预览读 state.json，所以一变就落盘。
    if let Some(s) = sessions.first() {
        if s.tokens > 0 {
            model.dsh_tokens = Some(s.tokens);
        }
        if s.ctx_used != model.dsh_ctx_used {
            model.dsh_ctx_used = s.ctx_used;
            out.changed = true;
        }
        if s.ctx_size != model.dsh_ctx_size {
            model.dsh_ctx_size = s.ctx_size;
            out.changed = true;
        }
    }

    for (i, session) in sessions.iter().enumerate() {
        let Some((status, detail)) = ai_desktop_pet::dsh::classify(session, at, grace) else {
            continue;
        };
        let detail = match ai_desktop_pet::dsh::activity(session) {
            Some(a) if status == Status::Working && !a.is_empty() => format!("{a} · {detail}"),
            _ => detail,
        };
        let summary = if status == Status::Done {
            ai_desktop_pet::dsh::last_assistant_text(session)
                .map(|s| ai_desktop_pet::workbuddy::plain_text(&s))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let key = format!("{:?}|{}|{}", status, detail, !summary.is_empty());
        keys.insert(session.id.clone(), key.clone());
        if track
            .as_ref()
            .and_then(|t| t.keys.get(&session.id))
            .is_some_and(|prev| *prev == key)
        {
            continue;
        }
        let title = if session.title.trim().is_empty() {
            if session.cwd.trim().is_empty() {
                "DeepSeek Harness".to_string()
            } else {
                session.cwd.clone()
            }
        } else {
            session.title.clone()
        };
        let ev = TaskEvent {
            task_id: format!("dsh-{}", session.id),
            thread_id: Some(session.id.clone()),
            seq: at.max(1) as u64 * 1000 + i as u64 + 1,
            status,
            title: title.clone(),
            detail: detail.clone(),
            agent: "dsh".into(),
            summary,
        };
        if model.apply(ev, "dsh", at).unwrap_or(false) {
            let tail = if detail.is_empty() {
                String::new()
            } else {
                format!("（{detail}）")
            };
            println!("[dsh] {}：{title}{tail}", status.label());
            out.changed = true;
            if matches!(status, Status::Waiting | Status::Done | Status::Error | Status::Interrupted)
            {
                if let Some(task) = latest_task_of(model, "dsh", &session.id, status) {
                    out.notify.push(task);
                }
            }
        }
    }

    *track = Some(DshTrack { keys, scanned_at: at });
    if out.changed {
        store.model = model.clone();
        if let Err(e) = save_store(store) {
            eprintln!("配置保存失败: {e}");
        }
    }
    out
}

/// DSH 最近还在跑：优先认进程（桌面端 `DeepSeek Harness.exe`，CLI / Web 是 `dsh`），
/// 认不到再看投影缓存是否 90 秒内被写过。
fn dsh_running() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(out) = std::process::Command::new("tasklist")
            .args(["/NH", "/FO", "CSV"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            if text.lines().any(|l| {
                let l = l.trim_start();
                l.starts_with("\"deepseek harness.exe\"") || l.starts_with("\"dsh.exe\"")
            }) {
                return true;
            }
        }
    }
    ai_desktop_pet::dsh::recently_active(90)
}

/// `dsh status`：打印这次读缓存得到的东西，用来核对屏幕判定对不对。
fn cmd_dsh(args: &Args) -> Result<()> {
    let mode = args.get("arg0").unwrap_or("status");
    if !matches!(mode, "status" | "sessions") {
        anyhow::bail!("未知 dsh 子命令 {mode}，可用 status");
    }
    let at = now();
    match ai_desktop_pet::dsh::sessions_dir() {
        Some(p) => println!("缓存目录：{}", p.display()),
        None => println!("缓存目录：找不到（没装 DeepSeek Harness，或 DSH_HOME / ~/.dsh 不在默认位置）"),
    }
    let sessions = ai_desktop_pet::dsh::recent_sessions(at, 24 * 3600);
    println!("最近 24 小时：{} 个会话", sessions.len());
    for s in &sessions {
        let name = if s.title.trim().is_empty() { &s.cwd } else { &s.title };
        match ai_desktop_pet::dsh::classify(s, at, 24 * 3600) {
            Some((status, detail)) => {
                let tail = if detail.is_empty() { String::new() } else { format!("（{detail}）") };
                println!("  {}：{name}{tail}  [{}]", status.label(), s.id);
            }
            None => println!("  （跳过）：{name}  [{}]", s.id),
        }
        if let Some(a) = ai_desktop_pet::dsh::activity(s) {
            println!("      手里：{a}");
        }
    }
    println!("进程 / 缓存 90 秒内有动静：{}", if dsh_running() { "是" } else { "否" });
    Ok(())
}

/// 取某个豆包会话最新的那条指定状态记录（响铃/提醒要用它的 id 算指纹）。
fn latest_task(model: &Model, session: &str, status: Status) -> Option<Task> {
    latest_task_of(model, "doubao", session, status)
}

/// 按来源取某个会话最新的那条指定状态记录。响铃指纹与上屏都靠它。
fn latest_task_of(model: &Model, source: &str, session: &str, status: Status) -> Option<Task> {
    model
        .tasks
        .iter()
        .filter(|t| {
            t.source == source
                && t.event.thread_id.as_deref() == Some(session)
                && t.status() == status
        })
        .max_by_key(|t| (t.updated_at, t.event.seq))
        .cloned()
}

/// 豆包窗口已经不在（用户退出/关闭程序）：这时读不到任何会话，它的状态也
/// 无从核实。旧做法是把记录标成「未确认」再留 30 分钟——人都退出了，屏上还
/// 挂着「后台运行 · 未确认」就是误报。直接撤下所有活跃豆包记录，不响铃、不兜底。
fn retire_doubao(model: &mut Model, store: &mut Store) -> bool {
    let before = model.tasks.len();
    model.tasks.retain(|t| !(t.source == "doubao" && t.status().active()));
    if model.tasks.len() == before {
        return false;
    }
    if model
        .selected
        .as_ref()
        .is_some_and(|key| !model.tasks.iter().any(|t| &t.key() == key))
    {
        model.selected = None;
    }
    store.model = model.clone();
    if let Err(e) = save_store(store) {
        eprintln!("配置保存失败: {e}");
    }
    println!("[豆包] 窗口已退出，撤下 {} 条未核实记录", before - model.tasks.len());
    true
}

/// 后台未确认标注（与 model 层同一份文案，屏幕渲染也按它判定）。
const UNCONFIRMED: &str = ai_desktop_pet::model::UNCONFIRMED_SUFFIX;
/// 后台读数最多保留这么久，超过就当这条记录已经没法核实，交给闲置退场规则。
const UNCONFIRMED_SECS: i64 = ai_desktop_pet::model::UNCONFIRMED_SECS;

fn doubao_event(session: &str, status: Status, detail: &str, at: i64) -> TaskEvent {
    TaskEvent {
        task_id: ai_desktop_pet::doubao::task_id(session),
        thread_id: Some(session.to_string()),
        // 毫秒级：手动推送的 seq 是毫秒时间戳，用秒会被它们按大小压住。
        seq: at.max(1) as u64 * 1000,
        status,
        title: session.to_string(),
        detail: detail.to_string(),
        agent: "豆包工作".into(),
        summary: String::new(),
    }
}

/// 收尾那些「界面已经看不到，但 state 里还写着在跑」的豆包会话。
///
/// 豆包所有会话共用一棵树，切走之后只剩侧边栏一行名字：读不到状态不等于
/// 它还在跑，也不等于它停了。所以这里只做两件确定的事——读数里已经带上
/// 「共用时…」的（读到那一刻就结束了）补完成；其余降级成「未确认」，别让
/// 屏幕替一个看不见的会话继续声称「正在工作」。
fn reconcile_doubao(
    model: &mut Model,
    store: &mut Store,
    current: Option<&str>,
    at: i64,
) -> Vec<Task> {
    let pending: Vec<Task> = model
        .tasks
        .iter()
        .filter(|t| {
            t.source == "doubao"
                && t.status().active()
                && current != t.event.thread_id.as_deref()
        })
        .cloned()
        .collect();
    let mut changed = false;
    let mut finished = Vec::new();
    for (i, t) in pending.into_iter().enumerate() {
        let detail = t.event.detail.trim().to_string();
        // 同一秒里可能补多条：seq 按毫秒递增，否则后一条会被前一条挡在门外。
        let at_i = at + i as i64;
        // 界面明说过「共用时」：结束是确定的，补一条完成。
        if detail.starts_with("共用时") {
            let ev = doubao_event(&t.event.title, Status::Done, &detail, at_i);
            let _ = model.apply(ev, "doubao", at);
            println!("[豆包] 后台记录已完成：{}", t.event.title);
            if let Some(task) = latest_task(model, &t.event.title, Status::Done) {
                finished.push(task);
            }
            changed = true;
            continue;
        }
        // 等待确认的球在用户这边，不需要标注；保留原样。
        // `detail` 刚被 trim 过，尾巴上的空格和标点会和常量对不上，比较前两边都收一下，
        // 否则「已确认过的记录」每拍都会被再追加一遍，屏上出现「· 未确认 · 未确认」。
        if t.status() == Status::Waiting || detail.ends_with(UNCONFIRMED.trim()) {
            continue;
        }
        if at.saturating_sub(t.updated_at) > UNCONFIRMED_SECS {
            continue;
        }
        let marked = format!("{detail}{UNCONFIRMED}");
        let ev = doubao_event(&t.event.title, t.status(), &marked, at_i);
        let _ = model.apply(ev, "doubao", at);
        changed = true;
    }
    if changed {
        store.model = model.clone();
        if let Err(e) = save_store(store) {
            eprintln!("配置保存失败: {e}");
        }
    }
    finished
}


/// 只在画面签名变化时推送。签名涵盖状态、标题、进度与当前选中项，
/// 没有真实变化就一个字节都不发——电子墨水屏刷新很贵，也不该无谓闪烁。
/// 把当前模型渲染上屏；画面没变就不重刷。
///
/// 花絮就在这里取：**只有确定要更新页面时**才去 WorkBuddy 界面读一次当前那条，
/// 读到的内容并进同一帧一起推上去。没有独立的定时轮询——界面自己换了十几条
/// 而任务状态没变时，设备不跟着闪屏；一旦要更新页面（状态、进度、占用变化，
/// 或按了键），推上去的就是那一刻界面正在显示的花絮。
async fn push_if_changed(
    dev: &Device,
    model: &mut Model,
    store: &mut Store,
    fonts: &Fonts,
    fmt: ImageFormat,
    frame: usize,
    last_sig: &mut Option<String>,
    last_push_at: &mut Option<i64>,
) -> bool {
    // 换肤 / Web 后台改配置都直接写 state.json：每帧读回一次，守护不用重启。
    // 放进签名渲染之前，配置一变这一帧就会因为 sig 不同而刷到设备上。
    if let Some(settings) = disk_settings() {
        model.settings.agents = settings.agents;
        model.settings.labels = settings.labels;
        model.settings.fields = settings.fields;
        if settings.pet_skin != model.settings.pet_skin {
            model.settings.pet_skin = settings.pet_skin;
        }
    } else if let Some(s) = disk_pet_skin() {
        model.settings.pet_skin = s;
    }
    let phase = if model.settings.animation { frame } else { 0 };
    let mut scene = layout::draw(model, now(), phase);
    // 签名必须用**不含动画相位**的那一版：phase 每推一次就 +1，把它的产物
    // 算进签名，下一拍必然「和上一帧不同」，于是 2 秒一推、永远停不下来——
    // 屏幕上看着就是两秒闪一次。动画只在真的要换页时顺带变一格。
    let mut sig = layout::draw(model, now(), 0).to_string();
    let content_changed = last_sig.as_ref() != Some(&sig);
    // 内容没变但长程任务在跑：宠物不能一直钉着不动。距上次推送 8 秒以上
    // 就强推一帧动画（签名仍用 phase=0，内容变了才走完整流程）。
    let anim_due = model.settings.animation
        && last_push_at.is_some_and(|t| now() - t >= 8)
        && model.current(now()).is_some_and(|t| {
            t.status() == Status::Working || t.status() == Status::Waiting
        });
    if !content_changed && !anim_due {
        return false;
    }
    // 真的要刷新页面了，顺带把界面当刻的花絮取回来，和这一帧同步上屏。
    // 读不到（窗口最小化、气泡已关、UIA 被占）就沿用上一句，绝不阻塞推送。
    if let Some(quip) = uia::current_quip() {
        if model.set_live_quip(&quip) {
            println!("[花絮] {quip}");
            store.model = model.clone();
            if let Err(e) = save_store(store) {
                eprintln!("配置保存失败: {e}");
            }
            scene = layout::draw(model, now(), phase);
            sig = layout::draw(model, now(), 0).to_string();
            // 花絮不在这一屏上（比如完成页）时，别为了它白刷一次墨水屏。
            if last_sig.as_ref() == Some(&sig) {
                return false;
            }
        }
    }
    let png = match raster::to_png(&scene, fonts) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("渲染失败: {e}");
            return false;
        }
    };
    match dev.show_with_format(&png, fmt).await {
        Ok(()) => match model.current(now()) {
            Some(t) => println!("已推送：{} · {}", t.label(), t.event.title),
            None => println!("已推送：等待任务"),
        },
        // 结果未知时按约定不重发，也不当作失败。
        Err(zectrix_sdk::Error::ResultUnknown) => {
            eprintln!("设备未确认显示结果（ResultUnknown），不重试；请在设备上目检");
        }
        Err(e) => eprintln!("推送失败（不重试）: {e}"),
    }
    // 失败也记录签名：宁可停在旧画面，也不对同一帧反复重刷。
    *last_sig = Some(sig);
    *last_push_at = Some(now());
    true
}

/// 把现成的场景树推到设备（语音页、过渡页用：它们不属于 `Model` 的正常排版）。
///
/// 返回是否真的推了：签名相同就不推，避免对一个静态页面反复刷墨水屏。
async fn push_scene(
    dev: &Device,
    scene: serde_json::Value,
    fonts: &Fonts,
    fmt: ImageFormat,
    last_sig: &mut Option<String>,
) -> bool {
    let sig = scene.to_string();
    if last_sig.as_ref() == Some(&sig) {
        return false;
    }
    let png = match raster::to_png(&scene, fonts) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("渲染失败: {e}");
            return false;
        }
    };
    match dev.show_with_format(&png, fmt).await {
        Ok(()) => {}
        Err(zectrix_sdk::Error::ResultUnknown) => {
            eprintln!("设备未确认显示结果（ResultUnknown），不重试；请在设备上目检");
        }
        Err(e) => eprintln!("推送失败（不重试）: {e}"),
    }
    *last_sig = Some(sig);
    true
}

/// 可以投递的会话：正在跑/等确认的排前面，其余按最近活动补到最多 8 个。
///
/// **id 用 `thread_id`（基础会话 UUID），不是 `task_id`**：task_id 带轮次后缀
/// （`…-u1794204456`），而深链 `workbuddy://chat/<id>` 只认基础 id。之前用
/// task_id，选「别的会话」时其实切不过去，文字会落回原来那个会话里。
///
/// 候选范围是「Watcher 扫得到的会话」（最近 12 小时有活动）：包括已经答完的。
/// 语音是在接着手上的活说，但用户明确要投给另一个会话时，那个会话多半刚用过。
fn voice_targets(model: &Model, at: i64) -> Vec<voice::Target> {
    const MAX: usize = 8;
    let mut out: Vec<voice::Target> = Vec::new();
    // 先放正在跑的：它们是「顺手补一句」最可能的目标，排在前面不用按键找。
    for t in model.running(at) {
        push_target(&mut out, &t);
    }
    for t in model.live(at) {
        if out.len() >= MAX {
            break;
        }
        push_target(&mut out, &t);
    }
    out.truncate(MAX);
    out
}

fn push_target(out: &mut Vec<voice::Target>, t: &Task) {
    // WorkBuddy 走界面粘贴；opencode 走 CLI，直接把文字送进同一会话。
    if !matches!(t.source.as_str(), "workbuddy" | "opencode") {
        return;
    }
    let id = t
        .event
        .thread_id
        .clone()
        .unwrap_or_else(|| t.event.task_id.clone());
    if id.is_empty() || out.iter().any(|x| x.session == id) {
        return;
    }
    out.push(voice::Target {
        session: id,
        title: t.event.title.clone(),
        source: t.source.clone(),
    });
}

/// 转写进程的共享槽：`Ready` 那一半是常驻 worker，`busy` 表示正在预热。
///
/// 为什么不是简单的 `Option<Asr>`：预热是后台任务，转写请求可能正好在预热途中
/// 到达。没有 `busy` 标志只能靠「槽里有没有值」判断，分不清「还没开始」和
/// 「正在加载」——前者该自己拉一个，后者该等，重复拉会多占一份 1.5 GB 模型。
type AsrSlot = Arc<(Mutex<Option<voice::Asr>>, AtomicBool)>;

/// 后台预热转写进程。
///
/// 模型加载实测 6.9 秒（1.5 GB 权重 + CUDA 初始化），推理只要 1 秒。首次录音才
/// 拉进程的话，用户从松手到看见字要等 8 秒，体感就是「语音很慢」；而设备被占用
/// 时用户多半马上要说话，提前拉起能把这个等待藏进他自己的操作时间里。
///
/// 失败只打一行提示：没装 Python / 没装 whisper 的人本来就用不了语音，不能因此
/// 影响宠物本身的推送。
fn warm_asr(slot: &AsrSlot) {
    let (lock, busy) = &**slot;
    if busy.swap(true, Ordering::SeqCst) {
        return; // 已经有一份在预热
    }
    if lock.lock().map(|g| g.is_some()).unwrap_or(false) {
        busy.store(false, Ordering::SeqCst);
        return;
    }
    let slot = Arc::clone(slot);
    tokio::spawn(async move {
        let started = std::time::Instant::now();
        let spawned = tokio::task::spawn_blocking(voice::Asr::spawn).await;
        let (lock, busy) = &*slot;
        match spawned {
            Ok(Ok(worker)) => {
                let model = worker.model.clone();
                if let Ok(mut g) = lock.lock() {
                    if g.is_none() {
                        *g = Some(worker);
                    }
                }
                println!(
                    "[语音] 转写模型已预热（{model}，{:.1} 秒），首次录音不用再等加载",
                    started.elapsed().as_secs_f32()
                );
            }
            Ok(Err(e)) => println!("[语音] 预热跳过（真要用时再试）：{e}"),
            Err(e) => println!("[语音] 预热任务异常：{e}"),
        }
        busy.store(false, Ordering::SeqCst);
    });
}

/// 转写一段录音。优先用预热好的进程，没有才现场拉一个。
///
/// 转写失败就把进程丢掉重起：whisper 崩过一次之后，同一个进程再问也是坏的，
/// 留着只会让后面每一段都失败。
async fn transcribe_voice(slot: &AsrSlot, wav: &Path) -> Result<String> {
    let (lock, busy) = &**slot;
    // 预热可能还在加载：等它，别同时拉第二个 python。
    let mut worker = None;
    for _ in 0..100 {
        if let Ok(mut g) = lock.lock() {
            if let Some(w) = g.take() {
                worker = Some(w);
                break;
            }
        }
        if !busy.load(Ordering::SeqCst) {
            break; // 没在预热（也没预热成功），自己拉
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    let mut worker = match worker {
        Some(w) => w,
        None => {
            let w = tokio::task::spawn_blocking(voice::Asr::spawn).await??;
            println!("[语音] 转写进程就绪（模型 {}）", w.model);
            w
        }
    };
    let path = wav.to_path_buf();
    let (worker, result) = tokio::task::spawn_blocking(move || {
        let r = worker.transcribe(&path);
        (worker, r)
    })
    .await?;
    match result {
        Ok(text) => {
            if let Ok(mut g) = lock.lock() {
                *g = Some(worker);
            }
            Ok(text)
        }
        Err(e) => {
            drop(worker);
            Err(e)
        }
    }
}

/// 把草稿投进目标会话。WorkBuddy 只粘贴、不回车——识别错字还有机会在电脑上改；
/// opencode 没有可粘贴的界面输入框，第一次确认只锁定目标，第二次走 CLI 发送。
async fn deliver_voice(draft: voice::Draft) -> Result<String> {
    let text = draft.text.clone();
    let target = draft.target().cloned();
    if let Some(t) = target.as_ref().filter(|t| t.source == "opencode") {
        // 终端没有可定位的输入框控件：写剪贴板 + 聚焦终端 + Ctrl+V，不回车。
        // 用户可以在电脑上改错别字或增减内容，15 秒内再按一次确认键才发送。
        voice::paste_to_terminal(&t.title, &text)?;
        return Ok(format!("已粘贴到「{}」输入框（未发送）", t.title));
    }
    // 目标就是当前显示的那个会话就不切：切会话要唤起深链，会抢焦点、动窗口，
    // 而单会话场景压根不需要——之前「一按确认窗口就缩小」正是这类多余动作。
    let need_switch = target
        .as_ref()
        .is_some_and(|t| draft.current.as_deref() != Some(t.session.as_str()));
    let what = match (&target, need_switch) {
        (Some(t), true) => format!("已粘贴到「{}」的输入框（未发送）", t.title),
        (Some(_), false) => "已粘贴到当前会话的输入框（未发送）".to_string(),
        (None, _) => "已粘贴到当前输入框（未发送）".to_string(),
    };
    tokio::task::spawn_blocking(move || -> Result<()> {
        if let Some(t) = target.filter(|_| need_switch) {
            voice::open_session(&t.session)?;
            // 深链切会话要时间：窗口起来、组件重建完再粘贴，否则粘到上一个会话里。
            // 实测 800ms 偶尔不够（会话多、列表在滚动），给到 1.2 秒。
            std::thread::sleep(Duration::from_millis(1200));
        }
        voice::deliver(&text, false)
    })
    .await??;
    Ok(what)
}

/// 总结页此刻还该不该存在：开关关掉、任务不再是完成态、或文本没了，都该退回主界面。
fn summary_visible(model: &Model, at: i64) -> bool {
    model.settings.summary_enabled
        && model
            .current(at)
            .is_some_and(|t| t.status() == Status::Done && !t.event.summary.is_empty())
}

/// 第二次确认：把已经准备好的那一条发出去。
///
/// 两边都只按回车、不重新粘贴：两段之间用户可能已经在输入框里改过错字。
/// opencode 的终端输入框没有 UIA 节点，第一次确认已经用 Ctrl+V 把文字贴进去，
/// 这里只需确认终端仍在前台再按回车。
async fn send_voice(target: Option<voice::Target>, _text: String) -> Result<()> {
    if let Some(t) = target.as_ref().filter(|t| t.source == "opencode") {
        let hint = t.title.clone();
        tokio::task::spawn_blocking(move || voice::enter_in_terminal(&hint)).await??;
        return Ok(());
    }
    tokio::task::spawn_blocking(voice::press_enter).await??;
    Ok(())
}

fn describe(model: &Model) -> String {
    let at = now();
    let current = model.current(at);
    let running = model.running(at);
    let mut out = String::new();
    match &current {
        Some(t) => {
            out.push_str(&format!("当前：{} · {}\n", t.label(), t.event.title));
            out.push_str(&format!("来源：{}", t.source));
            let age = at.saturating_sub(t.updated_at);
            out.push_str(&format!(" · {} 秒前更新\n", age.max(0)));
            if !t.event.detail.is_empty() {
                out.push_str(&format!("详情：{}\n", t.event.detail));
            }
        }
        None => out.push_str("当前：无任务（等待任务）\n"),
    }
    out.push_str(&format!(
        "进行中/等待：{} 个｜已知任务：{} 个｜跟随：{}｜动画：{}｜提示音：{}（音量 {}）\n",
        running.len(),
        model.tasks.len(),
        if model.settings.follow_enabled {
            "开"
        } else {
            "关"
        },
        if model.settings.animation {
            "开"
        } else {
            "关"
        },
        if model.settings.sound_enabled {
            "开"
        } else {
            "关"
        },
        model.settings.volume
    ));
    out
}

fn write_png(path: &Path, png: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, png).with_context(|| format!("无法写入 {}", path.display()))?;
    Ok(())
}

fn label_of(model: &Model) -> String {
    model
        .current(now())
        .map(|t| match t.status() {
            Status::Working => "working",
            Status::Waiting => "waiting",
            Status::Done => "done",
            Status::Error => "error",
            Status::Stopped => "stopped",
            Status::Interrupted => "interrupted",
            Status::Unknown => "unknown",
        })
        .unwrap_or("idle")
        .to_string()
}

/// `--skin` 只覆盖本次预览/推送，不落盘：先看效果再决定要不要 `skin set`。
fn with_model(args: &Args, store: &mut Store) -> Model {
    let mut model = with_model_inner(args, store);
    if let Some(v) = args.get("skin") {
        match Skin::parse(v) {
            Some(s) => {
                // 预览要能一眼看清某个造型，所以连每只 Agent 的皮肤一起盖掉；
                // 只改全局字段的话，同屏的另一只仍会用各自的皮肤，看不出整体效果。
                // 但要守造型归属：豆包芽只给豆包、六只猫只给 WorkBuddy，
                // 否则预览出来的就是「豆包顶着猫」这种不存在的组合。
                for (source, profile) in model.settings.agents.iter_mut() {
                    if s.fits(source) {
                        profile.skin = s.id().into();
                    }
                }
                if s.fits("workbuddy") {
                    model.settings.pet_skin = s.id().into();
                }
            }
            None => eprintln!("未知造型 {v}，用 `skin list` 看可选造型；本次沿用 {}", model.settings.pet_skin),
        }
    }
    // `preview --summary [页码]`：直接渲染总结页，用于调版式和出文档配图。
    if let Some(v) = args.get("summary") {
        model.summary_page = Some(v.parse::<usize>().unwrap_or(0));
    }
    model
}

/// 内存注入三条示例任务：纯虚构标题，不落盘、不碰真实会话。
/// 用来生成 README 的三只同屏样张，也用于验证同屏布局。
fn inject_multi_demo(model: &mut Model, at: i64) {
    let _ = model.apply(
        TaskEvent {
            task_id: "demo-wb".into(),
            thread_id: Some("demo-wb-chat".into()),
            seq: 1,
            status: Status::Working,
            title: "整理项目周报".into(),
            detail: "正在读取文件".into(),
            agent: "WorkBuddy".into(),
            summary: String::new(),
        },
        "workbuddy",
        at - 2,
    );
    let _ = model.apply(
        TaskEvent {
            task_id: "demo-db".into(),
            thread_id: Some("demo-db-chat".into()),
            seq: 1,
            status: Status::Working,
            title: "整理阅读笔记".into(),
            detail: "继续处理任务中".into(),
            agent: "豆包工作".into(),
            summary: String::new(),
        },
        "doubao",
        at - 1,
    );
    let _ = model.apply(
        TaskEvent {
            task_id: "demo-oc".into(),
            thread_id: Some("demo-oc-chat".into()),
            seq: 1,
            status: Status::Working,
            title: "整理待办清单".into(),
            detail: "正在读取文件".into(),
            agent: "opencode".into(),
            summary: String::new(),
        },
        "opencode",
        at,
    );
}

fn with_model_inner(args: &Args, store: &mut Store) -> Model {
    let mut model = store.model.clone();
    if args.has("demo-multi") {
        // 演示只画这两条，别让 state.json 里的真实历史任务混进预览。
        model.tasks.clear();
        model.ctx_used = None;
        model.ctx_size = None;
        inject_multi_demo(&mut model, now());
        model.demo_badge = true;
        model.quip.clear();
        return model;
    }
    match args.get("demo").map(parse_status) {
        Some(Ok(demo)) => {
            // 演示状态只存在于内存，绝不写入任务历史。
            model.demo = demo;
            model
        }
        Some(Err(e)) => {
            eprintln!("{e}");
            model
        }
        None => {
            let mut watcher = Watcher::new(workbuddy_root());
            if let Some(stem) = args.get("session") {
                // 只看这一个会话：否则当前任务会被其它会话更新的记录顶掉。
                let prefix = format!("{stem}-");
                model
                    .tasks
                    .retain(|t| t.source != "workbuddy" || t.event.task_id.starts_with(&prefix));
                watcher = watcher.only(stem);
            }
            scan_into(&mut model, &mut watcher);
            // 单会话预览不落盘：避免把其它会话的任务从状态缓存里抹掉。
            if args.get("session").is_none() {
                store.model = model.clone();
                let _ = save_store(store);
            }
            model
        }
    }
}

/// 位置参数：Args 把命令后的裸词依次存成 argN。
fn positional(args: &Args) -> Vec<&str> {
    args.flags
        .iter()
        .filter(|(k, _)| k.starts_with("arg"))
        .map(|(_, v)| v.as_str())
        .collect()
}

/// Buddy 图鉴造型：list / set，落盘到 state.json，守护下一帧自动生效。
fn cmd_skin(args: &Args) -> Result<()> {
    let pos = positional(args);
    let store = load_store();
    let current = Skin::parse(&store.model.settings.agent("workbuddy").skin).unwrap_or_default();
    let action = pos.first().copied().unwrap_or("list");
    match action {
        "list" | "ls" => {
            println!("Buddy 图鉴（当前：{} · {}）", current.name(), current.id());
            for s in Skin::ALL {
                println!(
                    "  {} {:<8} {:<10} {:<12} {}",
                    if s == current { "*" } else { " " },
                    s.id(),
                    s.name(),
                    match s.owner() { "doubao" => "豆包专属", "opencode" => "opencode 专属", _ => "WorkBuddy" },
                    s.desc()
                );
            }
            println!("\n切换：ai-desktop-pet skin set <id>");
            println!("设备上：长按上/下键挨个换（设备正在显示宠物时即可，换完立刻上屏并记住）");
            println!("临时试看：ai-desktop-pet preview --demo working --skin <id> --out <路径>");
            Ok(())
        }
        "current" | "now" => {
            println!("{}（{}）", current.name(), current.id());
            Ok(())
        }
        "set" => {
            let id = pos
                .get(1)
                .context("用法：ai-desktop-pet skin set <pixel|abacus|fortune|astro>")?;
            set_skin(id)
        }
        other => set_skin(other),
    }
}

/// 任务总结：开关与本地预览。
///
/// `show` 会重新扫一遍会话再打印分页结果——总结正文不落盘（见 `Event.summary`
/// 的 serde(skip)），所以只能现场从会话记录里取，不能从 state.json 读。
fn cmd_summary(args: &Args) -> Result<()> {
    let action = args
        .get("action")
        .or_else(|| args.get("arg0"))
        .unwrap_or("show")
        .to_ascii_lowercase();
    let mut store = load_store();
    match action.as_str() {
        "on" | "enable" | "off" | "disable" => {
            store.model.settings.summary_enabled = action.starts_with("on") || action.starts_with("enable");
            let on = store.model.settings.summary_enabled;
            save_store(&store)?;
            println!(
                "任务总结：{}",
                if on {
                    "已开启（完成后按 ↓ 翻页查看，读最后一轮回复正文，仅内存）"
                } else {
                    "已关闭（不再读取助手回复正文，完成页只显示「任务完成」）"
                }
            );
        }
        _ => {
            let mut watcher = Watcher::new(workbuddy_root());
            let mut model = store.model.clone();
            scan_into(&mut model, &mut watcher);
            match model.current(now()) {
                Some(t) if !t.event.summary.is_empty() => {
                    let pages = layout::summary_pages(&t.event.summary);
                    println!("当前任务：{} · {}", t.label(), t.event.title);
                    println!(
                        "总结 {} 字，{} 页（设备上按 ↓ 进入，↑↓ 翻页，确认退出）",
                        t.event.summary.chars().count(),
                        pages.len()
                    );
                    for (i, page) in pages.iter().enumerate() {
                        println!("--- 第 {}/{} 页 ---", i + 1, pages.len());
                        for line in page {
                            println!("{line}");
                        }
                    }
                }
                Some(t) => println!(
                    "当前任务「{}」没有可显示的总结（定时任务、已删会话，或这一轮还没有回复）",
                    t.event.title
                ),
                None => println!("当前没有正在跟踪的任务"),
            }
        }
    }
    Ok(())
}

fn set_skin(value: &str) -> Result<()> {
    let skin = Skin::parse(value).with_context(|| {
        format!("未知造型 {value}；可用 {}", Skin::ALL.iter().map(|s| s.id()).collect::<Vec<_>>().join(" / "))
    })?;
    // `skin set` 改的是 WorkBuddy 的造型；小豆、小码都是各自 Agent 的专属形象，
    // 只能在 Web 后台按 Agent 选——一只 Agent 一套形象，混用会认错人。
    if !skin.fits("workbuddy") {
        let owner = match skin.owner() {
            "doubao" => "豆包",
            "opencode" => "opencode",
            _ => "WorkBuddy",
        };
        anyhow::bail!(
            "{} 是{}的专属造型，不能在命令行给 WorkBuddy 设。请在 Web 后台按 Agent 改",
            skin.name(),
            owner
        );
    }
    let mut store = load_store();
    store.model.settings.pet_skin = skin.id().into();
    // 同步到 per-agent 配置：同屏布局读的是 agents[workbuddy].skin。
    let mut profile = store.model.settings.agent("workbuddy");
    profile.skin = skin.id().into();
    store.model.settings.agents.insert("workbuddy".into(), profile);
    // 显式写入：否则 save_store 的合并会认为「磁盘值更权威」而把本次切换吞掉。
    store.skin_explicit = true;
    save_store(&store)?;
    println!("已切换造型：{}（{}）", skin.name(), skin.id());
    println!("守护下一帧自动生效；想立刻看一次：ai-desktop-pet push --demo working");
    Ok(())
}

/// 图鉴里的下一只/上一只，走到头绕回去。
///
/// 只在 WorkBuddy 的六套里循环：豆包芽是豆包的专属造型，长按上/下键不该
/// 把 WorkBuddy 换成一个人形——那会把屏幕变成「豆包和 WorkBuddy 都顶着人」。
///
/// 单独拎出来是为了能单测：`cycle_skin` 要落盘，测试里不该碰 state.json。
fn step_skin(cur: Skin, step: i32) -> Skin {
    let list = Skin::for_agent("workbuddy");
    let n = list.len() as i32;
    // 当前造型不在这一组里（比如手工改成了豆包芽）时，按方向落到组的两端：
    // 往下就是第一只，往上就是最后一只，别顺手切成人形。
    let at = match list.iter().position(|s| *s == cur) {
        Some(i) => i as i32,
        None if step > 0 => n - 1,
        None => 0,
    };
    list[(((at + step) % n + n) % n) as usize]
}

/// 设备端换造型：内存、磁盘一起改，下一次渲染就能取到。
///
/// 必须落盘——`push_if_changed` 每帧先从 `state.json` 读一次造型（那是
/// `skin set` 与守护之间的唯一同步点），只改内存会被它当场盖回去。
/// `skin_explicit` 只在这次写入时置位，否则 `save_store` 的合并规则会认为
/// 「磁盘上的旧值更权威」，把刚换的猫吞掉。
fn cycle_skin(model: &mut Model, store: &mut Store, step: i32) -> Skin {
    let cur = Skin::parse(&model.settings.pet_skin).unwrap_or_default();
    let next = step_skin(cur, step);
    model.settings.pet_skin = next.id().into();
    let mut profile = model.settings.agent("workbuddy");
    profile.skin = next.id().into();
    model.settings.agents.insert("workbuddy".into(), profile);
    store.model = model.clone();
    store.skin_explicit = true;
    if let Err(e) = save_store(store) {
        eprintln!("造型保存失败：{e}");
    }
    store.skin_explicit = false;
    next
}

async fn cmd_preview(args: &Args) -> Result<()> {
    let mut store = load_store();
    let model = with_model(args, &mut store);
    let frame = args.get("frame").and_then(|f| f.parse().ok()).unwrap_or(0);
    let scene = layout::draw(&model, now(), frame);
    if args.has("scene") {
        println!("{}", serde_json::to_string_pretty(&scene)?);
        return Ok(());
    }
    let png = raster::to_png(&scene, &Fonts::load()?)?;
    let path = args
        .get("out")
        .map(PathBuf::from)
        .unwrap_or_else(|| out_dir().join(format!("pet-{}.png", label_of(&model))));
    write_png(&path, &png)?;
    print!("{}", describe(&model));
    println!("画布：400×300 连续灰阶（未量化、未抖动）");
    println!("预览：{}（{} 字节）", path.display(), png.len());
    Ok(())
}

async fn cmd_sessions(_args: &Args) -> Result<()> {
    let mut watcher = Watcher::new(workbuddy_root());
    println!("会话根目录：{}", watcher.root().display());
    let events = watcher.scan()?;
    if events.is_empty() {
        println!("没有可跟随的会话（最近 12 小时无活动或目录为空）");
    }
    for (e, at) in events {
        println!(
            "{:<26} {:<10} {}  [{}]",
            e.task_id,
            match e.status {
                Status::Working => "工作",
                Status::Waiting => "等你处理",
                Status::Done => "完成",
                Status::Error => "出错",
                Status::Stopped => "已停止",
                Status::Interrupted => "已打断",
                Status::Unknown => "待确认",
            },
            e.title,
            at
        );
    }
    Ok(())
}

async fn cmd_check(args: &Args) -> Result<()> {
    let store = load_store();
    let target = args.get("target").map(str::to_string).or(store.target);
    let dev = device::open(target.as_deref()).await?;
    println!(
        "已连接: id={} name={} addr={}",
        dev.summary.id, dev.summary.name, dev.summary.address
    );
    match dev.status().await {
        Ok(s) => println!(
            "电量 {:?}% | 充电 {:?} | RSSI {:?} dBm",
            s.battery_percent, s.charging, s.wifi_rssi_dbm
        ),
        Err(e) => println!("读取状态失败: {e}"),
    }
    let p = dev.palette();
    println!("色板 gray4={:?}", p.gray4);
    println!("色板 gray16={:?}", p.gray16);
    dev.close().await?;
    println!("已断开（未推送任何画面）");
    Ok(())
}

/// 交互确认：读不到输入（管道/非交互）就按「否」处理，不挂住脚本。
fn confirm(prompt: &str) -> bool {
    print!("{prompt} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes" | "是"
    )
}

/// 首次使用引导：先讲清现状，再连设备、生成预览、按用户确认推送、按需开自启。
/// 每一步都允许失败而不中断——连不上设备仍能看预览、设自启，修正后重跑即可。
async fn cmd_init(args: &Args) -> Result<()> {
    let mut store = load_store();
    println!("WorkBuddy 宠物 · 初始化\n");

    // 1. 现状：把「程序当前认到的配置」先摆出来，用户才能判断哪里不对。
    let sessions = workbuddy_root();
    println!("数据目录      {}", data_dir().display());
    println!(
        "状态缓存      {}（{} 个任务）",
        state_path().display(),
        store.model.tasks.len()
    );
    println!(
        "WorkBuddy    会话 {} ｜进程 {}",
        if sessions.is_dir() {
            "已找到"
        } else {
            "未找到（先启动一次 WorkBuddy）"
        },
        if workbuddy_running() {
            "正在运行"
        } else {
            "未运行"
        }
    );
    println!(
        "已保存设备    {}",
        store.target.as_deref().unwrap_or("（未设置）")
    );
    println!(
        "当前设置      跟随 {}｜提示音 {}（音量 {}）｜动画 {}｜格式 {}",
        if store.model.settings.follow_enabled {
            "开"
        } else {
            "关"
        },
        if store.model.settings.sound_enabled {
            "开"
        } else {
            "关"
        },
        store.model.settings.volume,
        if store.model.settings.animation {
            "开"
        } else {
            "关"
        },
        store.format
    );

    // 2. 设备
    println!("\n[1/3] 连接设备");
    let mut target = args
        .get("target")
        .map(str::to_string)
        .or(store.target.clone());
    // 用户显式写下的地址就有价值：先存起来，连不上也不至于下次还要再输一遍。
    if let Some(t) = args.get("target").map(str::to_string) {
        if store.target.as_deref() != Some(t.as_str()) {
            store.target = Some(t);
            save_store(&store)?;
            println!(
                "  已保存设备地址：{}",
                store.target.as_deref().unwrap_or_default()
            );
        }
    }
    if target.is_none() {
        println!("  未指定地址：自动发现（最多 5 秒）…");
    }
    let mut dev: Option<Device> = None;
    match device::open(target.as_deref()).await {
        Ok(d) => {
            println!(
                "  已连接  id={}  name={}  addr={}",
                d.summary.id, d.summary.name, d.summary.address
            );
            match d.status().await {
                Ok(s) => println!(
                    "  电量 {:?}%｜充电 {:?}｜信号 {:?} dBm",
                    s.battery_percent, s.charging, s.wifi_rssi_dbm
                ),
                Err(e) => println!("  读取设备状态失败：{e}"),
            }
            // 记住地址：之后 watch/run/push 不带 --target 也能用。
            if store.target.as_deref() != Some(d.summary.address.as_str()) {
                store.target = Some(d.summary.address.clone());
                save_store(&store)?;
                println!("  已保存设备地址：{}", d.summary.address);
            }
            target = store.target.clone();
            dev = Some(d);
        }
        Err(e) => {
            // device::open 用 anyhow 包装，多设备要回原始错误类型才能列出候选。
            if let Some(zectrix_sdk::Error::MultipleDevices(list)) =
                e.downcast_ref::<zectrix_sdk::Error>()
            {
                println!("  发现多台设备，请用 --target 指定其一后重跑：");
                for d in list {
                    println!("    {:<16} {:<14} {}", d.address, d.id, d.name);
                }
            } else {
                println!("  连接失败：{e}");
                println!("  逐项检查：① 设备与电脑同一局域网 ② 地址正确");
                println!("            ③ 设备「设置 → 网络同步 → 待机保持 Wi-Fi」已开");
                println!("            ④ 没有别的程序占用（旧守护先停，强杀后等 15 秒）");
            }
        }
    }

    // 3. 预览：先让用户看到要推到设备上的到底是什么。
    println!("\n[2/3] 生成预览");
    let mut watcher = Watcher::new(workbuddy_root());
    scan_into(&mut store.model, &mut watcher);
    let scene = layout::draw(&store.model, now(), 0);
    let png = raster::to_png(&scene, &Fonts::load()?)?;
    let path = out_dir().join("pet-init.png");
    write_png(&path, &png)?;
    print!("{}", describe(&store.model));
    println!(
        "  预览图：{}（400×300，{} 字节）",
        path.display(),
        png.len()
    );

    if let Some(d) = dev {
        if confirm("  先打开上面的预览确认版式，然后把它推到设备？") {
            let fmt = device::format(args.get("format").unwrap_or(&store.format))?;
            match d.show_with_format(&png, fmt).await {
                Ok(()) => println!("  设备已完成显示（{}）", device::format_name(fmt)),
                Err(zectrix_sdk::Error::ResultUnknown) => println!(
                    "  设备未确认结果（ResultUnknown）：按 SDK 约定不重复推送，请在设备上目检"
                ),
                Err(e) => println!("  推送失败：{e}"),
            }
        } else {
            println!("  已跳过推送");
        }
        let _ = d.close().await;
        println!("  已断开连接（不占用设备）");
    }

    // 4. 自启
    println!("\n[3/3] 开机自启");
    if confirm("  登录 Windows 时自动在后台运行？") {
        write_autostart(target.as_deref())?;
    } else {
        println!("  已跳过；之后可运行 `ai-desktop-pet autostart on --target <IP>`");
    }

    println!(
        "\n初始化结束。日常使用：`ai-desktop-pet watch{}`",
        target.map(|t| format!(" --target {t}")).unwrap_or_default()
    );
    Ok(())
}

async fn cmd_push(args: &Args) -> Result<()> {
    let mut store = load_store();
    let model = with_model(args, &mut store);
    let fmt = device::format(args.get("format").unwrap_or(&store.format))?;
    let png = render(&model, 0)?;
    let target = args
        .get("target")
        .map(str::to_string)
        .or(store.target.clone());
    print!("{}", describe(&model));

    let dev = device::open(target.as_deref()).await?;
    println!(
        "已连接: id={} model={} addr={}",
        dev.summary.id, dev.summary.name, dev.summary.address
    );
    let result = dev.show_with_format(&png, fmt).await;
    let closed = dev.close().await;
    match result {
        Ok(()) => println!(
            "设备已完成显示（{}，{} 字节 PNG）",
            device::format_name(fmt),
            png.len()
        ),
        Err(zectrix_sdk::Error::ResultUnknown) => {
            println!("设备未确认本次显示结果（ResultUnknown）：按 SDK 约定不重试、不重复刷图，请在设备上目检。");
        }
        Err(e) => return Err(anyhow::anyhow!("推送失败: {e}")),
    }
    closed?;
    Ok(())
}

/// 本次连接建立的时刻。刚连上时音频通路可能还没就绪，立刻播放会「咔」一声
/// （实测重连后紧跟着的第一声尤其明显），先让链路安静几秒再响。
static CONNECTED_AT: AtomicI64 = AtomicI64::new(0);

async fn chime(dev: &zectrix_sdk::Device, status: Status, volume: u8) -> bool {
    let since = CONNECTED_AT.load(Ordering::Relaxed);
    if since > 0 {
        let wait = SOUND_SETTLE - (now() - since);
        if wait > 0 {
            tokio::time::sleep(Duration::from_secs(wait as u64)).await;
        }
    }
    let audio = device::clip(&sound::pcm(status));
    match dev.play(&audio, volume).await {
        Ok(_) => {
            println!("提示音：已播放（{}）", status.label());
            true
        }
        // 播放失败不重试，切回前台也不补响。
        Err(e) => {
            eprintln!("提示音播放失败（不重试）: {e}");
            false
        }
    }
}

/// 为某个任务提醒一次，并把指纹记到磁盘。
/// 指纹相同就跳过：等待页每 2 秒被重复上报时不会反复响，设备超时重连后
/// 也不会把同一条等待再响一遍；换一张确认卡、换一个提问则指纹不同，会再响。
async fn announce(dev: &Device, model: &Model, store: &mut Store, task: &Task) {
    if !model.settings.sound_enabled {
        return;
    }
    if let Some(sig) = sound::notice_sig(task) {
        if !store.announced.iter().any(|s| s == &sig) && chime(dev, task.status(), model.settings.volume).await {
            store.announced.push(sig);
            let len = store.announced.len();
            if len > ANNOUNCED_KEEP {
                store.announced.drain(..len - ANNOUNCED_KEEP);
            }
            store.announced_at = now();
            if let Err(e) = save_store(store) {
                eprintln!("配置保存失败: {e}");
            }
        }
    }
}

async fn cmd_run(args: &Args) -> Result<()> {
    spawn_web(args);
    let mut store = load_store();
    if let Some(v) = args.get("volume").and_then(|v| v.parse::<u8>().ok()) {
        store.model.settings.volume = v.min(100);
    }
    if args.has("no-sound") {
        store.model.settings.sound_enabled = false;
    }
    if args.has("no-animation") {
        store.model.settings.animation = false;
    }
    let fmt = device::format(args.get("format").unwrap_or(&store.format))?;
    // 显式地址优先并记住，避免每次都得带 --target。
    if let Some(t) = args.get("target").map(str::to_string) {
        if store.target.as_deref() != Some(t.as_str()) {
            store.target = Some(t);
            save_store(&store)?;
        }
    }
    let target = args
        .get("target")
        .map(str::to_string)
        .or(store.target.clone());
    let mut model = store.model.clone();
    // run 的 --skin 只作用于本次会话（守护传下来的参数也算），不落盘。
    if let Some(v) = args.get("skin") {
        if let Some(s) = Skin::parse(v) {
            model.settings.pet_skin = s.id().into();
        }
    }
    let mut watcher = Watcher::new(workbuddy_root());
    let fonts = Fonts::load()?;

    let dev = device::open(target.as_deref()).await?;
    println!(
        "已连接: id={} model={} addr={}｜灰阶 {}｜Ctrl+C 退出",
        dev.summary.id,
        dev.summary.name,
        dev.summary.address,
        device::format_name(fmt)
    );
    if let Ok(s) = dev.status().await {
        println!(
            "电量 {:?}% | 充电 {:?} | RSSI {:?} dBm",
            s.battery_percent, s.charging, s.wifi_rssi_dbm
        );
        model.device_battery = s.battery_percent;
        model.device_charging = s.charging.unwrap_or(false);
    }
    CONNECTED_AT.store(now(), Ordering::Relaxed);

    let watch = args.has("exit-with-workbuddy");
    // 待命模式（守护用）：任务结束就交还设备。手动 `run` 默认一直占着，便于调试。
    let standby = args.has("standby");
    let grace = args
        .get("idle-grace")
        .and_then(|v| v.parse::<u32>().ok())
        .map(|v| v as i64)
        .unwrap_or_else(|| store.idle_grace());
    let mut frame = 0usize;
    let mut last_sig: Option<String> = None;
    let mut last_push_at: Option<i64> = None;
    // 电量上次查询时刻：固件给的是最近一次 ADC 采样缓存，SDK 建议 ≥30 秒查一次；
    // 60 秒足够，且值变了才重推，避免为电量频繁刷屏。
    let mut last_battery_at: i64 = now();
    // 语音投递：录音只能由设备发起、且必须持有连接，所以它天然只在「设备已被
    // 占用」时可用——不常驻设备、不额外抢连接，任务结束就随连接一起消失。
    // 转写进程本身在第一次推送成功后预热（见 warm_asr），把 7 秒的模型加载
    // 藏进用户「松开按键之前」的那段时间里。
    let asr_slot: AsrSlot = Arc::new((Mutex::new(None), AtomicBool::new(false)));
    let mut draft: Option<voice::Draft> = None;
    // 设备正在录音时固件占着采集，推送和响铃都会拿到 Busy——这一拍直接跳过，
    // 等 RecordingFinished 再恢复，别让日志里刷一串「推送失败」。
    let mut recording = false;
    // 豆包前台跟随的「上次记录」，`(会话名, 时间)`，用于 60 秒限流。
    let mut doubao_track: Option<DoubaoTrack> = None;
    let mut opencode_track: Option<OpencodeTrack> = None;
    let mut dsh_track: Option<DshTrack> = None;
    let mut scan_tick = tokio::time::interval(Duration::from_secs(2));
    scan_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    // 先扫一次再推：否则会把「还没读到会话」的空画面先刷上屏。
    scan_and_report(&mut model, &mut watcher, &mut store, &dev, false).await;
    if push_if_changed(&dev, &mut model, &mut store, &fonts, fmt, frame, &mut last_sig, &mut last_push_at).await {
        frame = (frame + 1) % 6;
        // 设备刚亮起来，用户很可能接着长按说话：这时候把转写进程拉起来预热，
        // 模型加载的 7 秒就用他自己的操作时间付掉了。
        warm_asr(&asr_slot);
    }
    // 首扫静默是为了不把历史回放当成新提醒，但如果此刻屏幕上正停在「等你处理」，
    // 那是一次真正的漏报——设备超时重连、守护重启都会走到这里，等待页会无声出现。
    // 这里补一次提醒；同一提示只响一次（指纹落盘），所以反复重连不会反复响。
    // 完成态只在刚发生（1 分钟内）时补，避免重启后把几小时前的结果当新闻播一遍。
    if let Some(task) = model.current(now()) {
        let status = task.status();
        let fresh = now().saturating_sub(task.updated_at) <= 60;
        if status == Status::Waiting || (status == Status::Done && fresh) {
            announce(&dev, &model, &mut store, &task).await;
        }
    }

    let outcome = loop {
        tokio::select! {
            _ = scan_tick.tick() => {
                // 定时图片卡片：到点从数据源拉 JSON、本地生成 400×300 PNG，推到设备。
                tick_card_source(&mut store);
                if watch && !workbuddy_running() && !doubao_running() && !opencode_running() && !dsh_running() {
                    println!("WorkBuddy 与豆包工作都已退出：正常断开设备，回到待命。");
                    break Ok(());
                }
                // 录音期间设备在采集，任何推送都会 Busy：这一拍什么都不做。
                if recording {
                    continue;
                }
                // 电量：每 60 秒问一次设备（固件缓存值，查询不触发采样）。
                // 变了才落盘并清签名，让下一拍把新电量推上屏；查不到就沿用旧值。
                if now() - last_battery_at >= 60 {
                    last_battery_at = now();
                    if let Ok(s) = dev.status().await {
                        let charging = s.charging.unwrap_or(false);
                        if model.device_battery != s.battery_percent
                            || model.device_charging != charging
                        {
                            model.device_battery = s.battery_percent;
                            model.device_charging = charging;
                            store.model = model.clone();
                            let _ = save_store(&store);
                            last_sig = None;
                        }
                    }
                }
                // 语音草稿到点就丢：设备不在手边时不能一直占着屏幕，
                // 也不该让它把设备一直锁在这里。
                if draft.as_ref().is_some_and(|d| now() >= d.expires_at) {
                    println!("[语音] {} 秒内没确认，丢弃这段识别结果", voice::PREVIEW_SECS);
                    draft = None;
                    // 清掉签名，下面这一拍就会把主界面重新推回去。
                    last_sig = None;
                }
                // 交还设备的判定放在扫描之前：判定用上一拍的状态，
                // grace 以秒计，差一拍不影响，却让「跟随已关闭」时也能正常释放。
                // 草稿还在等确认时先别撒手：一释放，用户就按不出「确认」了。
                if standby
                    && draft.is_none()
                    && may_release(&model, now(), grace)
                    && !session_writing(&model)
                {
                    println!("任务已结束（{grace} 秒内没有活跃任务）：释放设备，回到待命。");
                    // 记下交还时刻：外层重新待命后，冷却期内不再立刻抢回来。
                    store.released_at = Some(now());
                    // 设备交还后就不再知道电量，别把上一次的读数挂在页面上。
                    model.device_battery = None;
                    model.device_charging = false;
                    store.model = model.clone();
                    let _ = save_store(&store);
                    break Ok(());
                }
                if !model.settings.follow_enabled {
                    continue;
                }
                let scanned = scan_and_report(&mut model, &mut watcher, &mut store, &dev, true).await;
                let doubao = track_doubao(&mut model, &mut store, &mut doubao_track);
                let opencode = track_opencode(&mut model, &mut store, &mut opencode_track);
                let dsh = track_dsh(&mut model, &mut store, &mut dsh_track);
                let _changed = scanned || doubao.changed || opencode.changed || dsh.changed;
                // 需要用户知道的事（等你确认 / 刚跑完）也响一声：四只 Agent 走同一个
                // announce，音量、开关、指纹去重全一致。
                for task in doubao.notify.into_iter().chain(opencode.notify).chain(dsh.notify) {
                    auto_cloud_push(&mut store, &task);
                    announce(&dev, &model, &mut store, &task).await;
                }
                // 总结页只在「仍是完成态、文本还在」时成立。任务被新轮次顶掉、
                // 或用户在侧边栏删了会话，就退回主界面——否则上下键会停在一个
                // 画面上根本不存在的视图里，按下去看起来像失灵。
                let stale_summary =
                    model.summary_page.is_some() && !summary_visible(&model, now());
                if stale_summary {
                    model.summary_page = None;
                }
                // 每拍都调 push_if_changed：它内部有签名检查（内容没变不会推），
                // 但动画强推的判定也在里面——只在 changed 时调的话，内容没变时
                // 动画永远不会被推上屏，宠物就钉着不动了。
                if draft.is_none()
                    && push_if_changed(&dev, &mut model, &mut store, &fonts, fmt, frame, &mut last_sig, &mut last_push_at)
                        .await
                {
                    frame = (frame + 1) % 6;
                }
            }
            event = dev.next_event() => {
                match event {
                    Ok(Some(zectrix_sdk::Event::Key { key, action })) => {
                        println!("[按键] {key:?} {action:?}");
                        // 语音草稿优先吃三个短按：这时上下键是「投给谁」，
                        // 确认键是「粘贴」，都不能再执行主页面的含义。
                        if let Some(mut d) = draft.take() {
                            let taken = matches!(
                                (key, action),
                                (zectrix_sdk::Key::Up, zectrix_sdk::KeyAction::Short)
                                    | (zectrix_sdk::Key::Down, zectrix_sdk::KeyAction::Short)
                                    | (zectrix_sdk::Key::Confirm, zectrix_sdk::KeyAction::Short)
                            );
                            if taken {
                                match (key, action) {
                                    (zectrix_sdk::Key::Up, _) => {
                                        d.cycle(-1);
                                        if d.pasted {
                                            // 已粘贴后换会话没有意义（文字就在原处），
                                            // 但完全没反应会让人以为按键坏了，给一句话说明。
                                            d.hint = Some("已粘贴，按确认键发送".into());
                                        }
                                        draft = Some(d);
                                    }
                                    (zectrix_sdk::Key::Down, _) => {
                                        d.cycle(1);
                                        if d.pasted {
                                            d.hint = Some("已粘贴，按确认键发送".into());
                                        }
                                        draft = Some(d);
                                    }
                                    _ => {
                                        if d.text.trim().is_empty() {
                                            println!("[语音] 没有可用文字，丢弃");
                                            last_sig = None;
                                        } else if d.pasted {
                                            // 第二次确认 = 发送。这一次不重贴，
                                            // 让用户在两段之间改过的字留在原地。
                                            match send_voice(d.target().cloned(), d.text.clone()).await {
                                                Ok(()) => {
                                                    println!("[语音] 已发送");
                                                    last_sig = None;
                                                }
                                                Err(e) => {
                                                    // 发送失败不丢草稿：多半是焦点被别人抢了，
                                                    // 点一下 WorkBuddy 再按一次即可。
                                                    eprintln!("[语音] 发送失败: {e}");
                                                    d.hint = Some(format!("发送失败：{e}"));
                                                    d.expires_at = now() + voice::SEND_SECS;
                                                    draft = Some(d);
                                                }
                                            }
                                        } else {
                                            match deliver_voice(d.clone()).await {
                                                Ok(what) => {
                                                    // 粘好先停在这一页，等第二次确认。opencode 的
                                                    // 窗口只有 15 秒（用户要的短窗口），WorkBuddy
                                                    // 仍用 45 秒——文字留在框里，过后可手动发。
                                                    let via_cli = d
                                                        .target()
                                                        .is_some_and(|t| t.source == "opencode");
                                                    let secs = if via_cli {
                                                        voice::OPENCE_SEND_SECS
                                                    } else {
                                                        voice::SEND_SECS
                                                    };
                                                    println!("[语音] {what}；再按确认键发送（{secs}s）");
                                                    d.pasted = true;
                                                    d.hint = None;
                                                    d.expires_at = now() + secs;
                                                    draft = Some(d);
                                                }
                                                Err(e) => {
                                                    // 失败不丢文本：多半是窗口没在前台、
                                                    // 剪贴板被占这类一次性问题，再按一次就行。
                                                    eprintln!("[语音] 投递失败: {e}");
                                                    d.hint = Some(format!("投递失败：{e}"));
                                                    d.expires_at = now() + voice::PREVIEW_SECS;
                                                    draft = Some(d);
                                                }
                                            }
                                        }
                                    }
                                }
                                if let Some(d) = draft.as_ref() {
                                    let scene = layout::voice(d, now(), model.battery_state());
                                    push_scene(&dev, scene, &fonts, fmt, &mut last_sig).await;
                                } else if draft.is_none() {
                                    // 投递成功或丢弃：立刻把主界面推回去，不等下一次扫描。
                                    if push_if_changed(
                                        &dev,
                                        &mut model,
                                        &mut store,
                                        &fonts,
                                        fmt,
                                        frame,
                                        &mut last_sig,
                                        &mut last_push_at,
                                    )
                                    .await
                                    {
                                        frame = (frame + 1) % 6;
                                    }
                                }
                                continue;
                            }
                            // 长按换造型之类的其它手势：收起草稿，按键照常处理。
                            println!("[语音] 收起草稿，按键交给常规操作");
                            last_sig = None;
                        }
                        // 总结浏览：完成态按「下」进入，上下翻页，确认退出。
                        // 只在明确进入后占用上下键，主页面的「翻任务」不受影响。
                        if draft.is_none() {
                            if let Some(page) = model.summary_page {
                                // 页数以当前文本为准重算：任务被新轮次顶掉时不会越界。
                                let total = model
                                    .current(now())
                                    .map(|t| layout::summary_pages(&t.event.summary).len())
                                    .unwrap_or(1)
                                    .max(1);
                                let next = match (key, action) {
                                    (zectrix_sdk::Key::Up, zectrix_sdk::KeyAction::Short) => {
                                        if page == 0 {
                                            None
                                        } else {
                                            Some(page - 1)
                                        }
                                    }
                                    (zectrix_sdk::Key::Down, zectrix_sdk::KeyAction::Short) => {
                                        // 末页再按一次即退出，形成闭环。
                                        if page + 1 >= total {
                                            None
                                        } else {
                                            Some(page + 1)
                                        }
                                    }
                                    (zectrix_sdk::Key::Confirm, zectrix_sdk::KeyAction::Short) => None,
                                    _ => Some(page),
                                };
                                if matches!(action, zectrix_sdk::KeyAction::Short) {
                                    model.summary_page = next;
                                    if push_if_changed(
                                        &dev,
                                        &mut model,
                                        &mut store,
                                        &fonts,
                                        fmt,
                                        frame,
                                        &mut last_sig,
                                        &mut last_push_at,
                                    )
                                    .await
                                    {
                                        frame = (frame + 1) % 6;
                                    }
                                    continue;
                                }
                                // 长按换造型也要看得见结果：先退出总结页再交给常规分支。
                                model.summary_page = None;
                            } else if matches!(
                                (key, action),
                                (zectrix_sdk::Key::Down, zectrix_sdk::KeyAction::Short)
                            ) {
                                let can_summary = model.current(now()).is_some_and(|t| {
                                    model.settings.summary_enabled
                                        && t.status() == Status::Done
                                        && !t.event.summary.is_empty()
                                });
                                if can_summary {
                                    model.summary_page = Some(0);
                                    println!("[总结] 进入总结页（上下翻页，确认退出）");
                                    if push_if_changed(
                                        &dev,
                                        &mut model,
                                        &mut store,
                                        &fonts,
                                        fmt,
                                        frame,
                                        &mut last_sig,
                                        &mut last_push_at,
                                    )
                                    .await
                                    {
                                        frame = (frame + 1) % 6;
                                    }
                                    continue;
                                }
                            }
                        }
                        // 短按翻任务、长按换造型：两个手势各占一个，互不抢。
                        // 设备只上报「上下短按」「上下长按」「确认短按」三种
                        // （确认长按被固件的录音流程消费），所以能用的组合正好够。
                        let handled = match (key, action) {
                            // 上下键只在任务之间翻页/选择；选项交互已取消
                            //（设备无法替你点电脑上的选项，等待时只提示回电脑）。
                            (zectrix_sdk::Key::Up, zectrix_sdk::KeyAction::Short) => {
                                model.cycle(-1, now());
                                true
                            }
                            (zectrix_sdk::Key::Down, zectrix_sdk::KeyAction::Short) => {
                                model.cycle(1, now());
                                true
                            }
                            // 确认 = 回到首页并恢复自动跟随；不批准任何操作。
                            (zectrix_sdk::Key::Confirm, zectrix_sdk::KeyAction::Short) => {
                                model.selected = None;
                                true
                            }
                            // 长按：照着 Buddy 图鉴挨个换，换完立刻上屏。
                            (zectrix_sdk::Key::Up, zectrix_sdk::KeyAction::Long) => {
                                let s = cycle_skin(&mut model, &mut store, -1);
                                println!("[造型] 长按上键 → {}（{}）", s.name(), s.id());
                                true
                            }
                            (zectrix_sdk::Key::Down, zectrix_sdk::KeyAction::Long) => {
                                let s = cycle_skin(&mut model, &mut store, 1);
                                println!("[造型] 长按下键 → {}（{}）", s.name(), s.id());
                                true
                            }
                            _ => false,
                        };
                        if handled
                            && push_if_changed(
                                &dev,
                                &mut model,
                                &mut store,
                                &fonts,
                                fmt,
                                frame,
                                &mut last_sig,
                                &mut last_push_at,
                            )
                            .await
                        {
                            frame = (frame + 1) % 6;
                        }
                    }
                    Ok(Some(zectrix_sdk::Event::RecordingStarted)) => {
                        // 长按确认键：固件进入录音，设备自己显示「正在聆听」。
                        // 主机侧什么都不用推，只需要知道「现在别碰设备」。
                        recording = true;
                        // 录音是新动作：退出总结浏览，免得录完回来还停在第 3 页。
                        model.summary_page = None;
                        println!("[语音] 开始录音（松开确认键结束）");
                    }
                    Ok(Some(zectrix_sdk::Event::RecordingFinished { audio, reason })) => {
                        recording = false;
                        // 松手即到：设备侧的录音条已经收起，屏幕现在是空的。
                        // 这里必须一路走完「落盘 → 转写 → 给用户看」，中间不能
                        // 把设备晾在那儿——用户刚说完话，正等着看它听成了什么。
                        let pcm = audio.map(|a| a.samples).unwrap_or_default();
                        let seconds = pcm.len() as f32 / 16_000.0;
                        if seconds < 0.4 {
                            // 误触确认键：固件也会给一个空/极短的录音，别当命令处理。
                            println!("[语音] 录音 {seconds:.1} 秒（{reason:?}），太短，忽略");
                            continue;
                        }
                        let clip = match voice::save_wav(&out_dir().join("recordings"), &pcm) {
                            Ok(c) => c,
                            Err(e) => {
                                eprintln!("录音保存失败: {e}");
                                continue;
                            }
                        };
                        println!(
                            "[语音] 录音 {:.1} 秒 → {}（{reason:?}）",
                            clip.seconds,
                            clip.path.display()
                        );
                        let scene = layout::voice_note(
                            "正在识别…",
                            "松手后在本机转写，音频不上传云端",
                            2,
                            model.battery_state(),
                        );
                        push_scene(&dev, scene, &fonts, fmt, &mut last_sig).await;
                        // 首次要载模型（几秒），之后每段只剩推理时间。
                        match transcribe_voice(&asr_slot, &clip.path).await {
                            Ok(text) if text.trim().is_empty() => {
                                println!("[语音] 识别结果为空");
                                let scene = layout::voice_note(
                                    "没听清",
                                    "靠近设备再说一次，或直接打字",
                                    0,
                                    model.battery_state(),
                                );
                                push_scene(&dev, scene, &fonts, fmt, &mut last_sig).await;
                            }
                            Ok(text) => {
                                let targets = voice_targets(&model, now());
                                let mut d = voice::Draft::new(
                                    text,
                                    clip.seconds,
                                    targets,
                                    now(),
                                );
                                // 默认选中屏幕上正在显示的那个会话：多数时候
                                // 用户就是对着当前这轮在说话。id 必须用
                                // thread_id（基础 UUID）——它才是深链认的 id。
                                if let Some(cur) = model.current(now()) {
                                    let cur_id = cur
                                        .event
                                        .thread_id
                                        .clone()
                                        .unwrap_or_else(|| cur.event.task_id.clone());
                                    d.current = Some(cur_id.clone());
                                    if let Some(i) =
                                        d.targets.iter().position(|t| t.session == cur_id)
                                    {
                                        d.index = i;
                                    }
                                }
                                println!(
                                    "[语音] 识别完成（{} 字，{} 个会话可选）：{}",
                                    d.text.chars().count(),
                                    d.targets.len(),
                                    d.text
                                );
                                let scene =
                                    layout::voice(&d, now(), model.battery_state());
                                push_scene(&dev, scene, &fonts, fmt, &mut last_sig).await;
                                draft = Some(d);
                            }
                            Err(e) => {
                                eprintln!("[语音] 转写失败: {e}");
                                let scene = layout::voice_note(
                                    "转写失败",
                                    &format!("{e}（先说一次短句试试）"),
                                    0,
                                    model.battery_state(),
                                );
                                push_scene(&dev, scene, &fonts, fmt, &mut last_sig).await;
                            }
                        }
                    }
                    Ok(Some(zectrix_sdk::Event::Disconnected { reason })) => {
                        break Err(anyhow::anyhow!("设备连接已结束（{reason:?}），按约定不自动重连"));
                    }
                    Ok(None) => break Err(anyhow::anyhow!("连接已终止，按约定不自动重连")),
                    Err(e) => break Err(anyhow::anyhow!("事件通道结束: {e}")),
                }
            }
            _ = tokio::signal::ctrl_c() => break Ok(()),
        }
    };

    let closed = dev.close().await;
    // 断开后不再知道设备电量，清掉旧读数，免得页面挂着一个过期的数字。
    model.device_battery = None;
    model.device_charging = false;
    store.model = model;
    let _ = save_store(&store);
    println!("已断开并保存状态。");
    closed?;
    outcome
}

/// 定时图片卡片：遍历每张卡片各自的配置，到点拉取 → 本地渲染 → 推送。
/// 各卡片互不干扰（API Key、样式、周期、频率、目标页都独立）。
/// 推送走云端 API，所以在「占用设备」「等待任务」「完全待命」三个循环里都会调用；
/// `last_run` 保证一个周期只推一次，不会重复刷设备。
fn tick_card_source(store: &mut Store) {
    let settings = store.cards.clone();
    if settings.cards.is_empty() {
        return;
    }
    let now_s = now();
    for (id, cfg) in &settings.cards {
        if !cfg.enabled || cfg.every_minutes == 0 {
            continue;
        }
        if cfg.last_run > 0 && now_s.saturating_sub(cfg.last_run) < cfg.every_minutes as i64 * 60 {
            continue;
        }
        // 先记时间，失败也按周期重试。
        if let Some(c) = store.cards.cards.get_mut(id) {
            c.last_run = now_s;
        }
        let _ = save_store(store);

        // 旧 state.json 没有 kind 字段，用卡片 ID 兜底。
        let is_clock = cfg.kind == "clock" || id == "clock";
        let is_bili = cfg.kind == "bili" || id == "bili";
        let label = if is_clock {
            "时钟与待办".to_string()
        } else if is_bili {
            "B 站数据".to_string()
        } else {
            cfg.source.clone()
        };
        // 记到 meta 里：后台预览读的就是这张图，保证和设备看到的一致。
        let mut card_demo = false;
        let scene = if is_bili {
            // 没配 SESSDATA 就给示例数据，别推一张空白卡上去。
            let mut data = if cfg.sessdata.trim().is_empty() {
                (ai_desktop_pet::cards::demo_bili(), true)
            } else {
                match ai_desktop_pet::cards::fetch_bili(&cfg.sessdata) {
                    Ok(d) => (d, false),
                    Err(e) => {
                        eprintln!("[卡片/{id}] 拉取 B 站数据失败：{e}");
                        continue;
                    }
                }
            };
            card_demo = data.1;
            if !data.1 {
                if let Some(snapshot) = store.cards.cards.get_mut(id) {
                    let (delta, title) = ai_desktop_pet::cards::bili_snapshot_update(
                        snapshot, &data.0, now_s,
                    );
                    data.0.delta = delta;
                    data.0.delta_title = title;
                }
            }
            ai_desktop_pet::cards::bili_scene(&data.0, data.1)
        } else if is_clock {
            use chrono::Local;
            let now = Local::now();
            let data = serde_json::json!({
                "time": now.format("%H:%M").to_string(),
                "date": now.format("%m-%d %a").to_string(),
            });
            ai_desktop_pet::cards::clock_scene(&data, false)
        } else {
            let mode = if cfg.mode.is_empty() { "weekly" } else { &cfg.mode };
            let style = if cfg.style.is_empty() { "week" } else { &cfg.style };
            let (reading, is_demo) = match ai_desktop_pet::cards::fetch_reading(cfg, mode, style) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("[卡片/{id}] 拉取/解析失败：{e}");
                    continue;
                }
            };
            card_demo = is_demo;
            ai_desktop_pet::cards::reading_scene_at(&reading, style, is_demo, now_s)
        };
        let fonts = match ai_desktop_pet::raster::Fonts::load() {
            Ok(f) => f,
            Err(e) => {
                eprintln!("[卡片/{id}] 加载字体失败：{e}");
                continue;
            }
        };
        let png = match ai_desktop_pet::raster::to_png(&scene, &fonts) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[卡片/{id}] 渲染失败：{e}");
                continue;
            }
        };
        let path = data_dir().join("out").join(format!("card-{id}.png"));
        if let Err(e) = std::fs::write(&path, png) {
            eprintln!("[卡片/{id}] 写图片失败：{e}");
            continue;
        }
        // 预览缓存的 meta 跟着一起更新，时间就是这次拉取的时刻。
        let meta = serde_json::json!({"fetched_at": now_s, "demo": card_demo});
        if let Err(e) = std::fs::write(
            data_dir().join("out").join(format!("card-{id}.meta.json")),
            meta.to_string(),
        ) {
            eprintln!("[卡片/{id}] 写预览缓存标记失败：{e}");
        }
        if store.cloud.configured() {
            let page = if cfg.page_id.is_empty() { None } else { Some(cfg.page_id.as_str()) };
            match ai_desktop_pet::cloud::push_image(&store.cloud, &path, page) {
                Ok((total, pushed)) => println!("[卡片/{id}] 已推送 {pushed}/{total} 页：{label}"),
                Err(e) => eprintln!("[卡片/{id}] 推送失败：{e}"),
            }
        } else {
            println!("[卡片/{id}] 已生成 {}（配置云端 API 后自动推送）", path.display());
        }
    }
}

/// 本地累积到「值得提醒」的状态后，按配置把摘要推到云端。
/// 指纹进 `announced`（加 `cloud:` 前缀），同一状态只推一次。
fn auto_cloud_push(store: &mut Store, task: &Task) {
    let cfg = store.cloud.clone();
    if !cfg.configured() {
        return;
    }
    let want = match task.status() {
        Status::Done => cfg.auto_push_done,
        Status::Waiting => cfg.auto_push_waiting,
        _ => false,
    };
    if !want {
        return;
    }
    let fp = format!("cloud:{}|{}", task.event.task_id, task.event.status.key());
    if store.announced.contains(&fp) {
        return;
    }
    let title = format!("{} · {}", task.event.agent, task.label());
    let mut body = format!("{}\n", task.event.title);
    if !task.event.detail.is_empty() {
        body.push_str(&task.event.detail);
        body.push('\n');
    }
    if !task.event.summary.is_empty() {
        body.push_str(task.event.summary.lines().next().unwrap_or(""));
    }
    // 自动摘要用临时页：固定页留给推送中心里单独配置了页号的卡片，
    // 「默认页」设置已删除，不再有全局页号。
    match ai_desktop_pet::cloud::push_structured(&cfg, &title, &body, None) {
        Ok((total, pushed)) => println!("[云端] 自动推送 {pushed}/{total} 页：{title}"),
        Err(e) => eprintln!("[云端] 自动推送失败：{e}"),
    }
    store.announced.push(fp);
    store.announced_at = now();
    let _ = save_store(store);
}

/// 待命：只读会话文件，不连设备，等到出现活跃任务（正在工作/等你处理）为止。
/// 返回 `true` = 该去占用设备了；`false` = WorkBuddy 已退出，回外层重新等。
/// 这里刻意不响铃、不推屏：设备还没连上，也还不该被占用。
///
/// 注意豆包也要在这里跟：豆包的任务不是从会话库来的，只跟 WorkBuddy 会话的话，
/// 设备交还之后从豆包起任务永远等不到「该占用」的信号，屏幕就一直停在待命。
async fn wait_for_task(
    store: &mut Store,
    watcher: &mut Watcher,
    doubao_track: &mut Option<DoubaoTrack>,
    opencode_track: &mut Option<OpencodeTrack>,
    dsh_track: &mut Option<DshTrack>,
) -> Result<bool> {
    // 刚交还设备时，豆包那一段的「正在生成」已经收尾，重新从干净状态起步。
    // 留着旧 generating 会让待命第一拍补出一条「生成结束」，凭空多一条记录，
    // 接着就被 fresh 判定抢回设备——屏幕上「释放不到一分钟又亮」就是这么来的。
    // opencode 读的是库，没有这种陷阱，keys 保留即可，重连时不必重推一遍。
    *doubao_track = None;
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        // 卡片推送走云端 API，和设备在不在手里无关：待命期间也要照常到点拉取、
        // 生成、推送，别因为设备被交还就让「每小时更新」停摆。
        tick_card_source(store);
        if !workbuddy_running() && !doubao_running() && !opencode_running() && !dsh_running() {
            println!("WorkBuddy 已退出：结束待命。");
            return Ok(false);
        }
        if !store.model.settings.follow_enabled {
            continue;
        }
        // 借用规则：先克隆出来扫，扫完（含豆包、opencode）再写回 store。
        let mut model = store.model.clone();
        let (events, changed) = scan_into(&mut model, watcher);
        // 豆包与 opencode：设备没连也要跟，否则永远等不到它们的活跃信号。
        // 待命期间没有设备可响铃，完成事件只用于判定要不要占用设备。
        let doubao = track_doubao(&mut model, store, doubao_track);
        let opencode = track_opencode(&mut model, store, opencode_track);
        let dsh = track_dsh(&mut model, store, dsh_track);
        let doubao_changed = doubao.changed || !doubao.notify.is_empty();
        let opencode_changed = opencode.changed || !opencode.notify.is_empty();
        let dsh_changed = dsh.changed || !dsh.notify.is_empty();
        // 待命时设备没连、响不了铃，但云端照样能推，不漏掉「需要你出手」。
        for task in doubao.notify.into_iter().chain(opencode.notify).chain(dsh.notify) {
            auto_cloud_push(store, &task);
        }
        store.model = model;
        if changed || doubao_changed || opencode_changed || dsh_changed {
            if let Err(e) = save_store(store) {
                eprintln!("配置保存失败: {e}");
            }
        }
        for ev in events {
            println!(
                "[状态] {} · {} → {}",
                ev.title,
                ev.task_id,
                ev.status.label()
            );
        }
        // 与释放判定同源：任务在跑、或上一轮刚结束还在宽限期内才占用设备。
        // 只看 running 会把「等你处理」也算进来，释放后立刻又被重占，
        // 变成「连上→等 5 分钟→释放→再连上」的循环。
        if should_hold(&store.model, now(), store.idle_grace()) {
            // 刚交还过设备：只有「确实又有新记录」才重新占用。上一轮的宽限期
            // 可能还剩着，光看 should_hold 会在冷却一过就再连一次、再放一次。
            // 另外设备释放租约要 8 秒左右，抢太早只会拿到「设备忙碌」。
            let ready = store
                .released_at
                .is_none_or(|r| now().saturating_sub(r) >= RELEASE_LEASE);
            // 只有「活跃任务」才值得把设备抢回来。完成/停止这类记录不该再点亮屏幕——
            // 否则交还后每补一条完成就又占用一次（待命第一拍最容易撞上这件事）。
            let fresh = store.released_at.is_none_or(|r| {
                store.model.tasks.iter().any(|t| {
                    t.updated_at > r && matches!(t.status(), Status::Working | Status::Waiting)
                })
            });
            let working = store
                .model
                .running(now())
                .iter()
                .any(|t| t.status() == Status::Working);
            // 弹确认卡时写的是 waiting，不是 working——这同样是在等人出手，
            // 待命期间出现就该把设备抢回来。WorkBuddy 的 waiting 仍只走 fresh，
            // 否则「释放→立刻又被等待记录抢回」那个循环会重演。
            let asking = store.model.tasks.iter().any(|t| {
                matches!(t.source.as_str(), "doubao" | "opencode" | "dsh")
                    && t.status() == Status::Waiting
                    && store.released_at.is_none_or(|r| t.updated_at >= r)
            });
            // 刚推过来时 updated_at 变化可能落在同一秒，光看 fresh 会漏；
            // 它确实在跑（working）就直接抢。
            if ready && (working || asking || fresh) {
                return Ok(true);
            }
        }
    }
}

/// 守护：WorkBuddy 一启动就进入待命（只读会话、不占设备），一有任务才开始占用
/// 设备推送；任务全部结束并静默 `idle_grace` 秒就交还设备，回到待命。
/// 设备休眠/空闲会主动断开（Timeout），这类断线按 15 秒步长退避重连，
/// 连续失败 5 次才停（避免反复抢占设备）。ResultUnknown 不重发、不抢连接——
/// 这条 SDK 约定只约束「同一次显示请求」，不影响断线后的重新建连。
/// 把 SDK 的短错误翻成「现在该做什么」。守护日志是排错第一现场，
/// 只写「没有发现可用设备」会让人以为是 IP 或网线的问题——实际最常见的是
/// 设备空闲后断网休眠（固件 3.7.5 起尤其明显），设备端不开「联网保持」就唤不醒。
/// 只对这两类给建议：别的错误（协议、驱动）另有原因，别误导。
fn device_hint(e: &anyhow::Error) -> Option<&'static str> {
    match e.downcast_ref::<zectrix_sdk::Error>() {
        Some(zectrix_sdk::Error::NoDevice) => Some(
            "设备不在线。IP 没变却连不上，通常是设备空闲后断网休眠：在设备「设置 → 网络同步」打开「联网保持」，或在设备上打开「连接管理端」。",
        ),
        Some(zectrix_sdk::Error::Busy) => {
            Some("设备正被占用（另一份程序或设备端正在操作），约 8 秒释放，稍后自动重试。")
        }
        _ => None,
    }
}

/// 最近 `WRITING_WINDOW` 秒内还有**正在跟随的**会话文件在增长：说明那边的活没停。
/// 屏幕上的状态可能没变（同一轮里持续在跑），但这时候把设备交还，下一次扫描
/// 又会把它抢回来——先等它停笔。只认模型里跟踪的会话，定时任务等不上屏的
/// 文件不能拿来续命，否则设备会被它们永久占住。
fn session_writing(model: &Model) -> bool {
    let tracked: std::collections::HashSet<&str> = model
        .tasks
        .iter()
        .filter(|t| t.source == "workbuddy")
        .filter_map(|t| t.event.thread_id.as_deref())
        .collect();
    if tracked.is_empty() {
        return false;
    }
    let Ok(projects) = std::fs::read_dir(workbuddy_root()) else {
        return false;
    };
    let deadline = now() - WRITING_WINDOW;
    for project in projects.flatten() {
        let dir = project.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if !tracked.contains(stem) {
                continue;
            }
            let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
                continue;
            };
            let secs = modified
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if secs >= deadline {
                return true;
            }
        }
    }
    false
}

/// 在守护进程里启动 Web 管理后台。端口被占用时只警告、不影响跟随。
/// 用 `--web-port 0` 可关闭（0 表示不启动）。
fn spawn_web(args: &Args) {
    let port = match args.get("web-port") {
        Some(v) if v == "0" => return,
        Some(v) => match v.parse::<u16>() { Ok(p) => p, Err(_) => 18765 },
        None => ai_desktop_pet::web::DEFAULT_PORT,
    };
    let state = state_path();
    let dir = data_dir();
    tokio::spawn(async move {
        if let Err(e) = ai_desktop_pet::web::serve(port, state, dir).await {
            eprintln!("[web] 管理后台启动失败（不影响宠物跟随）: {e}");
        }
    });
}

async fn cmd_watch(args: &Args) -> Result<()> {
    // 单实例：watch.cmd 会在 exe 刚退出时立刻重启，若另一份守护已经在跑，
    // 这里退出——不打印会让「为什么没动静」无从查起，所以留一行带 PID 的痕迹。
    if !claim_instance() {
        println!(
            "[{}] 已有守护在跑，本进程（pid {}）退出",
            chrono::Local::now().format("%H:%M:%S"),
            std::process::id()
        );
        return Ok(());
    }
    println!(
        "[{}] 守护进程启动（pid {}）",
        chrono::Local::now().format("%H:%M:%S"),
        std::process::id()
    );
    // 先落一次心跳，让看门狗/状态查询立刻看到「守护在跑」，不用等第一个 tick。
    write_heartbeat();

    // 显式给了地址就记住：下次 `watch` / `run` / `push` 不带参数也能连上。
    let mut store = load_store();
    if let Some(t) = args.get("target").map(str::to_string) {
        if store.target.as_deref() != Some(t.as_str()) {
            store.target = Some(t);
            save_store(&store)?;
        }
    }
    // 显式给的宽限要记下来（`Some` 才代表用户设过），下次不带参数也照旧。
    if let Some(g) = args.get("idle-grace").and_then(|v| v.parse::<u32>().ok()) {
        if store.idle_grace != Some(g) {
            store.idle_grace = Some(g);
            save_store(&store)?;
        }
    }
    let target = args
        .get("target")
        .map(str::to_string)
        .or_else(|| store.target.clone());
    let grace = store.idle_grace();
    println!(
        "守护模式已启动：目标 {}；有任务才占用设备，{grace} 秒无活跃任务即交还。",
        target.as_deref().unwrap_or("自动发现")
    );
    // Web 管理后台：内嵌在同一进程，不新增进程/窗口，跟随不受端口占用影响。
    spawn_web(args);
    // 心跳：看门狗、`ensure`、`autostart status` 靠它判断守护在不在。5 秒一次——
    // 心跳过期即视为死亡，间隔越短，被结束后恢复得越快。写失败（磁盘满、权限）
    // 只影响这几个判断，不影响推送。
    tokio::spawn(async {
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            write_heartbeat();
        }
    });
    let mut watcher = Watcher::new(workbuddy_root());
    // 豆包跟随状态跨待命/占用两段复用：会话名与节点基线不能每次重来，
    // 否则刚交还设备再重连时，第一拍会把整棵树的节点数当成「正在生成」。
    let mut doubao_track: Option<DoubaoTrack> = None;
    let mut opencode_track: Option<OpencodeTrack> = None;
    let mut dsh_track: Option<DshTrack> = None;
    loop {
        // 只开豆包、没开 WorkBuddy 时也要跟：它是同一块屏上的另一只宠物。
        if !workbuddy_running() && !doubao_running() && !opencode_running() && !dsh_running() {
            // 没有 Agent 在跑时也别停卡片：推送走云端，跟设备占用无关。
            tick_card_source(&mut store);
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        println!("检测到 WorkBuddy，进入待命（只读会话，不占用设备）。");
        if !wait_for_task(&mut store, &mut watcher, &mut doubao_track, &mut opencode_track, &mut dsh_track).await? {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        println!("检测到任务，开始占用设备。");
        let mut session = Args {
            cmd: "run".into(),
            flags: args.flags.clone(),
        };
        session
            .flags
            .push(("exit-with-workbuddy".into(), "true".into()));
        session.flags.push(("standby".into(), "true".into()));
        let mut fails = 0u32;
        let mut exhausted = false;
        loop {
            match cmd_run(&session).await {
                // 任务结束交还设备、或 WorkBuddy 退出：都回外层重新待命。
                Ok(()) => break,
                Err(e) => {
                    eprintln!("本次会话异常结束：{e}");
                    // 每次会话只提示一次，别让 15/30/45 秒的重连把日志刷满。
                    if fails == 0 {
                        if let Some(hint) = device_hint(&e) {
                            eprintln!("　{hint}");
                        }
                    }
                    // 拿不到设备时别硬抢：已经没有活跃任务就把设备让出来。
                    let disk = load_store();
                    if !should_hold(&disk.model, now(), grace) {
                        println!("已无活跃任务，不再重连。");
                        break;
                    }
                    fails += 1;
                    if fails > 5 {
                        eprintln!("连续失败 {fails} 次，暂停重连，等下一个任务再试。");
                        exhausted = true;
                        break;
                    }
                    if !workbuddy_running() {
                        break;
                    }
                    let wait = 15 * fails as u64;
                    println!("{wait} 秒后重连（第 {fails} 次）");
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                }
            }
        }
        if exhausted {
            // 设备可能正在休眠或被人占用：先冷一会儿再回待命，否则
            // 「待命→发现有任务→重连→失败」会立刻转成高频循环。
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    }
}

async fn cmd_sound(args: &Args) -> Result<()> {
    let store = load_store();
    let status = args
        .get("status")
        .map(parse_status)
        .transpose()?
        .flatten()
        .context("需要 --status waiting|done")?;
    let volume = args
        .get("volume")
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(store.model.settings.volume)
        .min(100);
    let target = args.get("target").map(str::to_string).or(store.target);
    let dev = device::open(target.as_deref()).await?;
    println!(
        "已连接: id={} addr={}｜播放 {} 提示音（音量 {volume}%）",
        dev.summary.id,
        dev.summary.address,
        status.label()
    );
    // 实测连接后立刻发音频会被设备以结果码 4 拒绝；留出音频通路初始化时间。
    let settle = args
        .get("settle-ms")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(1500);
    tokio::time::sleep(Duration::from_millis(settle)).await;
    let result = dev.play(&device::clip(&sound::pcm(status)), volume).await;
    let closed = dev.close().await;
    match result {
        Ok(end) => println!("播放结束: {end:?}"),
        Err(e) => return Err(anyhow::anyhow!("播放失败: {e}")),
    }
    closed?;
    Ok(())
}

/// 不带任何参数（典型是双击 exe）时的默认动作：装好、开机自启、起看门狗、打开后台。
///
/// 这是交付版的主路径。用户从 Releases 下载后双击，浏览器里就该看到画面，
/// 不需要知道 cargo、命令行参数或 `autostart` 这些词。
fn quickstart() -> Result<()> {
    println!("AI 桌面宠物：正在安装并启动…");
    let installed = guard_bin();
    let current = std::env::current_exe().context("无法定位 ai-desktop-pet.exe")?;
    // 从 Downloads 双击时 current != installed，`write_autostart` 负责复制副本；
    // 双击已安装副本时它已经在位，跳过复制，但仍然刷新一次自启项。
    if current != installed || !installed.is_file() {
        write_autostart(None)?;
    } else {
        println!("程序已安装：{}", installed.display());
    }

    if supervise_running() {
        println!("看门狗已在运行。");
    } else {
        start_supervise()?;
        println!("已启动看门狗，等待后台就绪…");
    }

    let port = ai_desktop_pet::web::DEFAULT_PORT;
    let url = format!("http://127.0.0.1:{port}");
    if wait_port(port, std::time::Duration::from_secs(25)) {
        println!("后台已就绪：{url}");
    } else {
        // 不算失败：看门狗可能要等下一次计划任务心跳，页面稍后刷新就出来了。
        println!("后台启动稍慢，仍打开页面；若显示离线，几秒后刷新即可。");
    }
    open_browser(&url)?;
    Ok(())
}

/// 等后台端口能连上。看门狗 → 守护 → 内嵌 Web 要几秒，直接开浏览器只会看到「无法连接」。
fn wait_port(port: u16, timeout: std::time::Duration) -> bool {
    use std::time::{Duration, Instant};
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    false
}

/// 用系统默认浏览器打开后台。`cmd /c start` 会闪一下黑框，rundll32 不会。
fn open_browser(url: &str) -> Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
            .spawn()
            .context("打开浏览器失败")?;
    }
    #[cfg(not(windows))]
    {
        println!("请手动打开：{url}");
    }
    Ok(())
}

/// 双击运行失败时把窗口留住，否则控制台一闪而过，用户什么也看不到。
/// 脚本 / CI 里 stdin 不是终端，不会卡住。
fn pause_if_console() {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        println!("按回车关闭窗口…");
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
    }
}

fn usage() {
    println!(
        r#"ZECTRIX Note 4 像素宠物（WorkBuddy 版）

用法：
  ai-desktop-pet                                                     不带参数＝安装并打开后台（双击即可）
  ai-desktop-pet init    [--target IP|ID]                           首次使用引导：检查配置 → 连设备 → 预览 → 确认推送 → 自启
  ai-desktop-pet preview [--demo <状态>] [--out 路径] [--frame N] [--session <ID>] [--skin <id>]
                                                          渲染 400×300 预览，不连设备（--session 只看该会话）
  ai-desktop-pet scene   [--demo <状态>]                            打印布局 JSON（调试用）
  ai-desktop-pet sessions                                           列出可跟随的本机会话、状态与清单进度
  ai-desktop-pet skin     list|set <id>|current                        查看/切换 Buddy 图鉴造型（守护下一帧生效）
  ai-desktop-pet summary  [on|off|show]                             任务完成后在设备上翻页看总结；show 预览分页
  ai-desktop-pet check   [--target IP|ID]                           只核对设备，不推画面
  ai-desktop-pet sound   --status waiting|done [--target IP|ID] [--volume 0-100]
                                                          只播放一次提示音
  ai-desktop-pet quip                                       看一眼此刻从 WorkBuddy 界面读到的花絮（诊断用）
  ai-desktop-pet push    [--demo <状态>] [--target IP|ID] [--format gray16|gray4|mono]
                                                          单次推送后立即断开
  ai-desktop-pet run     [--target IP|ID] [--format F] [--volume 0-100] [--no-sound] [--no-animation]
                                                          常驻：跟随状态、按键翻页、提示音
  ai-desktop-pet watch   [--target IP|ID] [--idle-grace 秒]         守护：WorkBuddy 一启动就待命，有任务才占用设备，
                                                          任务结束 5 分钟内没有新任务即交还并回到待命
  ai-desktop-pet autostart on|off|status [--target IP|ID]           开机自启 + 看门狗；on 会装一份副本到数据目录、
                                                          立刻启动看门狗（不依赖下次登录），并写自启项
  ai-desktop-pet ensure  [--verbose]                                看门狗入口：WorkBuddy 在跑、守护不在跑就拉起；
                                                          幂等，可安全重复调用
  ai-desktop-pet where                                              显示数据与配置路径
  ai-desktop-pet forget                                             删除本机状态缓存

状态：working / waiting / done / error / stopped / unknown / idle
  演示状态带「演示」标记，不写入任务历史，也不代表真实任务进度。
造型：pixel 像素喵 / abacus 金算喵 / fortune 暴富喵 / astro 星际喵 / lens 镜头喵 / latte 拿铁喵
  （设备上长按上/下挨个换；也可以 skin set <id>）

设备需与电脑同一局域网，并在设备上开启「设置 → 网络同步 → 待机保持 Wi-Fi」。
"#
    );
}

#[tokio::main]
async fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    // 不带任何参数通常就是「双击 exe」：走安装并打开后台，而不是打印一屏帮助。
    // 需要帮助时用 `help` / `-h`，命令行用法完全不变。
    if argv.is_empty() {
        if let Err(e) = quickstart() {
            eprintln!("错误: {e}");
            pause_if_console();
            std::process::exit(1);
        }
        return;
    }
    let args = Args::parse(argv);
    let cmd = args.cmd.clone();
    // `--version` / `-V`：只打版本号，别掉进 usage 分支。
    if args.cmd == "version" || args.cmd == "-V" || args.has("version") {
        println!("ai-desktop-pet {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let result = match cmd.as_str() {
        "preview" | "scene" => {
            if cmd == "scene" {
                let mut a = args;
                a.flags.push(("scene".into(), "true".into()));
                cmd_preview(&a).await
            } else {
                cmd_preview(&args).await
            }
        }
        "sessions" | "ls" => cmd_sessions(&args).await,
        "skin" | "buddy" | "pet" => cmd_skin(&args),
        "summary" | "digest" => cmd_summary(&args),
        "init" | "setup" | "guide" => cmd_init(&args).await,
        "check" => cmd_check(&args).await,
        "sound" | "tone" => cmd_sound(&args).await,
        "voice" | "say" => cmd_voice(&args),
        "doubao" => cmd_doubao(&args),
        "opencode" => cmd_opencode(&args),
        "dsh" => cmd_dsh(&args),
        "web" | "admin" => {
            let port = args
                .get("port")
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(ai_desktop_pet::web::DEFAULT_PORT);
            ai_desktop_pet::web::serve(port, state_path(), data_dir()).await
        }
        "uia" | "tree" => {
            // 诊断用：把窗口的可访问性树打出来，定位输入框与发送按钮。
            // 默认看 WorkBuddy；传一个标题关键字可以看别的客户端（如 `uia 豆包`）。
            let pos = positional(&args);
            let needle = pos.first().copied().unwrap_or("WorkBuddy");
            if needle == "fg" {
                // 诊断：豆包跟随靠的就是这几个读数，看不准时先查它。
                println!("前台窗口：{:?}", uia::foreground_title());
                println!("空闲秒数：{:?}", uia::idle_seconds());
                println!("豆包节点数：{:?}", uia::descendant_count("豆包工作"));
                println!("豆包窗口标题：{:?}", uia::window_title_matching("豆包工作"));
                println!("豆包进度快照：{:?}", uia::snapshot("豆包工作"));
            }
            let nodes = if needle == "fg" { vec![] } else { uia::dump_window(needle) };
            if needle != "fg" {
                println!("窗口「{needle}」共 {} 个节点（只列可聚焦 / 可编辑 / 按钮）", nodes.len());
            }
            for (i, n) in nodes.iter().enumerate() {
                if !(n.focusable
                    || n.patterns.contains("value")
                    || n.patterns.contains("text")
                    || matches!(n.control.as_str(), "Button" | "Edit" | "Document")
                    // 诊断：确认卡的文案可能落在别的控件类型上，也要打出来。
                    || n.name.contains("允许")
                    || n.name.contains("拒绝")
                    || n.name.contains("询问规则"))
                {
                    continue;
                }
                let name: String = n.name.chars().take(30).collect();
                println!(
                    "{i:>4} {:<9} focus={:<5} {:<10} class={:<18} name={name}",
                    n.control,
                    n.focusable,
                    n.patterns,
                    n.class.chars().take(18).collect::<String>()
                );
            }
            Ok(())
        }
        "quip" => {
            // 诊断用：看一眼此刻从 WorkBuddy 界面读到的花絮是什么。
            match uia::current_quip() {
                Some(quip) => println!("界面当前花絮：{quip}"),
                None => println!("没读到花絮（窗口不在、气泡被关掉，或此刻不在任务中）"),
            }
            Ok(())
        }
        "push" | "once" => cmd_push(&args).await,
        "run" | "start" => cmd_run(&args).await,
        "watch" | "daemon" => cmd_watch(&args).await,
        "autostart" | "startup" => cmd_autostart(&args),
        "ensure" | "watchdog" => cmd_ensure(&args),
        "supervise" | "supervisor" => cmd_supervise(&args).await,
        "balance" | "credit" => {
            println!("积分余额是云端数据、本地读不到，该显示项已下线；");
            println!("左下角现在显示当前会话的上下文占用（读 workbuddy.db 的 session_usage）。");
            Ok(())
        }
        "where" => {
            println!("配置: {}", state_path().display());
            println!("输出: {}", out_dir().display());
            println!("会话: {}", workbuddy_root().display());
            Ok(())
        }
        "forget" => {
            let path = state_path();
            match std::fs::remove_file(&path) {
                Ok(()) => println!("已删除 {}", path.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    println!("没有已保存的状态。")
                }
                Err(e) => eprintln!("删除失败: {e}"),
            }
            Ok(())
        }
        _ => {
            usage();
            Ok(())
        }
    };
    if let Err(e) = result {
        eprintln!("错误: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workbuddy_process_name_matches_old_and_new() {
        // 5.13.2 起主程序叫 WorkBuddy-app.exe；旧版叫 WorkBuddy.exe，两者都要认。
        assert!(workbuddy_process_listed(
            "\"WorkBuddy-app.exe\",\"34968\",\"Console\",\"1\",\"120,000 K\"\n"
        ));
        assert!(workbuddy_process_listed(
            "\"WorkBuddy.exe\",\"1234\",\"Console\",\"1\",\"80,000 K\"\n"
        ));
        // 插件辅助进程和服务进程不是主程序，不能当成 WorkBuddy 还在跑。
        assert!(!workbuddy_process_listed(
            "\"workbuddy-cu.exe\",\"14344\",\"Console\",\"1\",\"10,000 K\"\n\"workbuddy-cua.exe\",\"22048\",\"Console\",\"1\",\"10,000 K\"\n"
        ));
        assert!(!workbuddy_process_listed(
            "\"Workbuddy Remote Service.exe\",\"13544\",\"Services\",\"0\",\"5,000 K\"\n"
        ));
        assert!(!workbuddy_process_listed("信息: 没有运行的任务匹配指定标准。\n"));
    }

    /// `wait_port` 必须有上限：双击部署时它挡在打开浏览器之前，
    /// 一旦后台没起来又死等，用户看到的就是「双击没反应」。
    #[test]
    fn wait_port_gives_up_on_a_closed_port() {
        let started = std::time::Instant::now();
        assert!(!wait_port(1, std::time::Duration::from_millis(300)), "端口 1 不该有人监听");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "超时后应立即返回，实际 {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_future_timestamp_does_not_pin_the_device() {
        // 机器重启时系统时间可能短暂跳错，那几拍写下的 updated_at 会落在未来。
        // 它既不该算「在跑」，也不该被当成「最后一次活动」——否则设备永远不交还。
        let at = now();
        let mut model = Model::default();
        let mut e = event(1, Status::Working);
        e.thread_id = Some("future".into());
        model.tasks.push(Task {
            event: e,
            source: "workbuddy".into(),
            updated_at: at + 8 * 3600,
            stale: false,
        });
        assert!(model.running(at).is_empty(), "未来时间的记录不能算在跑");
        assert!(!should_hold(&model, at, 300), "未来时间不能当最后一次活动");
    }

    #[test]
    fn confirmation_card_is_pushed_even_when_the_timer_stands_still() {
        // 实测场景：确认卡弹出时界面还写着「已处理 N 分」，文案没变、5 分钟也没到。
        // 只按前两个条件判断就会把「轮到你出手」吞掉——屏幕继续显示正在工作。
        assert!(should_push_detail(false, false, true));
        assert!(!should_push_detail(false, false, false));
        assert!(should_push_detail(true, false, false));
        assert!(should_push_detail(false, true, false));
    }

    fn event(seq: u64, status: Status) -> TaskEvent {
        TaskEvent {
            task_id: "t1".into(),
            thread_id: None,
            seq,
            status,
            title: "真实任务".into(),
            detail: String::new(),
            agent: "WorkBuddy".into(),
            summary: String::new(),
        }
    }

    fn model_with(seq: u64, status: Status, at: i64) -> Model {
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        m.apply(event(seq, status), "workbuddy", at).unwrap();
        m
    }

    /// 界面上的计时带秒，直接上屏会让墨水屏每分钟刷几十次；压到分钟级。
    #[test]
    fn elapsed_label_is_compacted_to_minutes() {
        assert_eq!(compact_elapsed("已处理 4 分 27 秒"), "已处理4分");
        assert_eq!(compact_elapsed("共用时 1 分 31 秒"), "共用时1分");
        // 不满一分钟时保留秒：这时候「已处理27秒」本身就是有用的信息。
        assert_eq!(compact_elapsed("已处理 27 秒"), "已处理27秒");
        assert_eq!(compact_elapsed(""), "");
    }

    /// 一轮刚答完时用户常马上补一句：此刻没有「正在跑」的会话，也必须能
    /// 指出投给谁，不能只剩一句「当前窗口」让人猜。
    #[test]
    fn voice_targets_fall_back_to_the_session_that_just_finished() {        let m = model_with(1, Status::Done, 1_000);
        let targets = voice_targets(&m, 1_010);
        assert_eq!(targets.len(), 1, "刚完成的会话要能作为投递目标");
        assert_eq!(targets[0].session, "t1");
        assert_eq!(targets[0].title, "真实任务");

        // 超过 stale_minutes 也还在候选里：用户可能就是想投给刚放下的那个会话。
        // 真正的边界是 Watcher 的 12 小时扫描窗口，不是 15 分钟陈旧标记。
        let stale_at = 1_000 + m.settings.stale_minutes as i64 * 60 + 5;
        assert_eq!(voice_targets(&m, stale_at).len(), 1);
    }

    /// 会话 id 必须是基础 UUID，且「别的会话」也要能选——录音不是只能投给
    /// 正在跑的那一个。
    #[test]
    fn voice_targets_use_base_session_id_and_cover_other_chats() {
        let mk = |task: &str, thread: &str, seq: u64, status: Status| TaskEvent {
            task_id: task.into(),
            thread_id: Some(thread.into()),
            seq,
            status,
            title: thread.into(),
            detail: String::new(),
            agent: "WorkBuddy".into(),
            summary: String::new(),
        };
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        m.apply(mk("a-u1", "sess-a", 1, Status::Working), "workbuddy", 100)
            .unwrap();
        m.apply(mk("a-u2", "sess-a", 2, Status::Done), "workbuddy", 110)
            .unwrap();
        m.apply(mk("b-u1", "sess-b", 1, Status::Done), "workbuddy", 120)
            .unwrap();

        let targets = voice_targets(&m, 130);
        let ids: Vec<_> = targets.iter().map(|t| t.session.as_str()).collect();
        assert!(ids.contains(&"sess-a"), "正在跑的会话要在列表里：{ids:?}");
        assert!(ids.contains(&"sess-b"), "别的会话也要能选：{ids:?}");
        assert!(
            !ids.iter().any(|id| id.contains("-u")),
            "必须用基础会话 id，深链才认：{ids:?}"
        );
        assert_eq!(
            ids.iter().filter(|id| **id == "sess-b").count(),
            1,
            "同一会话的多轮要去重：{ids:?}"
        );
    }

    /// opencode 的会话也要能作为语音目标，且带上 source 让投递走 CLI 而不是界面粘贴。
    #[test]
    fn voice_targets_include_opencode_with_source() {
        let ev = TaskEvent {
            task_id: "oc-ses_de4130a03ffeYiIdTa33NDpOXs".into(),
            thread_id: Some("ses_de4130a03ffeYiIdTa33NDpOXs".into()),
            seq: 1,
            status: Status::Working,
            title: "GitHub 迁移建议".into(),
            detail: String::new(),
            agent: "opencode".into(),
            summary: String::new(),
        };
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        m.apply(ev, "opencode", 100).unwrap();
        let targets = voice_targets(&m, 130);
        assert!(targets.iter().any(|t| t.session == "ses_de4130a03ffeYiIdTa33NDpOXs"));
        let oc = targets
            .iter()
            .find(|t| t.session == "ses_de4130a03ffeYiIdTa33NDpOXs")
            .unwrap();
        assert_eq!(oc.source, "opencode");
    }

    /// 完成信号只看 idle 的推进，首次见到会话不报（避免重启后补报旧完成）。
    #[test]
    fn opencode_completion_only_on_idle_advance() {
        assert!(!opencode_turn_completed(None, 1_790_000));
        assert!(!opencode_turn_completed(Some(100), 100));
        assert!(!opencode_turn_completed(Some(200), 100));
        assert!(opencode_turn_completed(Some(100), 200));
    }

    /// 同一会话连续两轮完成：每轮独立 task_id，不能被上一轮终态挡住。
    #[test]
    fn opencode_consecutive_done_turns_are_not_blocked() {
        let mut m = Model::default();
        let mk = |task_id: &str, seq: u64| TaskEvent {
            task_id: task_id.into(),
            thread_id: Some("ses-x".into()),
            seq,
            status: Status::Done,
            title: "任务".into(),
            detail: String::new(),
            agent: "opencode".into(),
            summary: String::new(),
        };
        assert!(m.apply(mk("oc-ses-x-1000", 10), "opencode", 100).unwrap());
        assert!(m.apply(mk("oc-ses-x-2000", 20), "opencode", 200).unwrap());
        let last = latest_task_of(&m, "opencode", "ses-x", Status::Done).unwrap();
        assert_eq!(last.event.task_id, "oc-ses-x-2000");
    }

    /// 补报完成后屏幕必须翻到「任务完成」，不能继续挑旧的 Working 记录。
    #[test]
    fn opencode_completion_replaces_stale_working_task() {
        let mut m = Model::default();
        let working = TaskEvent {
            task_id: "oc-ses-x".into(),
            thread_id: Some("ses-x".into()),
            seq: 10,
            status: Status::Working,
            title: "任务".into(),
            detail: String::new(),
            agent: "opencode".into(),
            summary: String::new(),
        };
        m.apply(working, "opencode", 100).unwrap();
        assert_eq!(m.current(110).unwrap().status(), Status::Working);

        retire_opencode_active(&mut m, "ses-x");
        let done = TaskEvent {
            task_id: "oc-ses-x-1234".into(),
            thread_id: Some("ses-x".into()),
            seq: 20,
            status: Status::Done,
            title: "任务".into(),
            detail: String::new(),
            agent: "opencode".into(),
            summary: String::new(),
        };
        m.apply(done, "opencode", 120).unwrap();
        assert_eq!(m.current(130).unwrap().status(), Status::Done);
    }

    #[test]
    fn releases_only_after_the_grace_period_with_no_active_task() {
        // 任务在跑：不管多久都占着。
        let m = model_with(1, Status::Working, 5_000);
        assert!(!may_release(&m, 5_000, 60));
        assert!(!may_release(&m, 5_300, 60));
        // 任务完成：从完成那一刻起算，满 60 秒才交还。
        let m = model_with(1, Status::Done, 200);
        assert!(!may_release(&m, 200, 60));
        assert!(!may_release(&m, 259, 60));
        assert!(may_release(&m, 260, 60));
    }

    #[test]
    fn a_new_task_cancels_a_pending_release() {
        let mut m = model_with(1, Status::Done, 200);
        assert!(!may_release(&m, 230, 60));
        // 宽限期内用户又发了一条：继续占着，不必断开再重连。
        m.apply(event(2, Status::Working), "workbuddy", 230)
            .unwrap();
        assert!(!may_release(&m, 231, 60));
        assert!(!may_release(&m, 400, 60));
        // 再次结束后重新计时。
        m.apply(event(3, Status::Done), "workbuddy", 410).unwrap();
        assert!(!may_release(&m, 410, 60));
        assert!(may_release(&m, 470, 60));
    }

    #[test]
    fn a_pending_confirmation_keeps_the_device_until_it_is_answered() {
        // 「等你确认 / 等你回答」不是「一轮答完了」——它就是要人回电脑，
        // 而设备正是这条通知唯一的出口。到点撒手会让确认卡和连接一起消失，
        // 紧接着新记录又把它拉回来（实测 20 分钟抖了 13 轮）。
        let m = model_with(1, Status::Waiting, 100);
        assert!(should_hold(&m, 400, 300));
        assert!(!may_release(&m, 5_000, 300));
        // 超过 15 分钟也不算「状态待确认」：等待不会自己往前走，但依然有效。
        assert_eq!(
            m.current(5_000).map(|t| t.status()),
            Some(Status::Waiting),
            "等待确认的任务不能被陈旧判定降级"
        );

        // 确认处理完、这一轮结束：从结束那一刻起算，满 grace 才交还。
        let mut done = m.clone();
        done.apply(event(2, Status::Done), "workbuddy", 5_000)
            .unwrap();
        assert!(!may_release(&done, 5_299, 300));
        assert!(may_release(&done, 5_300, 300));

        // 还在跑的任务不受宽限影响：一直占着（静默超过 15 分钟才算状态待确认）。
        let m = model_with(1, Status::Working, 100);
        assert!(!may_release(&m, 1_000, 60));
        assert!(may_release(&m, 1_100, 60));
    }

    #[test]
    fn zero_or_absent_grace_releases_immediately() {
        let m = model_with(1, Status::Done, 100);
        assert!(may_release(&m, 100, 0));
        // 负值按 0 处理，不会卡住不交还。
        assert!(may_release(&m, 100, -5));
        // 一个任务都没有（手动 run --standby）：直接交还。
        let m = Model::default();
        assert!(may_release(&m, 100, 60));
    }

    #[test]
    fn default_grace_is_five_minutes_after_the_last_task() {
        // 规则：任务完成后 5 分钟内没有新任务下达就解除占用。
        let store = Store::default();
        assert_eq!(store.idle_grace(), 300);
        let m = model_with(1, Status::Done, 1_000);
        assert!(!may_release(&m, 1_000, store.idle_grace()));
        assert!(!may_release(&m, 1_299, store.idle_grace()));
        assert!(may_release(&m, 1_300, store.idle_grace()));
    }

    #[test]
    fn an_explicit_grace_is_not_mistaken_for_the_default() {
        // 显式设过（Some）就必须以它为准，不能被「等于默认值」误判成没设过，
        // 否则写回 state.json 时会被磁盘旧值盖回去。
        let mut store = Store {
            idle_grace: Some(90),
            ..Store::default()
        };
        assert_eq!(store.idle_grace(), 90);
        // 设成和默认一样的 300 也要能分辨：Some(300) 不等于 None。
        store.idle_grace = Some(300);
        assert!(store.idle_grace.is_some());
    }

    #[test]
    fn heartbeat_parses_pid_and_time() {
        assert_eq!(parse_heartbeat("4242\n1700000000\n"), Some((4242, 1_700_000_000)));
        // 只有一行、或不是数字，都算无效——宁可当成「没有守护」，也不能误判成活着。
        assert_eq!(parse_heartbeat("4242\n"), None);
        assert_eq!(parse_heartbeat(""), None);
        assert_eq!(parse_heartbeat("abc\ndef\n"), None);
    }

    #[test]
    fn device_long_press_cycles_skins() {
        // 长按一下换一只，走到头绕回去，正反两个方向都要对。
        assert_eq!(step_skin(Skin::Pixel, 1), Skin::Abacus);
        assert_eq!(step_skin(Skin::Lens, 1), Skin::Latte);
        // 豆包芽不在 WorkBuddy 的循环里：绕回第一只（星芽喵），而不是切成人形。
        assert_eq!(step_skin(Skin::Latte, 1), Skin::Sprout);
        assert_eq!(step_skin(Skin::Sprout, -1), Skin::Latte);
        // 就算当前存的是豆包芽（手工改过配置），也回到 WorkBuddy 的第一只。
        assert_eq!(step_skin(Skin::Doubao, 1), Skin::Sprout);
        // 按满一轮回到原样，不会越界 panic（造型数量以可选项为准）。
        let mut s = Skin::Sprout;
        for _ in 0..Skin::for_agent("workbuddy").len() {
            s = step_skin(s, 1);
        }
        assert_eq!(s, Skin::Sprout);
    }

    #[test]
    fn device_hint_points_at_the_real_cause() {
        // 连不上最常见的原因是设备断网休眠，提示里必须给出「联网保持」这条出路，
        // 否则日志只有「没有发现可用设备」，用户会去查 IP 和路由器。
        let offline: anyhow::Error = zectrix_sdk::Error::NoDevice.into();
        assert!(device_hint(&offline).unwrap().contains("联网保持"));
        let busy: anyhow::Error = zectrix_sdk::Error::Busy.into();
        assert!(device_hint(&busy).unwrap().contains("8 秒"));
        // 别的错误不硬套建议，免得把人带偏。
        let other = anyhow::anyhow!("图像无效");
        assert!(device_hint(&other).is_none());
    }

    #[test]
    fn old_state_without_skin_defaults_to_sprout() {
        // 没有 pet_skin 的 state.json 用新默认形象：星芽喵。
        let old = r#"{"model":{"settings":{"follow_enabled":true,"animation":true,
            "stale_minutes":15,"sound_enabled":true,"volume":90}},
            "target":"192.168.50.123","format":"gray16"}"#;
        let store: Store = serde_json::from_str(old).unwrap();
        assert_eq!(store.model.settings.pet_skin, "sprout");
        assert_eq!(store.target.as_deref(), Some("192.168.50.123"));
        assert!(!store.skin_explicit);
    }

    #[test]
    fn skin_survives_a_round_trip_and_explicit_flag_stays_local() {
        let mut store = Store::default();
        store.model.settings.pet_skin = "astro".into();
        store.skin_explicit = true;
        let bytes = serde_json::to_vec(&store).unwrap();
        // 显式标记只在内存里：不能污染 state.json，更不能让守护下次读成 true。
        assert!(!String::from_utf8_lossy(&bytes).contains("skin_explicit"));
        let back: Store = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(back.model.settings.pet_skin, "astro");
        assert!(!back.skin_explicit);
    }
}
