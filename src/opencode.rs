//! 跟随 opencode（CLI 与桌面端共用同一份本地库）。
//!
//! 和豆包相反，opencode 的状态是**明写在库里的**，不用猜界面：
//! `~/.local/share/opencode/opencode.db` 的 `session_v2` 每一行都带
//! `time_busy`（本轮开始）、`time_idle`（本轮结束）、`idle_outcome`（结束原因）、
//! `time_compacting`（上下文压缩中）。`time_busy > time_idle` 就是「正在干活」，
//! 反过来就是「上一轮已结束」。`permission` 表里有行，就是有确认在等你点头。
//!
//! 桌面端和 CLI 写的是同一个库、同一张表，所以这一条通道同时覆盖两端；
//! 以后桌面端换了别的存储，只要改 `db_path()` 与这两条 SQL 即可。
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::model::Status;

/// 一个 opencode 会话的当前处境（只取判定需要的字段）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OcSession {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub directory: String,
    /// 本轮开始（毫秒时间戳，0 表示没记录）。
    pub busy_at: i64,
    /// 本轮结束（毫秒，0 表示还没结束）。
    pub idle_at: i64,
    /// `succeeded` / `failed` / `cancelled`，空表示没写。
    pub outcome: String,
    /// 这一行最后更新时间（毫秒）。
    pub updated_at: i64,
    /// 该会话累计消耗的 token（input + output + reasoning + cache read/write）。
    /// 只用于统计，不进设备左下角——那个位置要的是「当前上下文」。
    pub tokens: u32,
    /// opencode 界面右侧 Context 显示的数：当前会话已用的输入 token。
    /// 不含 cache read，所以比 `tokens` 小得多，才是「还能聊多久」的口径。
    pub ctx_used: u32,
    /// 模型目录里的 `limit.context`（如 1048576），用来算百分比。
    pub ctx_size: Option<u32>,
}

/// 一条待确认的权限请求。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OcPermission {
    pub project_id: String,
    pub action: String,
    pub resource: String,
}

/// opencode 的本地库。桌面端与 CLI 共用。
pub fn db_path() -> Option<PathBuf> {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()?;
    let path = PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("opencode")
        .join("opencode.db");
    path.is_file().then_some(path)
}

/// opencode CLI 的实体路径。守护进程由计划任务启动，PATH 里往往没有 npm 全局目录，
/// 直接 `Command::new("opencode")` 会报 program not found——所以先探几个常见安装位置，
/// 找不到再退回 PATH（开发时手跑的情形）。
pub fn cli_path() -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        let root = PathBuf::from(&appdata).join("npm");
        candidates.push(root.join("node_modules").join("@opencode").join("cli").join("bin").join("opencode.exe"));
        candidates.push(root.join("opencode.cmd"));
        candidates.push(root.join("opencode.exe"));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(&local)
                .join("Programs")
                .join("@opencode")
                .join("cli")
                .join("bin")
                .join("opencode.exe"),
        );
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let root = PathBuf::from(&home);
        candidates.push(root.join(".local").join("bin").join("opencode.exe"));
        candidates.push(root.join(".local").join("bin").join("opencode"));
    }
    for p in candidates {
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("opencode")
}

/// 会话当前用的模型，供语音投递的 CLI 沿用。
/// CLI 有自己的默认模型（额度可能已用完），不指定就会用错模型报
/// `Free usage limit reached`，而用户其实只是在当前会话里补一句话。
pub fn session_model(session: &str) -> Option<String> {
    let conn = open_db()?;
    let raw: String = conn
        .query_row(
            "select coalesce(model,'') from session_v2 where id = ?1",
            [session],
            |r| r.get(0),
        )
        .ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let id = v.get("id")?.as_str()?;
    let provider = v
        .get("providerID")
        .and_then(|p| p.as_str())
        .unwrap_or("opencode");
    let variant = v.get("variant").and_then(|x| x.as_str()).unwrap_or("");
    let model = if variant.is_empty() {
        format!("{provider}/{id}")
    } else {
        format!("{provider}/{id}#{variant}")
    };
    Some(model)
}

