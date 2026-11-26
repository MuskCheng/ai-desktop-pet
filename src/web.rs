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
            if crate::sprite::Skin::parse(&p.skin).is_none() {
                anyhow::bail!("Agent {key} 的皮肤 {} 不存在", p.skin);
            }
            settings.agents.insert(key, p);
        }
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
fn skin_png(id: &str) -> Result<Vec<u8>> {
    if let Some(bytes) = skin_cache().lock().unwrap().get(id) {
        return Ok(bytes.clone());
    }
    let skin = crate::sprite::Skin::parse(id)
        .with_context(|| format!("没有这个造型：{id}"))?;
    let mut elements = vec![];
    crate::sprite::draw(&mut elements, 8, 6, 5, skin, Some(Status::Working), 0);
    let scene = json!({"canvas": {"w": 400, "h": 300}, "elements": elements});
    let pixels = crate::raster::render(&scene, fonts()?);
    let bytes = crate::raster::crop_png(&pixels, 0, 0, 166, 216)?;
    skin_cache().lock().unwrap().insert(id.to_string(), bytes.clone());
    Ok(bytes)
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

fn settings_of(store: &Value) -> Settings {
    store.get("model").and_then(|m| m.get("settings"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn handle(req: Request, state_path: &PathBuf, data_dir: &PathBuf) -> Result<(String, String, Vec<u8>)> {
    let path = req.path.split('?').next().unwrap_or("/");
    let text = |ct: &str, body: String| Ok(("200 OK".to_string(), ct.to_string(), body.into_bytes()));
    match (req.method.as_str(), path) {
        ("GET", "/") | ("GET", "/index.html") => {
            Ok(("200 OK".into(), "text/html; charset=utf-8".into(), PAGE.as_bytes().to_vec()))
        }
        // 造型缩略图：/skin/doubao.png
        ("GET", p) if p.starts_with("/skin/") && p.ends_with(".png") => {
            let id = &p["/skin/".len()..p.len() - 4];
            match skin_png(id) {
                Ok(bytes) => Ok(("200 OK".into(), "image/png".into(), bytes)),
                Err(e) => Ok(("404 Not Found".into(), "text/plain; charset=utf-8".into(),
                             format!("{e}").into_bytes())),
            }
        }
        ("GET", "/api/skins") => {
            let list: Vec<Value> = crate::sprite::Skin::ALL
                .iter()
                .map(|s| json!({"id": s.id(), "name": s.name(), "desc": s.desc()}))
                .collect();
            text("application/json; charset=utf-8", json!({"skins": list}).to_string())
        }
        ("GET", "/api/config") => {
            let store = read_store(state_path)?;
            let mut settings = settings_of(&store);
            // 把内置 Agent 的**解析结果**一并返回：真实配置里 agents 往往是空的，
            // 直接回原样的话后台看到的是空对象，皮肤选中态会错误地停在第一格。
            for source in ["workbuddy", "doubao"] {
                if !settings.agents.contains_key(source) {
                    settings.agents.insert(source.to_string(), settings.agent(source));
                }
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
            let mut agents = json!({});
            for source in ["workbuddy", "doubao"] {
                let p = settings.agent(source);
                agents[source] = json!({
                    "name": p.name, "skin": p.skin, "enabled": p.enabled
                });
            }
            text("application/json; charset=utf-8",
                 json!({"agents": agents, "fields": settings.fields, "labels": settings.labels}).to_string())
        }
        ("GET", "/api/health") => {
            text("application/json; charset=utf-8", json!({"ok": true}).to_string())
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

/// 管理页面：纯静态、无外部资源、无构建步骤，所有造型图由 `/skin/<id>.png` 现给。
pub const PAGE: &str = r##"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>墨水屏宠物 · 管理后台</title>
<style>
:root{--ink:#1c1b1a;--mid:#6b6862;--line:#e3dfd8;--bg:#faf9f7;--card:#fff}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--ink);
  font:14px/1.6 -apple-system,"Segoe UI","Microsoft YaHei",sans-serif}
.wrap{max-width:960px;margin:0 auto;padding:30px 22px 70px}
header{display:flex;align-items:baseline;gap:14px;border-bottom:2px solid var(--ink);padding-bottom:14px}
h1{font-size:21px;margin:0;letter-spacing:.5px}
header p{margin:0;color:var(--mid);font-size:13px}
h2{font-size:12px;letter-spacing:1.6px;color:var(--mid);font-weight:700;
  margin:34px 0 12px;padding-bottom:6px;border-bottom:1px solid var(--line)}
.agent{border:1px solid var(--line);border-radius:14px;background:var(--card);
  padding:16px 18px 18px;margin-bottom:14px;box-shadow:0 1px 2px rgba(28,27,26,.04)}
.agent-head{display:flex;align-items:center;gap:12px}
.agent-head input[type=text]{font-size:15px;font-weight:600;width:190px;
  border:1px solid var(--line);border-radius:8px;padding:7px 10px;font-family:inherit}
.src{color:var(--mid);font-size:12px;letter-spacing:.5px}
.switch{margin-left:auto;display:flex;align-items:center;gap:7px;color:var(--mid);font-size:13px}
.skins{display:grid;grid-template-columns:repeat(auto-fill,minmax(92px,1fr));gap:10px;margin-top:16px}
.skin{border:2px solid var(--line);border-radius:11px;background:#fff;padding:6px 6px 4px;
  cursor:pointer;text-align:center;transition:border-color .12s,box-shadow .12s}
.skin img{display:block;width:100%;height:104px;object-fit:contain;image-rendering:pixelated}
.skin span{display:block;font-size:12px;color:var(--mid);margin-top:3px;line-height:1.3}
.skin:hover{border-color:var(--mid)}
.skin.on{border-color:var(--ink);box-shadow:0 0 0 3px rgba(28,27,26,.10)}
.skin.on span{color:var(--ink);font-weight:600}
table{width:100%;border-collapse:collapse}
td{padding:8px 0;border-bottom:1px solid var(--line);vertical-align:middle}
td:first-child{color:var(--mid);width:180px}
tr:last-child td{border-bottom:0}
input[type=text],input[type=number],select{width:170px;border:1px solid var(--line);
  border-radius:8px;padding:6px 9px;font:inherit;background:#fff;color:inherit}
input[type=number]{width:90px}
button{border:0;border-radius:8px;background:var(--ink);color:#fff;
  padding:9px 18px;font:inherit;cursor:pointer;margin-top:14px}
button:hover{opacity:.88}
.hint{color:var(--mid);font-size:12.5px;margin:8px 0 0}
#toast{position:fixed;right:22px;bottom:22px;background:var(--ink);color:#fff;
  padding:10px 16px;border-radius:9px;font-size:13px;opacity:0;transform:translateY(6px);
  transition:.18s;pointer-events:none}
#toast.on{opacity:1;transform:none}
#toast.err{background:#a3271d}
</style></head><body>
<div class="wrap">
<header><h1>墨水屏宠物</h1><p>只监听本机 127.0.0.1 · 改完立即生效，不用重启</p></header>

<h2>Agent 外观</h2>
<div id="agents"></div>

<h2>显示字段</h2>
<table id="fields"></table>

<h2>状态文案</h2>
<table id="labels"></table>

<h2>其他</h2>
<table id="other"></table>

<h2>豆包状态推送</h2>
<div class="agent">
  <table>
    <tr><td>会话</td><td><input type="text" id="d-session" value="当前会话"></td></tr>
    <tr><td>状态</td><td><select id="d-status">
      <option value="working">working · 正在工作</option>
      <option value="waiting">waiting · 等你处理</option>
      <option value="done">done · 任务完成</option>
      <option value="interrupted">interrupted · 已打断</option>
      <option value="error">error · 遇到问题</option>
      <option value="stopped">stopped · 已停止</option>
    </select></td></tr>
    <tr><td>标题</td><td><input type="text" id="d-title" placeholder="显示在设备上的任务名"></td></tr>
  </table>
  <button onclick="pushDoubao()">推送到设备</button>
  <p class="hint">豆包本地库是加密的，状态只能这样推进来。窗口标题仅用于兜底校验会话是否还在。</p>
</div>
</div>
<div id="toast"></div>
<script>
let cfg = {}, skins = [], timer = null;
const AGENTS = [['workbuddy','WorkBuddy'], ['doubao','豆包工作']];
const FIELD_LABELS = {quip:'花絮短语', context:'上下文与 token', progress:'进度条与百分比', summary_hint:'看总结提示'};
const STATUS_KEYS = {working:'正在工作', waiting:'等你处理', done:'任务完成',
  error:'遇到问题', stopped:'已停止', interrupted:'已打断', unknown:'状态待确认'};
const FLAG_LABELS = {follow_enabled:'跟随 WorkBuddy', animation:'宠物动画',
  summary_enabled:'允许看总结', sound_enabled:'提示音'};

const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;'}[c]));

function toast(msg, bad) {
  const t = document.getElementById('toast');
  t.textContent = msg;
  t.className = 'on' + (bad ? ' err' : '');
  clearTimeout(t._h);
  t._h = setTimeout(() => t.className = '', 2200);
}

function renderAgents() {
  const box = document.getElementById('agents');
  box.innerHTML = '';
  for (const [src, fallback] of AGENTS) {
    const a = (cfg.agents && cfg.agents[src]) || {name: fallback, skin: 'pixel', enabled: true};
    const pick = a.skin || 'pixel';
    const cards = skins.map(k =>
      '<div class="skin' + (k.id === pick ? ' on' : '') + '" data-src="' + src + '" data-id="' + k.id + '">' +
        '<img src="/skin/' + k.id + '.png" alt="' + esc(k.name) + '" loading="lazy">' +
        '<span>' + esc(k.name) + '</span></div>').join('');
    const el = document.createElement('div');
    el.className = 'agent';
    el.innerHTML =
      '<div class="agent-head">' +
        '<input type="text" id="a-' + src + '-name" value="' + esc(a.name) + '">' +
        '<span class="src">' + src + '</span>' +
        '<label class="switch"><input type="checkbox" id="a-' + src + '-enabled" ' +
          (a.enabled !== false ? 'checked' : '') + '> 显示这只宠物</label>' +
      '</div>' +
      '<div class="skins">' + cards + '</div>';
    box.appendChild(el);
  }
  box.querySelectorAll('.skin').forEach(node => {
    node.onclick = () => {
      const src = node.dataset.src;
      box.querySelectorAll('.skin[data-src="' + src + '"]')
         .forEach(n => n.classList.toggle('on', n === node));
      scheduleSave();
    };
  });
}

function renderFields() {
  document.getElementById('fields').innerHTML = Object.entries(FIELD_LABELS)
    .map(([k, label]) => {
      const on = (cfg.fields && cfg.fields[k] !== undefined) ? cfg.fields[k] : (k !== 'progress');
      return '<tr><td>' + label + '</td><td><input type="checkbox" id="f-' + k + '" ' +
        (on ? 'checked' : '') + '></td></tr>';
    }).join('');
}

function renderLabels() {
  document.getElementById('labels').innerHTML = Object.entries(STATUS_KEYS)
    .map(([k, label]) => '<tr><td>' + label + '</td><td><input type="text" id="l-' + k +
      '" value="' + esc((cfg.labels && cfg.labels[k]) || label) + '"></td></tr>').join('');
}

function renderOther() {
  let html = Object.entries(FLAG_LABELS).map(([k, label]) =>
    '<tr><td>' + label + '</td><td><input type="checkbox" id="g-' + k + '" ' +
    (cfg[k] ? 'checked' : '') + '></td></tr>').join('');
  html += '<tr><td>音量</td><td><input type="number" id="g-volume" min="0" max="100" value="' +
    (cfg.volume ?? 90) + '"></td></tr>';
  document.getElementById('other').innerHTML = html;
}

function render() { renderAgents(); renderFields(); renderLabels(); renderOther(); }

function collect() {
  const out = {agents: {}, fields: {}, labels: {}};
  for (const [src] of AGENTS) {
    const on = document.querySelector('.skin[data-src="' + src + '"].on');
    out.agents[src] = {
      name: document.getElementById('a-' + src + '-name').value,
      enabled: document.getElementById('a-' + src + '-enabled').checked,
      skin: on ? on.dataset.id : 'pixel'
    };
  }
  for (const k of Object.keys(FIELD_LABELS)) out.fields[k] = document.getElementById('f-' + k).checked;
  for (const k of Object.keys(STATUS_KEYS)) out.labels[k] = document.getElementById('l-' + k).value;
  for (const k of Object.keys(FLAG_LABELS)) out[k] = document.getElementById('g-' + k).checked;
  out.volume = parseInt(document.getElementById('g-volume').value) || 90;
  return out;
}

function scheduleSave() {
  clearTimeout(timer);
  timer = setTimeout(save, 350);
}

async function save() {
  try {
    const r = await fetch('/api/config', {
      method: 'POST', headers: {'Content-Type': 'application/json'},
      body: JSON.stringify(collect())
    });
    const j = await r.json();
    toast(r.ok ? (j.message || '已保存') : (j.error || '保存失败'), !r.ok);
  } catch (e) {
    toast('保存失败：' + e, true);
  }
}

async function pushDoubao() {
  const body = {
    session: document.getElementById('d-session').value,
    status: document.getElementById('d-status').value,
    title: document.getElementById('d-title').value
  };
  try {
    const r = await fetch('/api/doubao', {
      method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body)
    });
    const j = await r.json();
    toast(r.ok ? ('豆包状态已推送 seq=' + j.seq) : ('失败：' + j.error), !r.ok);
  } catch (e) {
    toast('推送失败：' + e, true);
  }
}

async function boot() {
  const [c, s] = await Promise.all([
    fetch('/api/config').then(r => r.json()),
    fetch('/api/skins').then(r => r.json())
  ]);
  cfg = c || {};
  skins = (s && s.skins) || [];
  render();
  // 名字输入框和「显示这只宠物」开关也要自动保存；皮肤卡在 renderAgents 里单独绑了。
  document.querySelectorAll('#agents input,#fields input,#labels input,#other input')
    .forEach(n => n.addEventListener('change', scheduleSave));
}
boot();
</script></body></html>"##;

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn page_has_all_customization_sections() {
        for needle in ["Agent 外观", "显示字段", "状态文案", "豆包状态推送", "/skin/"] {
            assert!(PAGE.contains(needle), "后台页面缺少 {needle}");
        }
    }

    #[test]
    fn skin_thumbnail_is_a_png() {
        let png = skin_png("doubao").expect("造型缩略图应能生成");
        assert!(png.starts_with(b"\x89PNG"), "缩略图必须是 PNG");
        assert!(png.len() > 500, "缩略图不应为空图");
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
}
