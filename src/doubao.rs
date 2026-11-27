//! 豆包工作（DoubaoWork）数据源适配。
//!
//! 豆包把会话数据放在加密的 SQLite 里（`messages.db` 有 `db-newkey-mark`，
//! 文件头不是 `SQLite format 3`），日志只有底层 SDK 调用与遥测事件，没有正文。
//! 所以**不碰数据库**：状态从界面读（UIA 节点数是否持续增长），进度文案也从
//! 界面读（每轮回答头部的 `已处理 4 分 27 秒`）。外部脚本想精确指定时，
//! 走 Web 后台或 `doubao push` 写本地 inbox 文件，守护每轮扫描读进来。
//!
//! 窗口标题只作兜底校验：`整理阅读笔记… - 豆包工作` 说明会话还活着；
//! 标题消失时不猜"完成"，只把活动标记为陈旧，由 stale 规则处理。
//! 这样绝不会把"窗口最小化"误判成"任务结束"。

use crate::model::{Event, ProgressSource, Status};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 一条外部推送的豆包状态。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Push {
    /// 会话标识，稳定即可（可以是会话 id、标题或脚本自定义 key）。
    /// 会做 ASCII 化处理后当 task_id。
    pub session: String,
    /// working / waiting / done / error / stopped / interrupted / unknown。
    pub status: String,
    /// 屏上显示的标题。省略时用 session。
    #[serde(default)]
    pub title: String,
    /// 递增序号。省略时用当前 Unix 毫秒，通常够用。
    #[serde(default)]
    pub seq: u64,
}

/// inbox 文件：一批待处理推送 + 收件时间戳。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Inbox {
    #[serde(default)]
    pub pushes: Vec<Push>,
    /// 最后一次成功处理的 seq，避免守护重启后重放旧推送。
    #[serde(default)]
    pub last_seq: u64,
}

pub fn inbox_path(data_dir: &Path) -> PathBuf {
    data_dir.join("doubao-inbox.json")
}

/// 读 inbox；文件不存在视为空。
pub fn read_inbox(path: &Path) -> Result<Inbox> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("豆包 inbox 格式错误"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Inbox::default()),
        Err(e) => Err(e).context("读豆包 inbox 失败"),
    }
}

/// 追加一条推送。写入用临时文件 + rename，避免守护读到半截 JSON。
pub fn append_push(path: &Path, push: Push) -> Result<u64> {
    let mut inbox = read_inbox(path)?;
    let seq = if push.seq == 0 {
        chrono::Local::now().timestamp_millis() as u64
    } else {
        push.seq
    };
    let mut push = push;
    push.seq = seq;
    inbox.pushes.push(push);
    inbox.pushes.truncate(50); // 防止脚本误循环把文件撑爆
    let bytes = serde_json::to_vec_pretty(&inbox)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(seq)
}

