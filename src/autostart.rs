//! 开机自启的开关逻辑（后台与 CLI 共用）。
//!
//! 交付给最终用户的产品不能要求他去终端敲命令，所以这里把「写/删启动文件夹里的
//! vbs」封装成两个函数，后台设置页一个开关就能调。CLI 的 `autostart on/off`
//! 走的是同一份逻辑（web 通过调用自身 exe 复用，避免两份实现漂移）。
use std::path::{Path, PathBuf};

/// 当前用户的「启动」文件夹：`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`。
pub fn startup_dir() -> Option<PathBuf> {
    std::env::var("APPDATA").ok().map(|a| {
        Path::new(&a)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup")
    })
}

/// 自启项文件。用 vbs 而不是 exe：登录时能隐藏窗口启动看门狗。
pub fn entry_path() -> Option<PathBuf> {
    startup_dir().map(|d| d.join("zectrix-ai-desktop-pet.vbs"))
}

/// 是否已开启开机自启（以启动文件夹里有没有这份 vbs 为准）。
pub fn enabled() -> bool {
    entry_path().map(|p| p.is_file()).unwrap_or(false)
}

/// 已安装副本；`cargo clean` 抹不掉它，自启项要指向这里。
pub fn installed_exe() -> PathBuf {
    let bin = std::env::var("LOCALAPPDATA")
        .map(|b| Path::new(&b).join("zectrix-ai-desktop-pet").join("bin").join("ai-desktop-pet.exe"))
        .ok();
    match bin {
        Some(p) if p.is_file() => p,
        _ => std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ai-desktop-pet.exe")),
    }
}

/// 开关开机自启：调用自身 exe 的 `autostart on/off`，日志一并带回给后台显示。
///
/// 走子进程而不是把整套注册逻辑搬进 lib，是因为 `autostart on` 还要顺带复制副本、
/// 注册计划任务、立刻拉起看门狗——那些都在 CLI 里，重复实现迟早漂移。
pub fn set(on: bool) -> anyhow::Result<String> {
    use std::process::Command;
    let exe = installed_exe();
    if !exe.is_file() {
        anyhow::bail!("找不到程序本体：{}", exe.display());
    }
    let mut cmd = Command::new(&exe);
    cmd.arg("autostart").arg(if on { "on" } else { "off" });
    if !on {
        // 只摘自启、不停进程：后台开关关掉的是「下次开机是否自动起」，
        // 不该顺手把正在服务的守护杀掉（否则页面刚点完就断线）。
        cmd.arg("--keep-alive");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| anyhow::anyhow!("调用 {} 失败：{e}", exe.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        anyhow::bail!("{}", if stderr.is_empty() { stdout } else { stderr });
    }
    // 以落地结果为准：命令说成功但文件没写出来，就不算开。
    let now = enabled();
    if now != on {
        anyhow::bail!(
            "自启项没有{}：{}",
            if on { "写入" } else { "移除" },
            entry_path().map(|p| p.display().to_string()).unwrap_or_default()
        );
    }
    Ok(if stdout.is_empty() { format!("已{}开机自启", if on { "开启" } else { "关闭" }) } else { stdout })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 自启项必须是启动文件夹里的 vbs；路径解析错了会写到别处，用户重启就失效。
    #[test]
    fn entry_path_is_in_startup_folder() {
        let p = entry_path().expect("APPDATA 应存在");
        let s = p.to_string_lossy().replace('\\', "/");
        assert!(s.ends_with("Start Menu/Programs/Startup/zectrix-ai-desktop-pet.vbs"), "实际：{s}");
    }

    /// 未写入时必须是 false——后台开关的初始状态靠它，不能默认成已开启。
    #[test]
    fn enabled_reflects_file_presence() {
        let p = entry_path().unwrap();
        let existed = p.is_file();
        // 真实用户机器上可能已经开着，这里只校验「报告与文件一致」。
        assert_eq!(enabled(), existed);
    }
}