/// 打开只读连接。直连失败（副本被锁死/权限不足）时复制一份再开。
pub fn open_db() -> Option<rusqlite::Connection> {
    let src = db_path()?;
    if let Ok(conn) =
        rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    {
        return Some(conn);
    }
    let tmp = std::env::temp_dir().join("opencode-pet-ro.db");
    let _ = std::fs::remove_file(&tmp);
    std::fs::copy(&src, &tmp).ok()?;
    let _ = std::fs::copy(src.with_extension("db-wal"), tmp.with_extension("db-wal"));
    rusqlite::Connection::open(&tmp).ok()
}

/// 模型目录缓存在 `kv` 里，body 是每个 provider 的 models 表，模型带
/// `limit.context`。键同时存 `id` 与 `providerID/id`，按会话的 `model` 字段取。
///
/// opencode 升级后这个键从 `models-dev:v3:catalog` 换成了 `models-dev:v4:catalog`。
/// 只读旧键会查不到窗口大小，`main.rs` 于是继续使用 state.json 里上一只模型的
/// 旧窗口——63 万 token 按旧的 1M 窗口显示 60%，而当前模型其实是 4M 窗口（15%）。
/// 所以先读 v4，老库再退回 v3。
fn context_limits(conn: &rusqlite::Connection) -> HashMap<String, u32> {
    for key in ["models-dev:v4:catalog", "models-dev:v3:catalog"] {
        if let Some(map) = parse_catalog(conn, key) {
            if !map.is_empty() {
                return map;
            }
        }
    }
    HashMap::new()
}

fn parse_catalog(conn: &rusqlite::Connection, key: &str) -> Option<HashMap<String, u32>> {
    let mut out = HashMap::new();
    let value: String = conn
        .query_row("select value from kv where key=?1", [key], |r| r.get(0))
        .ok()?;
    let envelope: serde_json::Value = serde_json::from_str(&value).ok()?;
    let body_str = envelope.get("body")?.as_str()?;
    let body: serde_json::Value = serde_json::from_str(body_str).ok()?;
    for (provider, data) in body.as_object().into_iter().flatten() {
        let Some(models) = data.get("models").and_then(|v| v.as_object()) else {
            continue;
        };
        for (id, m) in models {
            let Some(ctx) = m
                .get("limit")
                .and_then(|l| l.get("context"))
                .and_then(|v| v.as_u64())
                .and_then(|n| u32::try_from(n).ok())
            else {
                continue;
            };
            let pid = m
                .get("providerID")
                .and_then(|v| v.as_str())
                .unwrap_or(provider.as_str());
            out.insert(format!("{pid}/{id}"), ctx);
            out.insert(id.clone(), ctx);
        }
    }
    Some(out)
}

/// 会话 `model` 字段（JSON）→ 查目录用的键。
fn model_key(model_json: &str) -> Option<String> {
    let m: serde_json::Value = serde_json::from_str(model_json).ok()?;
    let id = m.get("id")?.as_str()?;
    let pid = m.get("providerID").and_then(|v| v.as_str()).unwrap_or("");
    Some(if pid.is_empty() { id.into() } else { format!("{pid}/{id}") })
}

