//! 内嵌 Web 管理后台：只监听 127.0.0.1，不新增进程、不引入 HTTP 框架。
//!
//! 守护进程内 `tokio::spawn(web::serve(...))`，与守护同生共死，复用
//! 单实例锁、无窗口启动和计划任务托管。配置直接写 state.json，
//! 守护每帧读回（见 main.rs 的 disk_settings），改完无需重启。

use crate::doubao::{append_push, inbox_path, Push};
use crate::model::{default_agent_profile, AgentProfile, Settings, Status};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// 后台默认端口。占用时可换；只绑 127.0.0.1，局域网访问不到。
pub const DEFAULT_PORT: u16 = 18765;

/// 一份可提交的配置。字段都可选：只提交要改的部分，其余保持原值。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ConfigPatch {
    pub follow_enabled: Option<bool>,
    pub animation: Option<bool>,
    pub summary_enabled: Option<bool>,
    pub sound_enabled: Option<bool>,
    pub volume: Option<u8>,
    pub fields: Option<Value>,
    pub agents: Option<Value>,
    pub labels: Option<Value>,
    /// 某个 Agent 多久没动作就从同屏撤掉（分钟，0 = 不隐藏）。
    pub agent_hide_minutes: Option<u32>,
    /// 外观页拖拽出来的 Agent 顺序；空 = 按使用权重自动排。
    pub agent_order: Option<Vec<String>>,
}

fn apply_patch(settings: &mut Settings, patch: ConfigPatch) -> Result<()> {
    if let Some(v) = patch.follow_enabled { settings.follow_enabled = v; }
    if let Some(v) = patch.animation { settings.animation = v; }
    if let Some(v) = patch.summary_enabled { settings.summary_enabled = v; }
    if let Some(v) = patch.sound_enabled { settings.sound_enabled = v; }
    if let Some(v) = patch.volume { settings.volume = v.min(100); }
    if let Some(v) = patch.fields {
        settings.fields = serde_json::from_value(v).context("fields 格式错误")?;
    }
    if let Some(v) = patch.agents {
        let map: serde_json::Map<String, Value> = serde_json::from_value(v)
            .context("agents 必须是对象，如 {\"workbuddy\": {\"skin\": \"lens\"}}")?;
        for (key, val) in map {
            let obj: serde_json::Map<String, Value> = serde_json::from_value(val)
                .context("每个 agent 必须是对象")?;
            let mut p: AgentProfile = settings
                .agents
                .get(&key)
                .cloned()
                .unwrap_or_else(|| default_agent_profile(&key));
            if let Some(v) = obj.get("name") { p.name = serde_json::from_value(v.clone())?; }
            if let Some(v) = obj.get("skin") { p.skin = serde_json::from_value(v.clone())?; }
            if let Some(v) = obj.get("enabled") { p.enabled = serde_json::from_value(v.clone())?; }
            p.name = p.name.chars().take(20).collect();
            let skin = crate::sprite::Skin::parse(&p.skin)
                .with_context(|| format!("Agent {key} 的皮肤 {} 不存在", p.skin))?;
            // 造型是有归属的：豆包只有「豆包芽」，六只猫只属于 WorkBuddy。
            // 放进来错的组合，屏幕上就会变成「豆包顶着一只猫」。
            if !skin.fits(&key) {
                let names: Vec<&str> = crate::sprite::Skin::for_agent(&key)
                    .iter()
                    .map(|s| s.name())
                    .collect();
                anyhow::bail!("{} 只能用：{}", key, names.join("、"));
            }
            settings.agents.insert(key, p);
        }
    }
    if let Some(v) = patch.agent_hide_minutes {
        settings.agent_hide_minutes = v.min(180);
    }
    if let Some(v) = patch.agent_order {
        settings.agent_order = v.into_iter()
            .filter(|s| ["workbuddy", "doubao", "opencode", "dsh"].contains(&s.as_str()))
            .collect();
    }
    if let Some(v) = patch.labels {
        let map: serde_json::Map<String, Value> = serde_json::from_value(v)
            .context("labels 必须是对象")?;
        for (key, val) in map {
            if Status::parse(&key).is_none() {
                anyhow::bail!("未知状态文案键 {key}");
            }
            let text: String = serde_json::from_value(val)?;
            settings.labels.insert(key, text.chars().take(20).collect());
        }
    }
    Ok(())
}

/// 造型缩略图缓存。图由守护现画，加新造型时不用另外维护一套截图。
fn skin_cache() -> &'static Mutex<BTreeMap<String, Vec<u8>>> {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Vec<u8>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn fonts() -> Result<&'static crate::raster::Fonts> {
    static FONTS: OnceLock<crate::raster::Fonts> = OnceLock::new();
    if let Some(f) = FONTS.get() {
        return Ok(f);
    }
    let f = crate::raster::Fonts::load()?;
    let _ = FONTS.set(f);
    FONTS.get().context("字体加载失败")
}

/// 造型缩略图：宠物按 5 倍点阵画进画布，再裁成 166×216 的竖图。
///
/// 后台选皮肤时看图比看名字快得多；图现画的好处是永远和代码同步，
/// 改了造型不用记得去更新截图。
fn skin_png(id: &str, status: Option<Status>) -> Result<Vec<u8>> {
    let state = status.unwrap_or(Status::Working);
    // 缓存 key 带状态：同一造型的不同表情各存一份，互不覆盖。
    let key = format!("{id}:{}", state.key());
    if let Some(bytes) = skin_cache().lock().unwrap().get(&key) {
        return Ok(bytes.clone());
    }
    let skin = crate::sprite::Skin::parse(id)
        .with_context(|| format!("没有这个造型：{id}"))?;
    let mut elements = vec![];
    crate::sprite::draw(&mut elements, 8, 6, 5, skin, Some(state), 0);
    let scene = json!({"canvas": {"w": 400, "h": 300}, "elements": elements});
    let pixels = crate::raster::render(&scene, fonts()?);
    let bytes = crate::raster::crop_png(&pixels, 0, 0, 166, 216)?;
    skin_cache().lock().unwrap().insert(key, bytes.clone());
    Ok(bytes)
}

