//! 跟随 DeepSeek Harness（DSH）。
//!
//! 和 opencode 一样，DSH 的状态是**明写在本地文件里的**，不用读界面：
//! `~/.dsh/storages/session_projcache/sessions/<会话 id>.json` 是每个会话的
//! 投影缓存（DSH 自己每来一条事件就重写一次），里面有这一轮是否还在跑、
//! 第几步、手里有没有在飞的工具调用、上下文用量、最近一句总结。
//!
//! 之所以读这份缓存而不是 `sessions/<工作区>/<会话>/session.v4.jsonl.zstd`：
//! 事件日志是 zstd 压过的追加流，要么带上解压依赖、要么从头扫到尾；
//! 投影缓存是把同一批事件累计出来的**当前值**，7 KB 一个、直接是 JSON，
//! 6 秒拍一次的采样成本可以忽略。
//!
//! 只读，不写 DSH 的任何目录，也不依赖 DSH 是否在运行——它退出后缓存还在，
//! 上一轮的完成态仍能被读到（超过宽限期就不再上屏，见 `classify`）。
use std::path::PathBuf;
use std::time::SystemTime;

use serde_json::Value;

use crate::model::Status;

/// 一个 DSH 会话此刻的处境（只取判定与展示要用的字段）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DshSession {
    pub id: String,
    /// 会话标题（DSH 自动起的那条）；读不到时由首条 prompt 兜底。
    pub title: String,
    /// 本会话的工作目录，标题也没有时当名字用。
    pub cwd: String,
    /// 最近一轮用户输入。标题兜底 + 「在干什么」都用得上。
    pub prompt: String,
    /// 最近一轮的助手正文，只用于完成页的总结。
    pub response: String,
    /// 当前模型，如 `deepseek-flash`。
    pub model: String,
    /// 缓存文件最后写入时刻（秒）。既当心跳，也当「这一轮什么时候结束」。
    pub updated_at: i64,
    /// 这一轮还开着（`approvalState.turnOpen` 与 `turnBoundary` 两个字段任一成立）。
    pub turn_open: bool,
    /// 当前这一步还开着：`sessionStats.openStep`。
    pub step_open: bool,
    /// 这一步已经开了但还没吐第一个 token——等待模型响应，不是工具卡住。
    pub awaiting_first_token: bool,
    /// 在飞的工具调用数量：`sessionStats.pendingCalls`。
    pub pending_calls: usize,
    /// 还没回答的用户提问：这一轮在等你出手（后台提问、需要拍板的选择）。
    pub questions: usize,
    /// 本会话累计跑过几轮。0 表示没开始过，这种会话不上屏。
    pub turns: u64,
    /// 这一轮的开始时刻（秒）：取 `sessionListMetadata.lastPromptAt`，0 表示读不到。
    pub turn_start: i64,
    /// 当前上下文占用（DSH 的 `contextPressure.surfaceTokens`）。
    pub ctx_used: Option<u32>,
    /// 模型窗口大小（`contextPressure.contextWindow`），算百分比用。
    pub ctx_size: Option<u32>,
    /// 整场累计 token（四项相加），只用于统计，不进设备左下角。
    pub tokens: u32,
    /// 这一轮是否以失败收尾。
    pub failed: bool,
    /// 收尾原因原文（DSH 没给就为空），用来区分「完成」与「被打断」。
    pub ending: String,
}

/// DSH 的数据根目录：优先认 `DSH_HOME`（多套安装时可以另指一处），
/// 否则退回 `%USERPROFILE%\.dsh`。
pub fn home() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("DSH_HOME") {
        let dir = dir.trim();
        if !dir.is_empty() {
            let p = PathBuf::from(dir);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()?;
    let p = PathBuf::from(home).join(".dsh");
    p.is_dir().then_some(p)
}

/// 会话投影缓存的目录。DSH 没装过时返回 None。
pub fn sessions_dir() -> Option<PathBuf> {
    let dir = home()?.join("storages").join("session_projcache").join("sessions");
    dir.is_dir().then_some(dir)
}

/// 读一条 `rows`：`rows.<name>.val`。缺这一行或结构不对就返回 None。
fn row<'a>(rows: &'a Value, name: &str) -> Option<&'a Value> {
    rows.get(name)?.get("val")
}