/// 最近 `window_secs` 秒内还在更新的顶层会话，最新的排在前面。
/// 子会话（`parent_id` 非空）是主会话派出去的小工，不单独占屏。
pub fn recent_sessions(conn: &rusqlite::Connection, at: i64, window_secs: i64) -> Vec<OcSession> {
    let since_ms = (at - window_secs) * 1000;
    let sql = "select id, coalesce(project_id,''), coalesce(title,''), coalesce(directory,''),
                      coalesce(time_busy,0), coalesce(time_idle,0),
                      coalesce(idle_outcome,''), coalesce(time_updated,0),
                      coalesce(tokens_input,0), coalesce(tokens_output,0),
                      coalesce(tokens_reasoning,0), coalesce(tokens_cache_read,0),
                      coalesce(tokens_cache_write,0), coalesce(model,'')
               from session_v2
               where parent_id is null and coalesce(time_updated,0) >= ?1
               order by time_updated desc limit 12";
    let Ok(mut stmt) = conn.prepare(sql) else {
        return Vec::new();
    };
    let limits = context_limits(conn);
    let rows = stmt.query_map([since_ms], |r| {
        let session_id: String = r.get(0)?;
        let model: String = r.get(13)?;
        let ctx_used = context_used(conn, &session_id);
        let ctx_size = model_key(&model).and_then(|k| limits.get(&k).copied());
        Ok(OcSession {
            id: session_id,
            project_id: r.get(1)?,
            title: r.get(2)?,
            directory: r.get(3)?,
            busy_at: r.get(4)?,
            idle_at: r.get(5)?,
            outcome: r.get(6)?,
            updated_at: r.get(7)?,
            tokens: sum_tokens(&[
                r.get(8)?, r.get(9)?, r.get(10)?, r.get(11)?, r.get(12)?,
            ]),
            ctx_used,
            ctx_size,
        })
    });
    rows.map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

/// 五项 token 相加，负数（脏数据）按 0 计，避免 u32 转换翻车。
fn sum_tokens(parts: &[i64]) -> u32 {
    parts.iter().map(|&n| n.max(0) as u32).sum()
}

/// opencode 界面右侧 Context 的口径：最近一条有 token 统计的助手消息，
/// 把 input + output + reasoning + cache.read + cache.write 全算上。
/// 不能用会话累计的 `tokens_input`——那是整场会话之和，会远高于屏幕上那个数。
fn context_used(conn: &rusqlite::Connection, session: &str) -> u32 {
    let Ok(mut stmt) = conn.prepare(
        "select data from session_message where session_id = ?1 and type = 'assistant'
         order by time_updated desc limit 12",
    ) else {
        return 0;
    };
    let Ok(rows) = stmt.query_map([session], |r| r.get::<_, String>(0)) else {
        return 0;
    };
    for data in rows.flatten() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&data) else {
            continue;
        };
        let Some(t) = v.get("tokens") else {
            continue; // 还在流式输出、没落统计的消息
        };
        let num = |k: &str| t.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        let cache = t.get("cache");
        let read = cache.and_then(|c| c.get("read")).and_then(|x| x.as_u64()).unwrap_or(0);
        let write = cache.and_then(|c| c.get("write")).and_then(|x| x.as_u64()).unwrap_or(0);
        let used = num("input") + num("output") + num("reasoning") + read + write;
        if used > 0 {
            return used.min(u32::MAX as u64) as u32;
        }
    }
    0
}

/// 所有还没被处理掉的权限请求。opencode 处理完就会把行删掉。
pub fn pending_permissions(conn: &rusqlite::Connection) -> Vec<OcPermission> {
    let sql = "select coalesce(project_id,''), coalesce(action,''), coalesce(resource,'')
               from permission";
    let Ok(mut stmt) = conn.prepare(sql) else {
        return Vec::new();
    };
    let rows = stmt.query_map([], |r| {
        Ok(OcPermission { project_id: r.get(0)?, action: r.get(1)?, resource: r.get(2)? })
    });
    rows.map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

/// 这个会话是不是正等你回答问题（`question` 工具挂在半空）。
///
/// 和 `permission` 表不是一回事：opencode 的「问你一句」不写权限行，而是
/// `session_part` 里一个 `name = "question"` 的 tool part。它还没跑完
/// （status 不是 completed/error、也没有 completed 时间）就是该提示
/// 「请回到电脑确认」的时候。之前只认 permission 表，opencode 弹出选择题时
/// 卡片仍写「正在调用工具」，人在屏幕前完全看不出它在等自己。
pub fn pending_question(conn: &rusqlite::Connection, session: &str) -> Option<String> {
    // 不在 SQL 里用 like 匹配 JSON：opencode 存的是紧凑 JSON，但别的版本/工具
    // 可能带空格，按格式匹配很容易静默失效。取最近几条 tool part 在内存里判断。
    let sql = "select coalesce(data,'') from session_part
               where session_id = ?1 and type = 'tool'
               order by time_updated desc limit 10";
    let Ok(mut stmt) = conn.prepare(sql) else {
        return None;
    };
    let Ok(rows) = stmt.query_map([session], |r| r.get::<_, String>(0)) else {
        return None;
    };
    for data in rows.flatten() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&data) else {
            continue;
        };
        if v.get("name").and_then(|n| n.as_str()) != Some("question") {
            continue;
        }
        let state = v.get("state");
        let status = state
            .and_then(|s| s.get("status"))
            .and_then(|s| s.as_str())
            .unwrap_or("");
        // 答完之后 opencode 会把 status 改成 completed，并在顶层 time 里写 completed。
        if status == "completed" || status == "error" {
            continue;
        }
        if v.get("time")
            .and_then(|t| t.get("completed"))
            .is_some_and(|t| !t.is_null())
        {
            continue;
        }
        let q = state
            .and_then(|s| s.get("input"))
            .and_then(|i| i.get("questions"))
            .and_then(|q| q.as_array())
            .and_then(|a| a.first())
            .and_then(|q| q.get("question"))
            .and_then(|q| q.as_str())
            .unwrap_or("");
        return Some(q.trim().to_string());
    }
    None
}