/// 屏幕预览：把设备此刻会显示的那一帧现画成 PNG。
///
/// 直接读 state.json 的 model 走同一套 `layout::draw`，所以后台看到的
/// 就是设备看到的——不用维护第二套渲染，也不会和真实画面跑偏。
/// 不复用缓存：任务状态和设置都可能刚变，宁可多画一帧。
fn screen_png(state_path: &PathBuf) -> Result<Vec<u8>> {
    let store = read_store(state_path)?;
    let model: crate::model::Model = store
        .get("model")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let scene = crate::layout::draw(&model, now, 0);
    crate::raster::to_png(&scene, fonts()?)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 某只 Agent 此刻的状态，供后台「当前 Agent 状态」显示。
///
/// 只读 `state.json` 里缓存的记录，不触发扫描。`age` 是距最新记录的秒数，
/// 前端用它显示「几秒前」。终态超过 10 分钟按空闲算，免得把昨天那条完成
/// 记录挂在今天的「当前状态」里。
/// 最近 30 天的「常用程度」排序：活跃天数（有效使用时间）与任务次数各占 50%。
/// 任务里没有开始/结束时间，只有最后更新时间，所以拿「有任务的自然日数」当
/// 使用时间——连着用十天比一天用十次更常用，这正是权重想表达的。
/// 次数按 task_id 去重，同一任务的多帧状态不会把计数刷高。
pub fn agent_usage_order(model: &crate::model::Model, now: i64) -> Vec<String> {
    use std::collections::{BTreeMap, BTreeSet};
    const SOURCES: [&str; 4] = ["workbuddy", "doubao", "opencode", "dsh"];
    const WINDOW: i64 = 30 * 86400;
    let mut stats: BTreeMap<String, (BTreeSet<i64>, BTreeSet<String>)> = BTreeMap::new();
    for s in SOURCES {
        stats.insert(s.into(), (BTreeSet::new(), BTreeSet::new()));
    }
    for t in &model.tasks {
        if now.saturating_sub(t.updated_at) > WINDOW {
            continue;
        }
        if let Some((days, ids)) = stats.get_mut(&t.source) {
            days.insert(t.updated_at.div_euclid(86400));
            ids.insert(t.event.task_id.clone());
        }
    }
    let max_days = stats.values().fold(1.0_f64, |m, (d, _)| m.max(d.len() as f64));
    let max_ids = stats.values().fold(1.0_f64, |m, (_, i)| m.max(i.len() as f64));
    let mut ranked: Vec<(String, f64)> = stats.into_iter().map(|(s, (d, i))| {
        let score = 0.5 * d.len() as f64 / max_days + 0.5 * i.len() as f64 / max_ids;
        (s, score)
    }).collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| {
            let pos = |s: &str| SOURCES.iter().position(|x| *x == s).unwrap_or(99);
            pos(&a.0).cmp(&pos(&b.0))
        })
    });
    ranked.into_iter().map(|(s, _)| s).collect()
}

/// 默认 Agent 顺序：WorkBuddy 第一，opencode 第二，豆包、DSH 跟后面。
///
/// 用户 2026-12-05 明确要求外观页里 opencode 排第二位。没拖过的用户直接
/// 按这张表排；拖过的按 `agent_order`，以后新增的 Agent 按使用权重补末尾。
const DEFAULT_AGENT_ORDER: [&str; 4] = ["workbuddy", "opencode", "doubao", "dsh"];

/// 用户拖拽过的顺序优先；没拖过就按默认顺序，表外的 Agent 按使用权重补在后面。
fn ordered_sources(settings: &crate::model::Settings, model: &crate::model::Model, now: i64) -> Vec<String> {
    const SOURCES: [&str; 4] = DEFAULT_AGENT_ORDER;
    let mut out: Vec<String> = if settings.agent_order.is_empty() {
        DEFAULT_AGENT_ORDER.iter().map(|s| s.to_string()).collect()
    } else {
        settings.agent_order.iter()
            .filter(|s| SOURCES.contains(&s.as_str())).cloned().collect()
    };
    let mut seen = out.clone();
    for s in agent_usage_order(model, now) {
        if !seen.contains(&s) {
            out.push(s.clone());
            seen.push(s);
        }
    }
    out
}

fn agent_runtime(model: &crate::model::Model, source: &str, now: i64) -> serde_json::Value {
    let idle = || json!({"status":"idle","label":"空闲","title":"","detail":"","age":null,"active":false});
    let Some(t) = model
        .tasks
        .iter()
        .filter(|t| t.source.eq_ignore_ascii_case(source))
        .max_by_key(|t| t.updated_at)
    else {
        return idle();
    };
    let status = t.status();
    let age = (now - t.updated_at).max(0);
    if status.terminal() && age > 600 {
        return idle();
    }
    json!({
        "status": status.key(),
        "label": t.label(),
        "title": t.event.title,
        "detail": t.event.detail,
        "age": age,
        "active": status.active(),
    })
}

struct Request {
    method: String,
    path: String,
    body: String,
}

fn read_request(stream: &mut TcpStream) -> Result<Request> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 { anyhow::bail!("连接提前关闭"); }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = find_subslice(&buf, b"\r\n\r\n") {
            header_end = p + 4;
            break;
        }
        if buf.len() > 1024 * 1024 { anyhow::bail!("请求头过大"); }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().context("无请求行")?;
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let content_len = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while buf.len() < header_end + content_len {
        let n = stream.read(&mut tmp)?;
        if n == 0 { break; }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&buf[header_end..buf.len().min(header_end + content_len)]).to_string();
    Ok(Request { method, path, body })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) -> Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn json_response(stream: &mut TcpStream, status: &str, value: &Value) -> Result<()> {
    respond(stream, status, "application/json; charset=utf-8", serde_json::to_string(value)?.as_bytes())
}

/// 读取 state.json 里整份 Store（用 Value 透传，避免丢未知字段）。
fn read_store(path: &PathBuf) -> Result<Value> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("state.json 格式错误"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e.into()),
    }
}

fn write_store(path: &PathBuf, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let bytes = serde_json::to_vec_pretty(value)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// 卡片预览缓存：直接复用定时推送写出的 `out/card-<id>.png`，旁边放一份
/// meta 记录拉取时刻与是否示例数据。打开页面只读这张图，不再碰上游 API。
struct CardCache {
    png: Vec<u8>,
    fetched_at: i64,
    demo: bool,
}

fn card_cache_paths(data_dir: &PathBuf, id: &str) -> (PathBuf, PathBuf) {
    let out = data_dir.join("out");
    (out.join(format!("card-{id}.png")), out.join(format!("card-{id}.meta.json")))
}

fn read_card_cache(data_dir: &PathBuf, id: &str) -> Option<CardCache> {
    let (png_path, meta_path) = card_cache_paths(data_dir, id);
    let png = std::fs::read(png_path).ok()?;
    let meta: Value = serde_json::from_slice(&std::fs::read(meta_path).ok()?).ok()?;
    Some(CardCache {
        png,
        fetched_at: meta.get("fetched_at")?.as_i64()?,
        demo: meta.get("demo").and_then(|v| v.as_bool()).unwrap_or(false),
    })
}

fn write_card_cache(data_dir: &PathBuf, id: &str, png: &[u8], fetched_at: i64, demo: bool) {
    let (png_path, meta_path) = card_cache_paths(data_dir, id);
    if let Some(parent) = png_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&png_path, png).is_err() {
        return;
    }
    if let Ok(meta) = serde_json::to_vec(&json!({"fetched_at": fetched_at, "demo": demo})) {
        let _ = std::fs::write(meta_path, meta);
    }
}