fn num(v: Option<&Value>, key: &str) -> u64 {
    v.and_then(|v| v.get(key))
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
}

fn s<'a>(v: Option<&'a Value>, key: &str) -> &'a str {
    v.and_then(|v| v.get(key))
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

/// 毫秒时间戳 → 秒。DSH 全部用毫秒，屏幕上的判定用秒。
fn ms_to_secs(ms: u64) -> i64 {
    if ms > 1_000_000_000_000 {
        (ms / 1000) as i64
    } else {
        ms as i64
    }
}

/// 解析一份投影缓存。`updated_at` 由调用方从文件时间补，
/// 这样「解析」与「文件系统」两件事各自可测。
pub fn parse_session(id: &str, raw: &str) -> Option<DshSession> {
    let root: Value = serde_json::from_str(raw).ok()?;
    let rows = root.get("record")?.get("rows")?;

    let turn = row(rows, "turnBoundary");
    let approval = row(rows, "approvalState");
    let stats = row(rows, "sessionStats");
    let outline = row(rows, "turnOutline");
    let ctx = row(rows, "contextPressure");
    let tokens = row(rows, "tokenUsage");
    let meta = row(rows, "sessionListMetadata");
    let model = row(rows, "modelSelection");
    let questions = row(rows, "userQuestions");

    let open_turn_seq = turn
        .and_then(|t| t.get("openTurnStartSeq"))
        .map(|v| !v.is_null())
        .unwrap_or(false);
    let turn_open = approval
        .and_then(|a| a.get("turnOpen"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || open_turn_seq;

    let open_step = stats.and_then(|s| s.get("openStep"));
    let step_open = open_step.map(|v| !v.is_null()).unwrap_or(false);
    let step_start = ms_to_secs(num(open_step, "startTime"));
    let awaiting_first_token = step_open && open_step.is_some_and(|v| v.get("firstTokenTime").is_none_or(|t| t.is_null()));
    let pending_calls = stats
        .and_then(|s| s.get("pendingCalls"))
        .and_then(|v| v.as_object())
        .map(|m| m.len())
        .unwrap_or(0);
    let turns = num(stats, "turns");
    // openStep 里也带本轮步号，但 `turns` 才是「有没有跑过」的判据。

    let active_questions = questions
        .and_then(|q| q.get("questions"))
        .and_then(|q| q.get("active"))
        .and_then(|a| a.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    let totals = tokens.and_then(|t| t.get("totals"));
    let tokens_sum = ["uncachedInputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens"]
        .iter()
        .map(|k| num(totals, k))
        .sum::<u64>()
        .min(u32::MAX as u64) as u32;

    let ctx_used = ctx
        .and_then(|c| c.get("surfaceTokens"))
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    let ctx_size = ctx
        .and_then(|c| c.get("contextWindow"))
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok());

    let turns_list = outline
        .and_then(|o| o.get("turns"))
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();
    let last_turn = turns_list.last();
    let prompt = last_turn
        .map(|t| s(Some(t), "prompt").to_string())
        .unwrap_or_default();
    let response = last_turn
        .map(|t| s(Some(t), "response").to_string())
        .unwrap_or_default();

    // 这一轮的开始：`lastPromptAt` 就是最后一次用户提问的时刻，也就是本轮起点。
    // 读不到时退回当前 step 的开始时刻——比「什么都不知道」强一点。
    let turn_start = {
        let at = ms_to_secs(num(meta, "lastPromptAt"));
        if at > 0 {
            at
        } else {
            step_start
        }
    };

    // 失败有两种写法：目标轮里记了 `failure`，或续跑那次标了 `failedAttempt`。
    let goal_failed = row(rows, "goal")
        .and_then(|g| g.get("failure"))
        .is_some_and(|v| !v.is_null());
    let failed = goal_failed
        || row(rows, "conversationContinuation")
            .and_then(|c| c.get("failedAttempt"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let ending = row(rows, "conversationContinuation")
        .and_then(|c| c.get("ending"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let title = {
        let t = row(rows, "title").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !t.is_empty() {
            t
        } else {
            // 没有标题（刚建会话、DSH 还没起名）就用首行提问当名字，
            // 和 opencode 用 title 的做法一致，屏幕上总得有个东西看。
            prompt
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.chars().take(24).collect())
                .unwrap_or_default()
        }
    };

    Some(DshSession {
        id: id.to_string(),
        title,
        cwd: row(rows, "workingDirectory")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        prompt,
        response,
        model: s(model.and_then(|m| m.get("lastUsed")), "model").to_string(),
        updated_at: 0,
        turn_open,
        step_open,
        awaiting_first_token,
        pending_calls,
        questions: active_questions,
        turns,
        turn_start,
        ctx_used,
        ctx_size,
        tokens: tokens_sum,
        failed,
        ending,
    })
}

/// 最近 `window_secs` 秒内还在写的会话，最新的排在前面。
///
/// 一次读整个目录：一个会话一个文件，正常用户也就几十个，
/// 比按工作区目录一层层翻 `session.v4.jsonl.zstd` 简单得多。
pub fn recent_sessions(at: i64, window_secs: i64) -> Vec<DshSession> {
    let Some(dir) = sessions_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let updated = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if updated > 0 && at.saturating_sub(updated) > window_secs {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        // 只读会话前缀：`session_projcache` 里可能混进别的形态的 json。
        if !stem.starts_with("session-") {
            continue;
        }
        if let Some(mut s) = parse_session(stem, &raw) {
            s.updated_at = updated;
            out.push(s);
        }
    }
    out.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
    out
}

/// 这一轮最后是怎么收的：DSH 把原因写在 `conversationContinuation.ending` 里，
/// 取值见过 `aborted` 一类；没写就按正常完成算。字符串按关键词认，
/// 不硬编码枚举——版本升级多一种写法时不至于全判成「完成」。
fn ended_as_interrupt(ending: &str) -> bool {
    let e = ending.to_ascii_lowercase();
    ["abort", "cancel", "interrupt", "stop"]
        .iter()
        .any(|k| e.contains(k))
}

/// 这一轮有没有出错收尾：`ending` 里写了 error/fail 也算。
fn ended_as_error(s: &DshSession) -> bool {
    if s.failed {
        return true;
    }
    let e = s.ending.to_ascii_lowercase();
    e.contains("error") || e.contains("fail")
}

/// 「这一轮开着但既没有开着的 step、也没有在飞的工具」时，
/// 缓存还新鲜就认为它正在两步之间思考；超过这个秒数就当它没收到尾。
const TURN_FRESH_SECS: i64 = 120;

/// 把一条会话判成屏幕状态。纯函数，单测直接喂数据。
///
/// 优先级：在等你出手 > 正在跑 > 已结束。`grace` 是「结束后还愿意当成刚完成」
/// 的秒数，和豆包/opencode 共用同一套退场规则。
///
/// 这里刻意不把「这一轮开着」直接当成「正在工作」：DSH 被强杀、崩溃、
/// 或者在两步之间没等到下一条事件时，缓存里那一轮会一直开着。只有真的
/// 读到一个开着的 step、在飞的工具调用，或者缓存几十秒内还在写，
/// 才敢说它在干活；否则老实标成「状态待确认」，别替它撒谎。
pub fn classify(s: &DshSession, at: i64, grace: i64) -> Option<(Status, String)> {
    if s.id.is_empty() {
        return None;
    }
    let fresh = at.saturating_sub(s.updated_at);
    // 还没跑过任何一轮的空会话不占屏。
    if s.turns == 0 && !s.turn_open {
        return None;
    }
    // 后台提问优先于一切：球在用户这边，哪怕缓存几分钟没动。
    if s.questions > 0 {
        return Some((Status::Waiting, "等待你的回答".into()));
    }
    let running = s.step_open || s.pending_calls > 0;
    if s.turn_open {
        if running || fresh <= TURN_FRESH_SECS {
            let detail = if s.turn_start > 0 && s.turn_start <= at {
                format!("已处理{}", compact_span(at - s.turn_start))
            } else {
                String::new()
            };
            return Some((Status::Working, detail));
        }
        return Some((Status::Unknown, "上一轮没有收尾".into()));
    }
    if fresh > grace {
        return None;
    }
    let status = if ended_as_error(s) {
        Status::Error
    } else if ended_as_interrupt(&s.ending) {
        Status::Interrupted
    } else {
        Status::Done
    };
    // 结束时刻取缓存最后一次写入：DSH 收尾时会写一条事件，差不了几秒。
    let detail = if s.turn_start > 0 && s.updated_at > s.turn_start {
        format!("共用时{}", compact_span(s.updated_at - s.turn_start))
    } else {
        String::new()
    };
    Some((status, detail))
}

/// 这一轮在干什么：把 DSH 那三个布尔信号翻成一句中文短句。
/// 读不到具体工具名（缓存里只有调用 id），所以只说到「哪一类动作」。
pub fn activity(s: &DshSession) -> Option<String> {
    if s.pending_calls > 1 {
        return Some(format!("正在执行 {} 个工具", s.pending_calls));
    }
    if s.pending_calls == 1 {
        return Some("正在执行工具".into());
    }
    if s.step_open {
        return Some(if s.awaiting_first_token {
            "等待模型响应".into()
        } else {
            "生成回复中".into()
        });
    }
    None
}

/// 完成页的总结：最近一轮的助手正文。
pub fn last_assistant_text(s: &DshSession) -> Option<String> {
    let t = s.response.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// 缓存文件最近 `secs` 秒内被写过：DSH 在跑（任何一端）时它会一直跟着写。
///
/// 进程名在不同形态下不一样（桌面端 `DeepSeek Harness.exe`、Web/CLI 是 node
/// 起的 `dsh`），所以进程判定由调用方做，这里只兜底文件时间。
pub fn recently_active(secs: i64) -> bool {
    let Some(dir) = sessions_dir() else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return false;
    };
    let now = SystemTime::now();
    entries.flatten().any(|e| {
        e.metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .map(|d| d.as_secs() as i64 <= secs)
            .unwrap_or(false)
    })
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

    /// 真实缓存里的毫秒时间戳在 1.7e12 量级，测试也用这个量级，
    /// 才能走到 ms_to_secs 的「毫秒」分支。
    const T0: i64 = 1_700_000_000;

    /// 按真实缓存的形状拼一份：`record.rows.<name>.val`。
    /// 只写测试关心的行，其余留空——解析必须扛得住缺行。
    fn cache(turn_open: bool, open_step: bool, pending: usize, turns: u64, prompt_at: i64) -> String {
        use serde_json::json;
        let step = if open_step {
            json!({"turn": 1, "step": 3, "startTime": 1_700_000_500_000u64, "firstTokenTime": null})
        } else {
            Value::Null
        };
        let mut calls = serde_json::Map::new();
        for i in 0..pending {
            calls.insert(format!("call_{i}"), json!(1_700_000_500_000u64));
        }
        json!({
            "version": 7,
            "record": {
                "identity": {"cwd": "D:\\work"},
                "rows": {
                    "turnBoundary": {"ver": 2, "seq": 9, "val": {
                        "openTurnStartSeq": if turn_open { json!(4) } else { Value::Null },
                        "lastStepStartSeq": 8,
                        "lastStepBoundary": {"kind": "start", "seq": 8},
                        "lastTurn": 1
                    }},
                    "approvalState": {"ver": 1, "seq": 9, "val": {"policy": "ask", "turnOpen": turn_open}},
                    "sessionStats": {"ver": 1, "seq": 9, "val": {
                        "turns": turns, "steps": 3, "openStep": step, "pendingCalls": calls
                    }},
                    "sessionListMetadata": {"ver": 1, "seq": 9, "val": {"blank": false, "lastPromptAt": prompt_at}},
                    "contextPressure": {"ver": 5, "seq": 9, "val": {
                        "surfaceTokens": 30124, "contextWindow": 1048576
                    }},
                    "tokenUsage": {"ver": 2, "seq": 9, "val": {"totals": {
                        "uncachedInputTokens": 100, "outputTokens": 20,
                        "cacheReadTokens": 3000, "cacheWriteTokens": 0
                    }}},
                    "turnOutline": {"ver": 2, "seq": 9, "val": {"turns": [
                        {"turn": 1, "seq": 4, "prompt": "整理资料", "response": ""}
                    ], "draft": ""}},
                    "title": {"ver": 1, "seq": 9, "val": "适配 DSH"},
                    "modelSelection": {"ver": 3, "seq": 9, "val": {
                        "lastUsed": {"provider": "deepseek-account", "model": "deepseek-flash"}
                    }},
                    "workingDirectory": {"ver": 1, "seq": 9, "val": "D:\\repositories\\ai-desktop-pet"}
                }
            }
        })
        .to_string()
    }

    fn session(turn_open: bool, open_step: bool, pending: usize, turns: u64, prompt: i64) -> DshSession {
        let mut s = parse_session("session-x", &cache(turn_open, open_step, pending, turns, prompt))
            .expect("缓存应当解析成功");
        s.updated_at = T0 + 1000;
        s
    }

    #[test]
    fn open_step_reads_as_working_with_elapsed() {
        let s = session(true, true, 0, 1, (T0 + 820) * 1000);
        let (status, detail) = classify(&s, T0 + 1000, 3600).unwrap();
        assert_eq!(status, Status::Working);
        assert_eq!(detail, "已处理3分");
        assert_eq!(activity(&s).as_deref(), Some("等待模型响应"));
    }

    #[test]
    fn pending_tool_call_reads_as_working() {
        let s = session(true, false, 2, 1, (T0 + 900) * 1000);
        let (status, _) = classify(&s, T0 + 1000, 3600).unwrap();
        assert_eq!(status, Status::Working);
        assert_eq!(activity(&s).as_deref(), Some("正在执行 2 个工具"));
    }

    /// 最要紧的一条：DSH 崩了 / 被强杀时，缓存里那一轮会一直开着。
    /// 只要没有活信号、缓存也不再写，就不能继续声称「正在工作」。
    #[test]
    fn stuck_open_turn_is_not_reported_as_working() {
        let mut s = session(true, false, 0, 1, (T0 - 600) * 1000);
        s.updated_at = T0 - TURN_FRESH_SECS - 60;
        let (status, detail) = classify(&s, T0, 3600).unwrap();
        assert_eq!(status, Status::Unknown);
        assert_eq!(detail, "上一轮没有收尾");
    }

    #[test]
    fn closed_turn_reads_as_done_with_shared_time() {
        let mut s = session(false, false, 0, 1, (T0 + 700) * 1000);
        s.updated_at = T0 + 1000;
        let (status, detail) = classify(&s, T0 + 1000, 3600).unwrap();
        assert_eq!(status, Status::Done);
        assert_eq!(detail, "共用时5分");
    }

    #[test]
    fn aborted_ending_is_not_a_clean_done() {
        let mut s = session(false, false, 0, 1, (T0 + 700) * 1000);
        s.updated_at = T0 + 1000;
        s.ending = "aborted".into();
        assert_eq!(classify(&s, T0 + 1000, 3600).unwrap().0, Status::Interrupted);
        s.ending = "failed".into();
        assert_eq!(classify(&s, T0 + 1000, 3600).unwrap().0, Status::Error);
    }

    #[test]
    fn active_question_outranks_running() {
        let mut s = session(true, true, 0, 1, (T0 + 900) * 1000);
        s.questions = 1;
        let (status, detail) = classify(&s, T0 + 1000, 3600).unwrap();
        assert_eq!(status, Status::Waiting);
        assert_eq!(detail, "等待你的回答");
    }

    #[test]
    fn old_sessions_fall_out_of_the_window() {
        let mut s = session(false, false, 0, 1, (T0 - 7200) * 1000);
        s.updated_at = T0 - 7200;
        assert!(classify(&s, T0, 3600).is_none());
    }

    #[test]
    fn empty_session_never_takes_the_screen() {
        let s = session(false, false, 0, 0, 0);
        assert!(classify(&s, T0 + 1000, 3600).is_none());
    }

    #[test]
    fn context_and_tokens_come_from_the_cache() {
        let s = session(true, true, 0, 1, (T0 + 820) * 1000);
        assert_eq!(s.ctx_used, Some(30_124));
        assert_eq!(s.ctx_size, Some(1_048_576));
        assert_eq!(s.tokens, 3120);
        assert_eq!(s.title, "适配 DSH");
        assert_eq!(s.model, "deepseek-flash");
    }

    /// 缓存格式变了一行也别整条丢掉：缺行时判定应当退化成「读不到」。
    #[test]
    fn malformed_cache_is_skipped_not_panicking() {
        assert!(parse_session("session-x", "not json").is_none());
        assert!(parse_session("session-x", r#"{"record":{"rows":{}}}"#).is_some());
    }
}