/// 这个会话此刻在干什么：取最近还在跑的 tool part，翻成一句中文短句。
/// 只取最后几条 part，够判断「手里是什么活」，不必扫整库。
pub fn last_activity(conn: &rusqlite::Connection, session: &str) -> Option<String> {
    let sql = "select coalesce(data,'') from session_part
               where session_id = ?1 and type = 'tool'
               order by time_updated desc limit 8";
    let mut stmt = conn.prepare(sql).ok()?;
    let rows = stmt.query_map([session], |r| r.get::<_, String>(0)).ok()?;
    let mut fallback: Option<String> = None;
    for data in rows.flatten() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&data) else {
            continue;
        };
        let name = v.get("name").and_then(|n| n.as_str()).unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let state = v.get("state");
        let status = state
            .and_then(|s| s.get("status"))
            .and_then(|s| s.as_str())
            .unwrap_or("");
        let target = tool_target(name, state.and_then(|s| s.get("input")));
        let verb = match name {
            "shell" | "bash" => "执行命令",
            "read" => "读取文件",
            "write" => "写文件",
            "edit" | "patch" => "修改文件",
            "grep" | "glob" | "find" => "搜索代码",
            "webfetch" | "websearch" => "查资料",
            _ => "调用工具",
        };
        let label = if target.is_empty() {
            format!("正在{verb}")
        } else {
            format!("正在{verb} {target}")
        };
        // 没有正在跑的工具时退回最近一次调用：AI 在两次工具之间思考时
        // 也是这个空档，不该让实施状态退回干巴巴的「已处理X分」。
        if status == "completed" || status == "error" {
            if fallback.is_none() {
                fallback = Some(label);
            }
            continue;
        }
        return Some(label);
    }
    fallback
}

/// 从工具入参里抠一个短目标：命令取首行，文件取文件名。
fn tool_target(name: &str, input: Option<&serde_json::Value>) -> String {
    let Some(i) = input else {
        return String::new();
    };
    let raw = match name {
        "shell" | "bash" => i.get("command").and_then(|v| v.as_str()).unwrap_or(""),
        _ => i
            .get("filePath")
            .and_then(|v| v.as_str())
            .or_else(|| i.get("path").and_then(|v| v.as_str()))
            .or_else(|| i.get("pattern").and_then(|v| v.as_str()))
            .unwrap_or(""),
    };
    let line = raw
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.is_empty() {
        return String::new();
    }
    if name == "shell" || name == "bash" {
        // `cd D:\长路径; cargo ...` 只留首段；cd 再缩到目录名，
        // 免得路径在屏幕上从中间折断。
        let first = line.split(';').next().unwrap_or(line).trim();
        let short = if let Some(rest) = first.strip_prefix("cd ") {
            let dir = rest.trim().trim_matches('"');
            format!("cd {}", dir.rsplit(|c| c == '/' || c == '\\').next().unwrap_or(dir))
        } else {
            first.to_string()
        };
        short.chars().take(24).collect()
    } else {
        line.rsplit(|c| c == '/' || c == '\\')
            .next()
            .unwrap_or(line)
            .chars()
            .take(18)
            .collect()
    }
}

/// 会话最后一次助手正文：完成页的总结，口径跟 WorkBuddy 一样取最后一句回复。
pub fn last_assistant_text(conn: &rusqlite::Connection, session: &str) -> Option<String> {
    let sql = "select p.data from session_part p
               join session_message m on m.id = p.message_id
               where p.session_id = ?1 and p.type = 'text' and m.type = 'assistant'
               order by p.time_updated desc limit 12";
    let mut stmt = conn.prepare(sql).ok()?;
    let rows = stmt.query_map([session], |r| r.get::<_, String>(0)).ok()?;
    for data in rows.flatten() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&data) else {
            continue;
        };
        let text = v.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
        if !text.is_empty() {
            return Some(text.to_string());
        }
    }
    None
}