fn settings_of(store: &Value) -> Settings {
    store.get("model").and_then(|m| m.get("settings"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}


fn base64_decode(s: &str) -> Result<Vec<u8>> {
    let mut val: u32 = 0;
    let mut bits: u32 = 0;
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => anyhow::bail!("非法 base64 字符"),
        } as u32;
        val = (val << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((val >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

fn base64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b = |i: usize| chunk.get(i).copied().unwrap_or(0) as u32;
        let n = (b(0) << 16) | (b(1) << 8) | b(2);
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// 取 query 参数（`?kind=reading`）。
///
/// `handle` 开头就把 path 的 query 切掉了，所以需要参数时必须回原始
/// `req.path` 里找——之前卡片接口的路由写成 `starts_with("/api/cards?")`，
/// 因为 query 已被切掉，**这条路由永远匹配不上**，前端读设置一直 404，
/// 表现就是「每次都要重新填微信读书 Key」。
fn query_param(path: &str, key: &str) -> Option<String> {
    let (_, q) = path.split_once('?')?;
    q.split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.to_string())
}

fn handle(req: Request, state_path: &PathBuf, data_dir: &PathBuf) -> Result<(String, String, Vec<u8>)> {
    let path = req.path.split('?').next().unwrap_or("/");
    let text = |ct: &str, body: String| Ok(("200 OK".to_string(), ct.to_string(), body.into_bytes()));    match (req.method.as_str(), path) {
        ("GET", "/") | ("GET", "/index.html") => {
            Ok(("200 OK".into(), "text/html; charset=utf-8".into(), PAGE.as_bytes().to_vec()))
        }
        // 造型缩略图：/skin/doubao.png，可带 ?status=done 看不同表情。
        ("GET", p) if p.starts_with("/skin/") && p.ends_with(".png") => {
            let id = &p["/skin/".len()..p.len() - 4];
            // 从原始 path（未去掉 query）里取 status；非法值当 Working。
            let status = req.path.split_once('?')
                .and_then(|(_, q)| q.split('&').find(|kv| kv.starts_with("status=")))
                .and_then(|kv| Status::parse(&kv["status=".len()..]));
            match skin_png(id, status) {
                Ok(bytes) => Ok(("200 OK".into(), "image/png".into(), bytes)),
                Err(e) => Ok(("404 Not Found".into(), "text/plain; charset=utf-8".into(),
                             format!("{e}").into_bytes())),
            }
        }
        ("GET", "/api/skins") => {
            let list: Vec<Value> = crate::sprite::Skin::ALL
                .iter()
                .map(|s| {
                    // 能用的 Agent 清单：后台按它过滤，opencode 与 WorkBuddy 共用六只猫。
                    let agents: Vec<&str> = ["workbuddy", "doubao", "opencode", "dsh"]
                        .into_iter()
                        .filter(|a| s.fits(a))
                        .collect();
                    json!({
                        "id": s.id(), "name": s.name(), "desc": s.desc(), "owner": s.owner(),
                        "agents": agents,
                    })
                })
                .collect();
            text("application/json; charset=utf-8", json!({"skins": list}).to_string())
        }
        // 屏幕预览：按 state.json 现画当前这一帧，改完设置就能立刻看到设备上的样子。
        ("GET", "/screen.png") => {
            match screen_png(state_path) {
                Ok(bytes) => Ok(("200 OK".into(), "image/png".into(), bytes)),
                Err(e) => Ok(("500 Internal Server Error".into(), "text/plain; charset=utf-8".into(),
                             format!("预览生成失败：{e}").into_bytes())),
            }
        }
        ("GET", "/api/config") => {
            let store = read_store(state_path)?;
            let mut settings = settings_of(&store);
            // 把内置 Agent 的**解析结果**一并返回：真实配置里 agents 往往是空的，
            // 直接回原样的话后台看到的是空对象，皮肤选中态会错误地停在第一格。
            // 这里一律用 `settings.agent()` 的解析结果覆盖，顺带带上默认的
            // `skin_order`（如 opencode 的码耳排在小码前面）。
            for source in ["workbuddy", "doubao", "opencode", "dsh"] {
                settings.agents.insert(source.to_string(), settings.agent(source));
            }
            text("application/json; charset=utf-8", serde_json::to_string(&settings)?)
        }
        ("POST", "/api/config") => {
            let patch: ConfigPatch = serde_json::from_str(&req.body).context("配置 JSON 格式错误")?;
            let mut store = read_store(state_path)?;
            let mut settings = settings_of(&store);
            apply_patch(&mut settings, patch)?;
            let obj = store.as_object_mut().context("state.json 顶层必须是对象")?;
            let model = obj.entry("model").or_insert_with(|| json!({}));
            model["settings"] = serde_json::to_value(&settings)?;
            write_store(state_path, &store)?;
            text("application/json; charset=utf-8",
                 json!({"ok": true, "message": "已保存，守护下一帧生效"}).to_string())
        }
        ("POST", "/api/doubao") => {
            let push: Push = serde_json::from_str(&req.body).context("豆包推送 JSON 格式错误")?;
            Status::parse(&push.status).context("未知状态")?;
            let seq = append_push(&inbox_path(data_dir), push)?;
            text("application/json; charset=utf-8", json!({"ok": true, "seq": seq}).to_string())
        }
        ("GET", "/api/agents") => {
            let store = read_store(state_path)?;
            let settings = settings_of(&store);
            // 这张卡要显示「谁在干活、谁在等你」，所以连实时状态一起下发。
            let model: crate::model::Model = store
                .get("model")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let now = unix_now();
            // serde_json 的 Map 默认按 key 排序，光靠对象插入顺序前端会拿到字母序；
            // 显式下发 order 数组，后台与外观页都按它排。
            let order = ordered_sources(&settings, &model, now);
            let mut agents = json!({});
            for source in &order {
                let p = settings.agent(source);
                agents[source] = json!({
                    "name": p.name, "skin": p.skin, "enabled": p.enabled,
                    "runtime": agent_runtime(&model, &source, now),
                });
            }
            text("application/json; charset=utf-8",
                 json!({"agents": agents, "order": order, "fields": settings.fields, "labels": settings.labels}).to_string())
        }
        ("GET", "/api/cloud") => {
            let store = read_store(state_path)?;
            let cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            // 脱敏：GET 接口绝不下发 Key 明文，只给一个「是否已配置」标志。
            // 前端保存时留空即保持原值，不再需要把 Key 读回来回填。
            let mut out = serde_json::to_value(&cloud)?;
            if let Some(obj) = out.as_object_mut() {
                obj.insert("api_key_configured".into(), json!(!cloud.api_key.trim().is_empty()));
                obj.remove("api_key");
            }
            text("application/json; charset=utf-8", out.to_string())
        }
        ("POST", "/api/cloud") => {
            let patch: serde_json::Value = serde_json::from_str(&req.body).context("云端配置 JSON 格式错误")?;
            let mut store = read_store(state_path)?;
            let mut cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            // 脱敏：前端不再回填真实 Key，留空表示「保持原值」。
            // 显式传 "__CLEAR__" 才能清空，避免截图/改别的字段时把 Key 明文带回来。
            if let Some(v) = patch.get("api_key").and_then(|v| v.as_str()) {
                let v = v.trim();
                if v == "__CLEAR__" {
                    cloud.api_key.clear();
                } else if !v.is_empty() {
                    cloud.api_key = v.into();
                }
            }
            if let Some(v) = patch.get("device_id").and_then(|v| v.as_str()) { cloud.device_id = v.trim().into(); }
            if let Some(v) = patch.get("dither") { cloud.dither = v.as_bool().unwrap_or(cloud.dither); }
            // 「推送通道」和「默认页」两个设置项已删除：通道按已配置的能力自动走，
            // 页号由每张卡片自己带；旧 state.json 里的残留字段反序列化时直接忽略。
            if let Some(v) = patch.get("auto_push_done") { cloud.auto_push_done = v.as_bool().unwrap_or(cloud.auto_push_done); }
            if let Some(v) = patch.get("auto_push_waiting") { cloud.auto_push_waiting = v.as_bool().unwrap_or(cloud.auto_push_waiting); }
            let obj = store.as_object_mut().context("state.json 顶层必须是对象")?;
            obj.insert("cloud".into(), serde_json::to_value(&cloud)?);
            write_store(state_path, &store)?;
            text("application/json; charset=utf-8",
                 json!({"ok": true, "message": "云端配置已保存到本机"}).to_string())
        }
        ("GET", "/api/cloud/devices") => {
            let store = read_store(state_path)?;
            let cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            match crate::cloud::devices(&cloud) {
                // 统一成下划线字段再下发：CloudDevice 结构体带 `rename = "deviceId"`，
                // 直接序列化会让前端读 `d.device_id` 拿到 undefined——「选用」按钮
                // 于是拿空 id 去保存，看起来就是点了没反应，推送还 404。
                Ok(list) => text("application/json; charset=utf-8",
                                 json!({"ok": true, "devices": list.iter().map(|d| json!({
                                     "device_id": d.device_id,
                                     "alias": d.alias,
                                     "board": d.board,
                                 })).collect::<Vec<_>>()}).to_string()),
                Err(e) => text("application/json; charset=utf-8",
                               json!({"ok": false, "error": format!("{e}")}).to_string()),
            }
        }
        ("POST", "/api/cloud/push") => {
            let body: serde_json::Value = serde_json::from_str(&req.body).context("推送 JSON 格式错误")?;
            let store = read_store(state_path)?;
            let cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let page = body.get("page_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            let kind = body.get("kind").and_then(|v| v.as_str()).unwrap_or("structured");
            let result = match kind {
                "text" => {
                    let t = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
                    let size = body.get("font_size").and_then(|v| v.as_u64()).unwrap_or(20).min(255) as u8;
                    crate::cloud::push_text(&cloud, t, size, page)
                }
                "image" => {
                    // 前端生成的卡片图：data:image/png;base64,...
                    let src = body.get("image").and_then(|v| v.as_str()).unwrap_or("");
                    let b64 = src.split_once(',').map(|(_, b)| b).unwrap_or(src);
                    match base64_decode(b64) {
                        Ok(bytes) => {
                            let p = data_dir.join("out").join("card-push.png");
                            let _ = std::fs::create_dir_all(p.parent().unwrap());
                            if let Err(e) = std::fs::write(&p, bytes) {
                                Err(anyhow::anyhow!("写卡片图片失败：{e}"))
                            } else {
                                crate::cloud::push_image(&cloud, &p, page)
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
                "screen" => {
                    // 把当前预览画面推成图片
                    match screen_png(state_path) {
                        Ok(bytes) => {
                            let p = data_dir.join("out").join("cloud-push.png");
                            let _ = std::fs::create_dir_all(p.parent().unwrap());
                            if let Err(e) = std::fs::write(&p, bytes) {
                                Err(anyhow::anyhow!("写临时图片失败：{e}"))
                            } else {
                                crate::cloud::push_image(&cloud, &p, page)
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
                _ => {
                    let title = body.get("title").and_then(|v| v.as_str()).unwrap_or("");
                    let text_body = body.get("body").and_then(|v| v.as_str()).unwrap_or("");
                    crate::cloud::push_structured(&cloud, title, text_body, page)
                }
            };
            match result {
                Ok((total, pushed)) => text("application/json; charset=utf-8",
                    json!({"ok": true, "totalPages": total, "pushedPages": pushed}).to_string()),
                Err(e) => text("application/json; charset=utf-8",
                    json!({"ok": false, "error": format!("{e}")}).to_string()),
            }
        }
        // 开机自启：交付给用户的产品不能让人去终端敲 `autostart on`，
        // 后台一个开关直接写/删启动文件夹里的 vbs。
        ("GET", "/api/autostart") => text(
            "application/json; charset=utf-8",
            json!({
                "ok": true,
                "enabled": crate::autostart::enabled(),
                "exe": crate::autostart::installed_exe().display().to_string(),
            })
            .to_string(),
        ),
        ("POST", "/api/autostart") => {
            let body: serde_json::Value = serde_json::from_str(&req.body).context("自启设置 JSON 格式错误")?;
            let on = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            if crate::autostart::enabled() == on {
                return text("application/json; charset=utf-8",
                            json!({"ok":true,"enabled":on,"message":"状态未变"}).to_string());
            }
            match crate::autostart::set(on) {
                Ok(msg) => text("application/json; charset=utf-8",
                                json!({"ok":true,"enabled":crate::autostart::enabled(),"message":msg}).to_string()),
                Err(e) => text("application/json; charset=utf-8",
                               json!({"ok":false,"error":format!("{e}")}).to_string()),
            }
        }
        ("POST", "/api/cloud/page") => {
            let body: serde_json::Value = serde_json::from_str(&req.body).context("页面 JSON 格式错误")?;
            let store = read_store(state_path)?;
            let cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            let page = body.get("page_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            match crate::cloud::delete_page(&cloud, page) {
                Ok(()) => text("application/json; charset=utf-8", json!({"ok":true}).to_string()),
                Err(e) => text("application/json; charset=utf-8", json!({"ok":false,"error":format!("{e}")}).to_string()),
            }
        }
        // 单张卡片自己的设置：按 id 存在 state.json 的 cards 里。
        ("GET", "/api/cards") => {
            let kind = query_param(&req.path, "kind").unwrap_or_else(|| "reading".into());
            let store = read_store(state_path)?;
            let settings: crate::cards::CardSettings = store.get("cards")
                .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            let cfg = settings.get(&kind);
            // 脱敏：与云端 API Key 同一套规则——GET 不下发明文，只告诉「配没配」。
            let mut out = serde_json::to_value(&cfg)?;
            if let Some(obj) = out.as_object_mut() {
                let has = !cfg.weread_key.trim().is_empty();
                obj.insert("weread_key_configured".into(), json!(has));
                obj.remove("weread_key");
                let has_session = !cfg.sessdata.trim().is_empty();
                obj.insert("sessdata_configured".into(), json!(has_session));
                obj.remove("sessdata");
            }
            text("application/json; charset=utf-8", out.to_string())
        }
        ("POST", "/api/cards") => {
            let patch: serde_json::Value = serde_json::from_str(&req.body).context("卡片设置 JSON 格式错误")?;
            let kind = patch.get("id").and_then(|v| v.as_str()).unwrap_or("reading");
            let mut store = read_store(state_path)?;
            let mut settings: crate::cards::CardSettings = store.get("cards")
                .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            let mut cfg = settings.get(kind);
            if let Some(v) = patch.get("enabled") { cfg.enabled = v.as_bool().unwrap_or(cfg.enabled); }
            if let Some(v) = patch.get("source").and_then(|v| v.as_str()) { cfg.source = v.trim().into(); }
            // 微信读书 Key 与云端 Key 同规则：留空=保持原值，`__CLEAR__` 才清空。
            // 否则前端拿不到明文（GET 已脱敏），一保存就把 Key 清掉了。
            if let Some(v) = patch.get("weread_key").and_then(|v| v.as_str()) {
                let v = v.trim();
                if v == "__CLEAR__" {
                    cfg.weread_key.clear();
                } else if !v.is_empty() {
                    cfg.weread_key = v.into();
                }
            }
            // B 站 SESSDATA 同一套规则：留空保持、__CLEAR__ 才清空。
            if let Some(v) = patch.get("sessdata").and_then(|v| v.as_str()) {
                let v = v.trim();
                if v == "__CLEAR__" {
                    cfg.sessdata.clear();
                } else if !v.is_empty() {
                    cfg.sessdata = v.into();
                }
            }
            if let Some(v) = patch.get("mode").and_then(|v| v.as_str()) { cfg.mode = v.trim().into(); }
            if let Some(v) = patch.get("style").and_then(|v| v.as_str()) { cfg.style = v.trim().into(); }
            if let Some(v) = patch.get("every_minutes") { cfg.every_minutes = v.as_u64().unwrap_or(60) as u32; }
            if let Some(v) = patch.get("page_id").and_then(|v| v.as_str()) { cfg.page_id = v.trim().into(); }
            settings.set(kind, cfg);
            let obj = store.as_object_mut().context("state.json 顶层必须是对象")?;
            obj.insert("cards".into(), serde_json::to_value(&settings)?);
            write_store(state_path, &store)?;
            text("application/json; charset=utf-8", json!({"ok":true}).to_string())
        }
        ("POST", "/api/cards/render") => {
            let body: serde_json::Value = serde_json::from_str(&req.body).context("卡片 JSON 格式错误")?;
            let kind = body.get("id").and_then(|v| v.as_str()).unwrap_or("reading");
            let force = body.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            let now = chrono::Local::now().timestamp();
            // 时钟卡片是本地生成的，不碰上游 API，每次都实时画；
            // 其余卡片默认只回上次拉取的那张图，打开/切换页面不会触发 API。
            if kind != "clock" {
                if let Some(cache) = read_card_cache(data_dir, kind) {
                    // 手动刷新也要节流：连点按钮不该把账号打进 B 站/微信读书的风控。
                    if !force || now - cache.fetched_at < 30 {
                        let data_url = format!("data:image/png;base64,{}", base64_encode(&cache.png));
                        return text("application/json; charset=utf-8", json!({
                            "ok": true, "image": data_url, "demo": cache.demo,
                            "cached": true, "throttled": force,
                            "fetched_at": cache.fetched_at,
                        }).to_string());
                    }
                }
            }
            let mut store = read_store(state_path)?;
            let mut settings: crate::cards::CardSettings = store.get("cards")
                .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            let mut cfg = settings.get(kind);
            // 用前端当前填写的值覆盖（不落盘），实现「填完 Key 直接生成」。
            if let Some(v) = body.get("enabled") { cfg.enabled = v.as_bool().unwrap_or(cfg.enabled); }
            if let Some(v) = body.get("source").and_then(|v| v.as_str()) { cfg.source = v.trim().into(); }
            // 生成时同理：留空沿用已保存的 Key，只有显式填了新 Key 才覆盖。
            if let Some(v) = body.get("weread_key").and_then(|v| v.as_str()) {
                let v = v.trim();
                if v == "__CLEAR__" {
                    cfg.weread_key.clear();
                } else if !v.is_empty() {
                    cfg.weread_key = v.into();
                }
            }
            if let Some(v) = body.get("mode").and_then(|v| v.as_str()) { cfg.mode = v.trim().into(); }
            if let Some(v) = body.get("style").and_then(|v| v.as_str()) { cfg.style = v.trim().into(); }
            if let Some(v) = body.get("page_id").and_then(|v| v.as_str()) { cfg.page_id = v.trim().into(); }
            if let Some(v) = body.get("sessdata").and_then(|v| v.as_str()) {
                let v = v.trim();
                if v == "__CLEAR__" {
                    cfg.sessdata.clear();
                } else if !v.is_empty() {
                    cfg.sessdata = v.into();
                }
            }
            // 时钟与待办卡片走自己的渲染，完全不碰微信读书设置。
            let mut demo = false;
            let scene = if kind == "bili" {
                let mut data = if cfg.sessdata.trim().is_empty() {
                    (crate::cards::demo_bili(), true)
                } else {
                    match crate::cards::fetch_bili(&cfg.sessdata) {
                        Ok(d) => (d, false),
                        Err(e) => return text("application/json; charset=utf-8",
                                              json!({"ok":false,"error":format!("{e}")}).to_string()),
                    }
                };
                demo = data.1;
                if !demo {
                    let (delta, title) = crate::cards::bili_snapshot_update(&mut cfg, &data.0, now);
                    data.0.delta = delta;
                    data.0.delta_title = title;
                    // 预览也会产生快照：这样 tomorrow 才有「前日」可比。
                    settings.set(kind, cfg);
                    if let Some(obj) = store.as_object_mut() {
                        obj.insert("cards".into(), serde_json::to_value(&settings)?);
                    }
                    write_store(state_path, &store)?;
                }
                crate::cards::bili_scene(&data.0, data.1)
            } else if kind == "clock" {
                let data = body.get("data").cloned().unwrap_or_else(|| {
                    use chrono::Local;
                    let now = Local::now();
                    json!({"time": now.format("%H:%M").to_string(),
                           "date": now.format("%m-%d %a").to_string()})
                });
                crate::cards::clock_scene(&data, true)
            } else {
                let mode = if cfg.mode.is_empty() { "weekly" } else { &cfg.mode };
                let (reading, is_demo) = match crate::cards::fetch_reading(&cfg, mode, &cfg.style) {
                    Ok(d) => d,
                    Err(e) => return text("application/json; charset=utf-8",
                                          json!({"ok":false,"error":format!("{e}")}).to_string()),
                };
                demo = is_demo;
                crate::cards::reading_scene(&reading, &cfg.style, is_demo)
            };
            let fonts = match crate::raster::Fonts::load() {
                Ok(f) => f,
                Err(e) => return text("application/json; charset=utf-8",
                                      json!({"ok":false,"error":format!("{e}")}).to_string()),
            };
            match crate::raster::to_png(&scene, &fonts) {
                Ok(bytes) => {
                    if kind != "clock" {
                        write_card_cache(data_dir, kind, &bytes, now, demo);
                    }
                    let b64 = base64_encode(&bytes);
                    let data_url = format!("data:image/png;base64,{b64}");
                    // 一并把「是不是示例数据」告诉前端：前端不能靠输入框空不空来猜，
                    // Key 已保存但输入框留空时会被误判成 demo。
                    text("application/json; charset=utf-8", json!({
                        "ok": true, "image": data_url, "demo": demo,
                        "cached": false, "throttled": false, "fetched_at": now,
                    }).to_string())
                }
                Err(e) => text("application/json; charset=utf-8",
                               json!({"ok":false,"error":format!("{e}")}).to_string()),
            }
        }
        // 设备待办列表：从极趣云读取，可创建 / 完成 / 删除。
        ("GET", "/api/todos") => {
            let store = read_store(state_path)?;
            let cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            match crate::cloud::todos(&cloud, None) {
                Ok(list) => text("application/json; charset=utf-8",
                                 json!({"ok":true,"todos":list}).to_string()),
                Err(e) => text("application/json; charset=utf-8",
                               json!({"ok":false,"error":format!("{e}")}).to_string()),
            }
        }
        ("POST", "/api/todos") => {
            let body: serde_json::Value = serde_json::from_str(&req.body).context("待办 JSON 格式错误")?;
            let store = read_store(state_path)?;
            let cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            let title = body.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let priority = body.get("priority").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let device = body.get("device_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
                .map(|s| s.to_string()).or_else(|| Some(cloud.device_id.clone()));
            match crate::cloud::add_todo(&cloud, title, device.as_deref(), priority) {
                Ok(t) => text("application/json; charset=utf-8", json!({"ok":true,"todo":t}).to_string()),
                Err(e) => text("application/json; charset=utf-8", json!({"ok":false,"error":format!("{e}")}).to_string()),
            }
        }
        ("POST", "/api/todos/complete") => {
            let body: serde_json::Value = serde_json::from_str(&req.body).context("待办 JSON 格式错误")?;
            let id = body.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let store = read_store(state_path)?;
            let cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            match crate::cloud::complete_todo(&cloud, id) {
                Ok(()) => text("application/json; charset=utf-8", json!({"ok":true}).to_string()),
                Err(e) => text("application/json; charset=utf-8", json!({"ok":false,"error":format!("{e}")}).to_string()),
            }
        }
        ("POST", "/api/todos/delete") => {
            let body: serde_json::Value = serde_json::from_str(&req.body).context("待办 JSON 格式错误")?;
            let id = body.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let store = read_store(state_path)?;
            let cloud: crate::cloud::CloudSettings = store.get("cloud")
                .and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            match crate::cloud::delete_todo(&cloud, id) {
                Ok(()) => text("application/json; charset=utf-8", json!({"ok":true}).to_string()),
                Err(e) => text("application/json; charset=utf-8", json!({"ok":false,"error":format!("{e}")}).to_string()),
            }
        }
        ("GET", "/logo.png") => {
            Ok(("200 OK".into(), "image/png".into(), LOGO.to_vec()))
        }
        ("GET", "/favicon.png") => {
            Ok(("200 OK".into(), "image/png".into(), FAVICON.to_vec()))
        }
        ("GET", "/api/health") => {
            // 顺带把局域网目标带回去：总览的「目标设备」直接显示它，
            // 不用再翻设置、也不会和云端 device_id 混在一起。
            let store = read_store(state_path)?;
            let target = store.get("target").and_then(|v| v.as_str()).unwrap_or("").to_string();
            text("application/json; charset=utf-8",
                 json!({"ok": true, "target": target}).to_string())
        }
        _ => Ok(("404 Not Found".into(), "text/plain; charset=utf-8".into(), b"not found".to_vec())),
    }
}

async fn handle_stream(mut stream: TcpStream, state_path: PathBuf, data_dir: PathBuf) {
    match read_request(&mut stream) {
        Ok(req) => match handle(req, &state_path, &data_dir) {
            Ok((status, ct, body)) => {
                if let Err(e) = respond(&mut stream, &status, &ct, &body) {
                    eprintln!("[web] 响应失败: {e}");
                }
            }
            Err(e) => {
                let _ = json_response(&mut stream, "400 Bad Request", &json!({"error": e.to_string()}));
            }
        },
        Err(e) => {
            let _ = json_response(&mut stream, "400 Bad Request", &json!({"error": e.to_string()}));
        }
    }
}

/// 启动后台服务。阻塞直到监听失败；正常退出由守护进程整体退出决定。
pub async fn serve(port: u16, state_path: PathBuf, data_dir: PathBuf) -> Result<()> {
    let listener = std::sync::Arc::new(
        TcpListener::bind(("127.0.0.1", port))
            .with_context(|| format!("Web 后台端口 {port} 绑定失败（可能被占用）"))?
    );
    println!("[web] 管理后台：http://127.0.0.1:{port}/");
    loop {
        // 用 spawn_blocking 接受连接，避免同步 accept 阻塞 tokio 运行时。
        let l = listener.clone();
        let (stream, _) = tokio::task::spawn_blocking(move || l.accept())
            .await
            .context("accept 任务失败")??;
        let sp = state_path.clone();
        let dd = data_dir.clone();
        tokio::spawn(async move {
            handle_stream(stream, sp, dd).await;
        });
    }
}

/// 管理页面：纯静态、无外部资源、无构建步骤，造型图由 `/skin/<id>.png` 现给。
///
/// 页面单独放在 `web_page.html`，编译期嵌进二进制——省得在 Rust 字符串里
/// 维护一大段 HTML/CSS/JS，改版式不用碰引号转义。
pub const PAGE: &str = include_str!("web_page.html");
const LOGO: &[u8] = include_bytes!("../docs/zectrix-logo-horizontal.png");
const FAVICON: &[u8] = include_bytes!("../docs/favicon.png");

#[cfg(test)]
mod tests {
    /// 活跃天数与任务次数各占 50%：天数多、次数少的那只应该排在
    /// 天数少、次数多的那只前面，不能只看其中一项。
    #[test]
    fn agent_usage_order_weights_days_and_count_equally() {
        use crate::model::{Event, Model, Status, Task};
        let now = 1_800_000_000_i64;
        let day = 86_400_i64;
        let push = |m: &mut Model, source: &str, id: &str, at: i64| {
            m.tasks.push(Task {
                event: Event {
                    task_id: id.into(), thread_id: None, seq: 0, status: Status::Done,
                    title: String::new(), detail: String::new(), agent: source.into(),
                    summary: String::new(),
                },
                source: source.into(), updated_at: at, stale: false,
            });
        };
        let mut m = Model::default();
        // workbuddy：10 天 20 次 → 1.0
        for d in 0..10 {
            for j in 0..2 {
                push(&mut m, "workbuddy", &format!("w{d}-{j}"), now - d * day);
            }
        }
        // opencode：8 天 10 次 → 0.5*0.8 + 0.5*0.5 = 0.65
        for d in 0..8 {
            push(&mut m, "opencode", &format!("o{d}"), now - d * day);
        }
        // dsh：2 天 20 次 → 0.5*0.2 + 0.5*1 = 0.6
        for d in 0..2 {
            for j in 0..10 {
                push(&mut m, "dsh", &format!("s{d}-{j}"), now - d * day);
            }
        }
        let order = agent_usage_order(&m, now);
        assert_eq!(&order[0], "workbuddy", "{order:?}");
        assert_eq!(&order[1], "opencode", "活跃天数应该顶过次数：{order:?}");
        assert_eq!(&order[2], "dsh", "{order:?}");
        // 超过 30 天的旧任务不算数。
        let mut old = Model::default();
        push(&mut old, "dsh", "old", now - 31 * day);
        let order = agent_usage_order(&old, now);
        assert_eq!(order[0], "workbuddy", "同分时按内置顺序，旧任务不该影响：{order:?}");
    }

    use super::*;

    /// 卡片设置接口必须能带 query 访问：`handle` 早已把 `?kind=` 切掉，
    /// 之前路由写成 `starts_with("/api/cards?")` 永远不匹配 → 前端 404 →
    /// 每次打开卡片面板 Key 都是空的，用户只能重填。
    #[test]
    fn card_settings_route_accepts_query_and_masks_key() {
        let dir = std::env::temp_dir().join(format!("pet-web-card-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state.json");
        std::fs::write(&state, r#"{"cards":{"cards":{"reading":{
            "kind":"reading","source":"weread","weread_key":"wrk-secret-123","style":"month"}}}}"#).unwrap();

        let (status, _, body) = handle(
            Request { method: "GET".into(), path: "/api/cards?kind=reading".into(), body: String::new() },
            &state,
            &dir,
        )
        .unwrap();
        assert_eq!(status, "200 OK");
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["style"], "month", "卡片设置应能读出来（原来这里 404）");
        assert_eq!(v["weread_key_configured"], true);
        assert!(v.get("weread_key").is_none(), "GET 不下发 Key 明文");

        // 留空保存 = 保持原 Key；不能因为前端拿不到明文就把 Key 清掉。
        let (_, _, body) = handle(
            Request { method: "POST".into(), path: "/api/cards".into(),
                      body: r#"{"id":"reading","style":"week","weread_key":""}"#.into() },
            &state,
            &dir,
        )
        .unwrap();
        assert!(String::from_utf8_lossy(&body).contains("\"ok\":true"));
        let saved: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
        assert_eq!(saved["cards"]["cards"]["reading"]["weread_key"], "wrk-secret-123",
                   "空串保存必须保持原 Key");
        assert_eq!(saved["cards"]["cards"]["reading"]["style"], "week", "其他字段照常更新");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 设备列表要以下划线字段下发，前端才拿得到 device_id；
    /// 否则「选用」拿到空串，保存的是空设备，推送 404。
    #[test]
    fn device_list_uses_snake_case_fields() {
        let d: crate::cloud::CloudDevice =
            serde_json::from_str(r#"{"deviceId":"AA:BB:CC:DD:EE:FF","alias":"zectrix-s3-epaper-4.2","board":"NOTE4"}"#).unwrap();
        assert_eq!(d.device_id, "AA:BB:CC:DD:EE:FF", "网关用 deviceId，解析后必须是 device_id");
        // 下发给前端的 json 必须是 device_id（和前端 d.device_id 对齐）。
        let out = json!({"device_id": d.device_id, "alias": d.alias, "board": d.board});
        assert_eq!(out["device_id"], "AA:BB:CC:DD:EE:FF");
        assert!(out.get("deviceId").is_none());
    }

    /// 后台要能读到开机自启状态：交付版不指望用户去终端跑 autostart on，
    /// 开关的初始值就靠这个接口（以启动文件夹里有没有 vbs 为准）。
    /// 这张卡以前显示的是「皮肤 id + 显示/隐藏」，等于把配置当状态。
    /// 现在必须给出实时状态，而且昨天下班前那条「任务完成」不能挂到现在。
    #[test]
    fn agent_status_reports_live_state_not_config() {
        use crate::model::{Event, Model, Status, Task};
        let task = |status: Status, at: i64| Task {
            event: Event {
                task_id: "t1".into(),
                thread_id: None,
                seq: 1,
                status,
                title: "重构导出模块".into(),
                detail: "正在执行命令 cd ai-desktop-pet".into(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            source: "workbuddy".into(),
            updated_at: at,
            stale: false,
        };

        let mut m = Model::default();
        m.tasks.push(task(Status::Working, 1000));
        let v = agent_runtime(&m, "workbuddy", 1012);
        assert_eq!(v["status"], "working");
        assert_eq!(v["label"], "正在工作");
        assert_eq!(v["active"], true);
        assert_eq!(v["age"], 12);
        assert_eq!(v["detail"], "正在执行命令 cd ai-desktop-pet");

        // 刚完成的 10 分钟内仍然显示「任务完成」，之后才算空闲。
        let mut done = Model::default();
        done.tasks.push(task(Status::Done, 1000));
        assert_eq!(agent_runtime(&done, "workbuddy", 1300)["status"], "done");
        let stale = agent_runtime(&done, "workbuddy", 1000 + 601);
        assert_eq!(stale["status"], "idle", "超过 10 分钟的终态不能算当前状态");
        assert_eq!(stale["label"], "空闲");

        // 完全没记录的 Agent 也要有名字可显示。
        assert_eq!(agent_runtime(&m, "doubao", 1012)["status"], "idle");
    }

    #[test]
    fn autostart_status_endpoint_reports_real_state() {
        let dir = std::env::temp_dir().join(format!("pet-web-auto-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state.json");
        std::fs::write(&state, r#"{}"#).unwrap();
        let (status, _, body) = handle(
            Request { method: "GET".into(), path: "/api/autostart".into(), body: String::new() },
            &state,
            &dir,
        )
        .unwrap();
        assert_eq!(status, "200 OK");
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["ok"], true);
        // 必须与文件真实状态一致，不能写死。
        assert_eq!(v["enabled"], crate::autostart::enabled());
        // 没装副本时这里回退成当前进程（CI 上测试二进制名带哈希），
        // 所以只要求是个真实存在的 exe，不能写死文件名。
        let exe = v["exe"].as_str().unwrap_or("");
        assert!(exe.ends_with(".exe"), "应报告可执行文件路径：{exe}");
        assert!(std::path::Path::new(exe).is_file(), "报告的路径应真实存在：{exe}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn patch_updates_only_supplied_fields() {
        let mut s = Settings::default();
        apply_patch(&mut s, ConfigPatch {
            agents: Some(json!({"workbuddy": {"skin": "lens"}})),
            ..Default::default()
        }).unwrap();
        assert_eq!(s.agent("workbuddy").skin, "lens");
        assert_eq!(s.agent("workbuddy").name, "WorkBuddy");
    }

    #[test]
    fn patch_rejects_unknown_skin_and_status() {
        let mut s = Settings::default();
        assert!(apply_patch(&mut s, ConfigPatch {
            agents: Some(json!({"doubao": {"skin": "nope"}})),
            ..Default::default()
        }).is_err());
        assert!(apply_patch(&mut s, ConfigPatch {
            labels: Some(json!({"bogus": "x"})),
            ..Default::default()
        }).is_err());
    }

    /// 造型是有归属的：豆包只有豆包芽，六只猫只属于 WorkBuddy。
    /// 越界组合必须在写盘前拒掉，否则屏幕会出现「豆包顶着一只猫」。
    #[test]
    fn patch_rejects_skin_owned_by_another_agent() {
        let mut s = Settings::default();
        let err = apply_patch(&mut s, ConfigPatch {
            agents: Some(json!({"doubao": {"skin": "pixel"}})),
            ..Default::default()
        }).unwrap_err();
        assert!(err.to_string().contains("小豆"), "错误里要说清能用哪些：{err}");
        assert!(apply_patch(&mut s, ConfigPatch {
            agents: Some(json!({"workbuddy": {"skin": "doubao"}})),
            ..Default::default()
        }).is_err(), "小豆不能给 WorkBuddy");
        // 合法的组合照旧放行。
        assert!(apply_patch(&mut s, ConfigPatch {
            agents: Some(json!({"doubao": {"skin": "doubao"}})),
            ..Default::default()
        }).is_ok());
    }

    /// 手工改过 state.json 的越界组合，读取时就要就地纠正，
    /// 不能等到渲染时才发现屏幕上站着错的人。
    #[test]
    fn stale_cross_agent_skin_falls_back_to_default() {
        let mut s = Settings::default();
        s.agents.insert("doubao".into(), AgentProfile {
            name: "豆包工作".into(),
            skin: "pixel".into(),
            enabled: true,
            skin_order: Vec::new(),
        });
        assert_eq!(s.agent("doubao").skin, "doubao");
        assert_eq!(s.agent("doubao").name, "豆包工作", "只纠皮肤，名字保持用户设置");
    }

    #[test]
    fn page_has_all_customization_sections() {
        for needle in ["Agent 外观", "显示字段", "状态文案", "/skin/"] {
            assert!(PAGE.contains(needle), "后台页面缺少 {needle}");
        }
        // 设置页要能看见屏幕：预览图、刷新入口、按键说明。
        for needle in ["/screen.png", "id=\"shot\"", "设备屏幕镜像", "设备上怎么操作"] {
            assert!(PAGE.contains(needle), "后台页面缺少 {needle}");
        }
        // 全自动：不该再给手动改豆包状态的入口。
        assert!(!PAGE.contains("豆包状态推送"), "手动状态表单已下线");
        assert!(!PAGE.contains("pushDoubao"), "手动推送脚本已下线");
        // 夜间模式与左右分栏。
        for needle in ["theme-btn", "夜间模式", "data-theme", "localStorage"] {
            assert!(PAGE.contains(needle), "后台页面缺少夜间模式：{needle}");
        }
        assert!(PAGE.contains("overflow-y:auto"), "右栏需要独立滚动");
        // 不设「推送通道」和「默认页」：通道按是否配了 Key 自动走，
        // 页号由每张卡片自己带，全局默认页没有意义。
        for gone in ["cloud-channel", "cloud-page", "推送通道", "默认页"] {
            assert!(!PAGE.contains(gone), "设置页不该再有让人困惑的「{gone}」");
        }
    }

    #[test]
    fn skin_thumbnail_is_a_png() {
        let png = skin_png("doubao", None).expect("造型缩略图应能生成");
        assert!(png.starts_with(b"\x89PNG"), "缩略图必须是 PNG");
        assert!(png.len() > 500, "缩略图不应为空图");
    }

    /// 预览接口走的是同一套 layout::draw，读 state.json 现画，
    /// 所以后台看到的和推给设备的是同一帧。
    #[test]
    fn screen_preview_renders_current_frame() {
        let dir = std::env::temp_dir().join(format!("pet-web-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state.json");
        std::fs::write(&state, r#"{"model":{"settings":{"pet_skin":"astro","agents":{
            "workbuddy":{"name":"WorkBuddy","skin":"astro","enabled":true},
            "doubao":{"name":"豆包工作","skin":"doubao","enabled":true}}},
            "ctx_used":119222,"ctx_size":300000,"quip":"正在给灵感浇水"}}"#).unwrap();
        let (status, ct, body) = handle(
            Request { method: "GET".into(), path: "/screen.png".into(), body: String::new() },
            &state,
            &dir,
        )
        .unwrap();
        assert_eq!(status, "200 OK");
        assert_eq!(ct, "image/png");
        assert!(body.starts_with(b"\x89PNG"), "预览必须是 PNG");
        assert!(body.len() > 2000, "预览不该是一张空白图：{} 字节", body.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 真实配置里 agents 常常是空的，后台必须看到解析后的默认值，
    /// 否则皮肤选中态会错停在第一格。
    #[test]
    fn config_endpoint_resolves_builtin_agents() {
        let dir = std::env::temp_dir().join(format!("pet-web-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state.json");
        std::fs::write(&state, r#"{"model":{"settings":{"pet_skin":"astro"}}}"#).unwrap();
        let (_, _, body) = handle(
            Request { method: "GET".into(), path: "/api/config".into(), body: String::new() },
            &state,
            &dir,
        )
        .unwrap();
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["agents"]["workbuddy"]["skin"], "astro");
        assert_eq!(v["agents"]["doubao"]["skin"], "doubao");
        assert_eq!(v["agents"]["workbuddy"]["name"], "WorkBuddy");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 总览的「本地服务」探的是 /api/health（旧代码写成了 /health，永远离线）；
    /// 同一个响应顺带把局域网目标带出来，供「目标设备」显示。
    #[test]
    fn health_reports_daemon_and_lan_target() {
        let dir = std::env::temp_dir().join(format!("pet-web-health-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state.json");
        std::fs::write(&state, r#"{"target":"192.168.1.50"}"#).unwrap();
        let (status, _, body) = handle(
            Request { method: "GET".into(), path: "/api/health".into(), body: String::new() },
            &state,
            &dir,
        )
        .unwrap();
        assert_eq!(status, "200 OK");
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["target"], "192.168.1.50");
        // 页面必须探存在的路由。
        assert!(PAGE.contains("/api/health"), "后台应探 /api/health");
        assert!(!PAGE.contains("fetch('/health')"), "旧的 /health 路由不存在，会导致永远显示离线");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