/// 标记已处理的 seq 并清掉队列。
pub fn acknowledge(path: &Path, last_seq: u64) -> Result<()> {
    let mut inbox = read_inbox(path)?;
    inbox.last_seq = inbox.last_seq.max(last_seq);
    inbox.pushes.clear();
    let bytes = serde_json::to_vec_pretty(&inbox)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// 把 session 变成合法的 task_id：`valid_id` 只收 ASCII 字母数字与 -_: .
/// 中文会话名用时间哈希兜底，保证同 session 稳定映射且不同 session 不撞车。
pub fn task_id(session: &str) -> String {
    let mut out: String = session
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_:.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    if out.is_empty() {
        out.push_str("session");
    }
    // 会话名几乎都是中文，逐字换成下划线会让「海报绘制」「整理资料」变成同一个
    // id（都是 `____`），后一条会把前一条顶掉、自动跟随还会被旧任务按 seq 拒掉。
    // 补一个稳定哈希做后缀，同会话始终同一个 id，不同会话不会撞车。
    format!("{out}_{:08x}", hash(session))
}

/// FNV-1a：短字符串上够散、实现只有三行，不用引第三方 crate。
fn hash(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.as_bytes() {
        h ^= u32::from(*b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// 转成统一事件。seq 用推送序号，保证跨重启稳定递增。
pub fn to_event(push: &Push, _at: i64) -> Result<Event> {
    let status = Status::parse(&push.status)
        .with_context(|| format!("豆包推送的状态无法识别：{}", push.status))?;
    let title = if push.title.trim().is_empty() {
        push.session.clone()
    } else {
        push.title.clone()
    };
    if title.trim().is_empty() {
        bail!("豆包推送缺少会话名和标题")
    }
    Ok(Event {
        task_id: task_id(&push.session),
        thread_id: Some(push.session.clone()),
        seq: push.seq.max(1),
        status,
        title,
        // 只推状态，不推"正在干什么"：这正是减少闪烁的关键。
        detail: String::new(),
        progress: None,
        progress_source: ProgressSource::Agent,
        progress_steps: None,
        agent: "豆包工作".into(),
        summary: String::new(),
    })
}

/// 从窗口标题列表里找豆包会话名。只返回标题前缀，去掉 ` - 豆包工作` 后缀。
/// 找不到（窗口最小化到托盘 / 未启动）时返回 None。
pub fn title_session(windows: &[String]) -> Option<String> {
    for w in windows {
        if !w.contains("豆包工作") {
            continue;
        }
        // voice::list_windows() 的格式是 `Chrome_WidgetWin_1 title="xxx - 豆包工作" (...)`。
        // 只取 title= 后的引号内容，别把 class 和坐标也当成会话名。
        let title = w
            .split_once("title=")
            .map(|(_, rest)| rest)
            .unwrap_or(w.as_str());
        let title = title
            .strip_prefix('"')
            .and_then(|s| s.split_once('"').map(|(t, _)| t))
            .unwrap_or(title);
        let name = title.split(" - 豆包工作").next().unwrap_or(title).trim();
        // 窗口标题就是「豆包工作」本身时没有会话名，别把它当成一个会话。
        if !name.is_empty() && name != "豆包工作" {
            return Some(name.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_supported_status_aliases() {
        assert_eq!(Status::parse("working"), Some(Status::Working));
        assert_eq!(Status::parse("COMPLETED"), Some(Status::Done));
        assert_eq!(Status::parse("interrupted"), Some(Status::Interrupted));
        assert_eq!(Status::parse("nonsense"), None);
    }

    #[test]
    fn chinese_session_maps_to_stable_ascii_id() {
        let a = task_id("整理阅读笔记？");
        let b = task_id("整理阅读笔记？");
        assert_eq!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c)));
    }

    #[test]
    fn event_never_carries_detail_or_progress() {
        let p = Push {
            session: "s1".into(),
            status: "working".into(),
            title: "写周报".into(),
            seq: 7,
        };
        let e = to_event(&p, 100).unwrap();
        assert_eq!(e.status, Status::Working);
        assert!(e.detail.is_empty());
        assert!(e.progress.is_none());
        assert_eq!(e.seq, 7);
    }

    #[test]
    fn title_strips_doubao_suffix() {
        let wins = vec![
            r#"Chrome_WidgetWin_1 title="WorkBuddy" (1911, -9) 1938×1098 iconic=false"#.to_string(),
            r#"Chrome_WidgetWin_1 title="整理阅读笔记？ - 豆包工作" (-25600, -25600) 159×27 iconic=true"#.to_string(),
        ];
        assert_eq!(title_session(&wins).as_deref(), Some("整理阅读笔记？"));
        assert_eq!(title_session(&["WorkBuddy".into()]), None);
        // 主窗口标题只有「豆包工作」时，没有会话名可拿。
        assert_eq!(
            title_session(&[r#"Chrome_WidgetWin_1 title="豆包工作" (0, 0) 800×600 iconic=false"#.into()]),
            None
        );
    }

    #[test]
    fn inbox_round_trip_and_ack() {
        let dir = std::env::temp_dir().join(format!("pet-doubao-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = inbox_path(&dir);
        let _ = std::fs::remove_file(&path);
        let seq = append_push(&path, Push {
            session: "s1".into(),
            status: "done".into(),
            title: "完成".into(),
            seq: 0,
        }).unwrap();
        assert!(seq > 0);
        let inbox = read_inbox(&path).unwrap();
        assert_eq!(inbox.pushes.len(), 1);
        acknowledge(&path, seq).unwrap();
        assert!(read_inbox(&path).unwrap().pushes.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 会话名大多是中文，逐字换成下划线会让「海报绘制」「整理资料」撞成同一个
    /// id，后一条顶掉前一条，自动跟随还会被旧任务按 seq 拒掉。
    #[test]
    fn task_id_separates_chinese_sessions() {
        assert_ne!(task_id("海报绘制"), task_id("整理资料"));
        assert_eq!(task_id("海报绘制"), task_id("海报绘制"), "同一会话要稳定");
        assert!(task_id("chat-1").starts_with("chat-1_"));
        for id in [task_id("海报绘制"), task_id("chat-1"), task_id("")] {
            assert!(
                id.chars().all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c)),
                "id 只能含合法字符：{id}"
            );
        }
    }
}