/// 库文件最近 `secs` 秒内被改过：说明 opencode 正在用（CLI 或桌面端任意一端）。
/// 进程名在 CLI / 桌面端 / 通过 node 启动三种形态下都不一样，读文件时间最稳。
pub fn recently_active(secs: i64) -> bool {
    let Some(path) = db_path() else {
        return false;
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    let elapsed = SystemTime::now()
        .duration_since(mtime)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    elapsed <= secs
}

/// 把一条会话判成屏幕状态。纯函数，单测直接喂数据。
///
/// 优先级：等你点权限 / 等你回答 > 正在跑 > 已结束。
/// `at` 是当前秒级时间，`grace` 是「结束后还愿意当成刚完成」的秒数。
pub fn classify(
    session: &OcSession,
    permissions: &[OcPermission],
    question: Option<&str>,
    at: i64,
    grace: i64,
) -> Option<(Status, String)> {
    if session.id.is_empty() {
        return None;
    }
    // 权限请求优先于陈旧判定：权限挂着就是等人出手，哪怕会话本身几分钟没写库。
    // 之前先按 grace 丢掉旧会话，再查权限，结果权限没弹提示——用户以为程序没反应。
    // 权限挂在 project 上；空 project_id 的请求视为对所有会话生效。
    if let Some(p) = permissions.iter().find(|p| {
        p.project_id.is_empty() || session.project_id.is_empty() || p.project_id == session.project_id
    }) {
        let what = if p.resource.is_empty() {
            p.action.clone()
        } else {
            format!("{} {}", p.action, p.resource)
        };
        let detail = format!("等待权限：{}", what.trim());
        return Some((Status::Waiting, detail));
    }
    // 提问同样优先于陈旧判定：人不在电脑前，题目能挂很久，这期间更该一直提示。
    if let Some(q) = question.map(str::trim).filter(|q| !q.is_empty()) {
        return Some((Status::Waiting, q.to_string()));
    }
    let updated = ms_to_secs(session.updated_at);
    if updated > 0 && at - updated > grace {
        return None;
    }
    let busy = ms_to_secs(session.busy_at);
    let idle = ms_to_secs(session.idle_at);
    if busy > 0 && busy > idle {
        let detail = if busy <= at {
            format!("已处理{}", compact_span(at - busy))
        } else {
            String::new()
        };
        return Some((Status::Working, detail));
    }
    if idle > 0 {
        let status = match session.outcome.as_str() {
            "failed" => Status::Error,
            "cancelled" | "canceled" => Status::Interrupted,
            _ => Status::Done,
        };
        let detail = if busy > 0 && idle >= busy {
            format!("共用时{}", compact_span(idle - busy))
        } else {
            String::new()
        };
        return Some((status, detail));
    }
    None
}

fn ms_to_secs(ms: i64) -> i64 {
    if ms > 1_000_000_000_000 {
        ms / 1000
    } else {
        ms
    }
}

/// `1180 秒` → `3分`，`1 时 12 分` 也照实说。屏幕上这一行只要一个量级感。
fn compact_span(secs: i64) -> String {
    let secs = secs.max(0);
    let mins = secs / 60;
    if mins >= 60 {
        format!("{}时{}分", mins / 60, mins % 60)
    } else if mins > 0 {
        format!("{mins}分")
    } else {
        format!("{secs}秒")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 真实库里的毫秒时间戳在 1.7e12 量级；测试也用这个量级，
    /// 才能走到 ms_to_secs 的「毫秒」分支而不是被当成秒。
    const T0: i64 = 1_700_000_000;

    fn session(busy: i64, idle: i64, updated: i64) -> OcSession {
        OcSession {
            id: "ses_test".into(),
            project_id: "prj_1".into(),
            title: "整理资料".into(),
            directory: "D:/work".into(),
            busy_at: (T0 + busy) * 1000,
            idle_at: (T0 + idle) * 1000,
            outcome: "succeeded".into(),
            updated_at: (T0 + updated) * 1000,
            tokens: 0,
            ctx_used: 0,
            ctx_size: None,
        }
    }

    #[test]
    fn busy_after_idle_reads_as_working() {
        let s = session(1000, 900, 1000);
        let (status, detail) = classify(&s, &[], None, T0 + 1180, 3600).unwrap();
        assert_eq!(status, Status::Working);
        assert_eq!(detail, "已处理3分");
    }

    #[test]
    fn idle_after_busy_reads_as_done_with_elapsed() {
        let s = session(1000, 1180, 1180);
        let (status, detail) = classify(&s, &[], None, T0 + 1200, 3600).unwrap();
        assert_eq!(status, Status::Done);
        assert_eq!(detail, "共用时3分");
    }

    #[test]
    fn failed_outcome_is_not_a_clean_done() {
        let mut s = session(1000, 1180, 1180);
        s.outcome = "failed".into();
        assert_eq!(classify(&s, &[], None, T0 + 1200, 3600).unwrap().0, Status::Error);
    }

    #[test]
    fn pending_permission_outranks_running() {
        let s = session(1000, 900, 1000);
        let p = vec![OcPermission {
            project_id: "prj_1".into(),
            action: "bash".into(),
            resource: "rm -rf build".into(),
        }];
        let (status, detail) = classify(&s, &p, None, T0 + 1180, 3600).unwrap();
        assert_eq!(status, Status::Waiting);
        assert!(detail.contains("rm -rf build"), "{detail}");
    }

    /// opencode 弹选择题时卡片要变成「等你确认」，不能继续写「正在调用工具」。
    #[test]
    fn pending_question_reads_as_waiting() {
        let q = |status: &str, completed: bool| {
            format!(
                r#"{{"type":"tool","name":"question","state":{{"status":"{status}","input":{{"questions":[{{"question":"改元器件位置会让布线失效，你希望我怎么执行？","header":"执行方式"}}]}},"time":{{"created":1,"completed":{}}}}}}}"#,
                if completed { "2" } else { "null" }
            )
        };
        // 挂在半空：status 还是 running、没有 completed 时间。
        let c = activity_db();
        put_tool(&c, &q("running", false), 100);
        let ask = pending_question(&c, "s1");
        assert!(ask.as_deref().unwrap_or("").contains("布线失效"), "{ask:?}");

        // 答完之后 opencode 会写 completed + metadata.answers，就不再是等待。
        let c = activity_db();
        put_tool(&c, &q("completed", true), 100);
        assert_eq!(pending_question(&c, "s1"), None);

        // 判定层：题目挂着时状态是 Waiting，正文直接是题干（版面另有「请回到电脑确认」）。
        let s = session(1000, 900, 1000);
        let (status, detail) =
            classify(&s, &[], Some("改元器件位置会让布线失效"), T0 + 1180, 3600).unwrap();
        assert_eq!(status, Status::Waiting);
        assert_eq!(detail, "改元器件位置会让布线失效");
    }

    #[test]
    fn cli_path_resolves_to_a_real_executable() {        // 守护进程的 PATH 里没有 npm 全局目录，这里必须能探到实体文件。
        // 找不到任何候选时 cli_path 会退回字面量 "opencode"——CI 和干净机器就是这种
        // 情况，此时跳过而不是报失败，否则发版流水线永远红。
        let p = cli_path();
        if p == PathBuf::from("opencode") {
            eprintln!("skip: 本机没有安装 opencode CLI");
            return;
        }
        assert!(p.is_file(), "opencode CLI 应解析到实体文件：{}", p.display());
    }

    #[test]
    fn token_sum_ignores_negative_parts() {
        assert_eq!(sum_tokens(&[100, 20, 0, 3000, -5]), 3120);
    }

    fn activity_db() -> rusqlite::Connection {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "create table session_part (session_id text, message_id text, type text, \
             ordinal int, time_updated int, data text);
             create table session_message (id text, type text);",
        )
        .unwrap();
        c
    }

    fn put_tool(c: &rusqlite::Connection, data: &str, updated: i64) {
        c.execute(
            "insert into session_part (session_id, message_id, type, ordinal, time_updated, data)
             values ('s1','m1','tool',0,?1,?2)",
            rusqlite::params![updated, data],
        )
        .unwrap();
    }

    #[test]
    fn last_activity_prefers_running_tool_and_falls_back_to_recent() {
        let c = activity_db();
        put_tool(&c, r#"{"name":"write","state":{"status":"completed","input":{"filePath":"D:/a/main.rs"}}}"#, 100);
        assert_eq!(last_activity(&c, "s1").as_deref(), Some("正在写文件 main.rs"));
        put_tool(&c, r#"{"name":"shell","state":{"status":"running","input":{"command":"cargo build --release"}}}"#, 200);
        assert_eq!(last_activity(&c, "s1").as_deref(), Some("正在执行命令 cargo build --release"));
    }

    fn catalog_db(key: &str, ctx: u64) -> rusqlite::Connection {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("create table kv (key text primary key, value text);").unwrap();
        let body = serde_json::json!({
            "opencode": {"models": {"m1": {"limit": {"context": ctx}}}}
        });
        let envelope = serde_json::json!({"body": body.to_string()});
        c.execute(
            "insert into kv (key,value) values (?1,?2)",
            rusqlite::params![key, envelope.to_string()],
        ).unwrap();
        c
    }

    #[test]
    fn context_limits_reads_v4_catalog() {
        let c = catalog_db("models-dev:v4:catalog", 4_194_304);
        let limits = context_limits(&c);
        assert_eq!(limits.get("m1"), Some(&4_194_304));
        assert_eq!(limits.get("opencode/m1"), Some(&4_194_304));
    }

    #[test]
    fn context_limits_falls_back_to_v3_for_old_databases() {
        let c = catalog_db("models-dev:v3:catalog", 1_048_576);
        assert_eq!(context_limits(&c).get("m1"), Some(&1_048_576));
        // 两个键都在时 v4 优先。
        let body = serde_json::json!({
            "opencode": {"models": {"m1": {"limit": {"context": 4_194_304}}}}
        });
        c.execute(
            "insert into kv (key,value) values ('models-dev:v4:catalog',?1)",
            [serde_json::json!({"body": body.to_string()}).to_string()],
        ).unwrap();
        assert_eq!(context_limits(&c).get("m1"), Some(&4_194_304));
    }

    #[test]
    fn context_used_matches_tui_footprint() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "create table session_message (session_id text, type text, time_updated int, data text);",
        )
        .unwrap();
        // 还在流式输出、没落 token 统计的消息要跳过，取最近一条有数的。
        c.execute("insert into session_message values ('s1','assistant',200,'{\"time\":{}}')", []).unwrap();
        c.execute(
            "insert into session_message values ('s1','assistant',100,?1)",
            [r#"{"tokens":{"input":4347,"output":266,"reasoning":902,"cache":{"read":264192,"write":0}}}"#],
        ).unwrap();
        // input + output + reasoning + cache.read + cache.write
        assert_eq!(context_used(&c, "s1"), 4347 + 266 + 902 + 264192);
    }

    #[test]
    fn last_assistant_text_skips_user_message() {
        let c = activity_db();
        c.execute("insert into session_message (id,type) values ('m1','user'),('m2','assistant')", []).unwrap();
        c.execute(
            "insert into session_part (session_id,message_id,type,ordinal,time_updated,data)
             values ('s1','m1','text',0,100,?1),('s1','m2','text',0,200,?2)",
            rusqlite::params![r#"{"text":"我的问题"}"#, r#"{"text":"这是最后的总结。"}"#],
        )
        .unwrap();
        assert_eq!(last_assistant_text(&c, "s1").as_deref(), Some("这是最后的总结。"));
    }


    #[test]
    fn pending_permission_survives_stale_session() {
        let mut s = session(1000, 1180, 1000);
        s.updated_at = (T0) * 1000; // 很久没写库，但权限还挂着
        let p = vec![OcPermission {
            project_id: "prj_1".into(),
            action: "bash".into(),
            resource: "rm -rf build".into(),
        }];
        let (status, detail) = classify(&s, &p, None, T0 + 7200, 3600).unwrap();
        assert_eq!(status, Status::Waiting);
        assert!(detail.contains("rm -rf build"), "{detail}");
    }

    #[test]
    fn old_sessions_fall_out_of_the_window() {
        let s = session(1000, 1180, 1180);
        assert!(classify(&s, &[], None, T0 + 1180 + 7200, 3600).is_none());
    }
}
