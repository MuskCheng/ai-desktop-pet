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
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;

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
            let mut p: AgentProfile = if let Some(existing) = settings.agents.get(&key) {
                // 已有配置：只覆盖提交上来的字段。
                let mut e = existing.clone();
                let obj: serde_json::Map<String, Value> = serde_json::from_value(val.clone())?;
                if let Some(v) = obj.get("name") { e.name = serde_json::from_value(v.clone())?; }
                if let Some(v) = obj.get("badge") { e.badge = serde_json::from_value(v.clone())?; }
                if let Some(v) = obj.get("skin") { e.skin = serde_json::from_value(v.clone())?; }
                if let Some(v) = obj.get("enabled") { e.enabled = serde_json::from_value(v.clone())?; }
                e
            } else {
                let mut p = default_agent_profile(&key);
                let obj: serde_json::Map<String, Value> = serde_json::from_value(val.clone())?;
                if let Some(v) = obj.get("name") { p.name = serde_json::from_value(v.clone())?; }
                if let Some(v) = obj.get("badge") { p.badge = serde_json::from_value(v.clone())?; }
                if let Some(v) = obj.get("skin") { p.skin = serde_json::from_value(v.clone())?; }
                if let Some(v) = obj.get("enabled") { p.enabled = serde_json::from_value(v.clone())?; }
                p
            };
            p.name = p.name.chars().take(20).collect();
            p.badge = p.badge.chars().take(4).collect();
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
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let content_len = lines
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.trim().eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else { None }
        })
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

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) -> Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.as_bytes().len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()?;
    Ok(())
}

fn json_response(stream: &mut TcpStream, status: &str, value: &Value) -> Result<()> {
    respond(stream, status, "application/json", &serde_json::to_string(value)?)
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

fn handle(req: Request, state_path: &PathBuf, data_dir: &PathBuf) -> Result<(String, String, String)> {
    let path = req.path.split('?').next().unwrap_or("/");
    match (req.method.as_str(), path) {
        ("GET", "/") | ("GET", "/index.html") => {
            Ok(("200 OK".into(), "text/html".into(), PAGE.to_string()))
        }
        ("GET", "/api/config") => {
            let store = read_store(state_path)?;
            Ok(("200 OK".into(), "application/json".into(),
                serde_json::to_string(&settings_of(&store))?))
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
            Ok(("200 OK".into(), "application/json".into(),
                json!({"ok": true, "message": "配置已保存，守护下一帧自动生效"}).to_string()))
        }
        ("POST", "/api/doubao") => {
            let push: Push = serde_json::from_str(&req.body).context("豆包推送 JSON 格式错误")?;
            Status::parse(&push.status).context("未知状态")?;
            let seq = append_push(&inbox_path(data_dir), push)?;
            Ok(("200 OK".into(), "application/json".into(),
                json!({"ok": true, "seq": seq}).to_string()))
        }
        ("GET", "/api/agents") => {
            let store = read_store(state_path)?;
            let settings = settings_of(&store);
            let mut agents = json!({});
            for source in ["workbuddy", "doubao"] {
                let p = settings.agent(source);
                agents[source] = json!({
                    "name": p.name, "badge": p.badge, "skin": p.skin, "enabled": p.enabled
                });
            }
            Ok(("200 OK".into(), "application/json".into(),
                json!({"agents": agents, "fields": settings.fields, "labels": settings.labels}).to_string()))
        }
        ("GET", "/api/health") => {
            Ok(("200 OK".into(), "application/json".into(), json!({"ok": true}).to_string()))
        }
        _ => Ok(("404 Not Found".into(), "text/plain".into(), "not found".into())),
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

/// 管理页面：纯静态、无外部资源，适配墨水屏主题（浅底深字）。
pub const PAGE: &str = r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>宠物管理后台</title><style>
body{font:14px/1.6 -apple-system,"Segoe UI",sans-serif;max-width:760px;margin:2rem auto;padding:0 1rem;color:#222}
h1{font-size:22px}h2{font-size:16px;margin-top:1.8rem;border-bottom:1px solid #ddd;padding-bottom:.3rem}
label{display:block;margin:.6rem 0}input,select{padding:.35rem .5rem;margin-left:.5rem;border:1px solid #bbb;border-radius:4px}
button{padding:.5rem 1rem;margin:.8rem .5rem 0 0;background:#222;color:#fff;border:0;border-radius:4px;cursor:pointer}
.card{border:1px solid #ddd;border-radius:8px;padding:.8rem 1rem;margin:.7rem 0}
#msg{color:#0a6;margin-top:1rem;min-height:1.4rem}
code{background:#f4f4f4;padding:.1rem .3rem;border-radius:3px}
</style></head><body>
<h1>墨水屏宠物 · 管理后台</h1>
<p>只监听本机 <code>127.0.0.1</code>。保存后守护下一帧自动生效，不用重启。</p>
<div id="msg"></div>
<h2>Agent 外观</h2><div id="agents"></div>
<h2>显示字段</h2><div id="fields"></div>
<h2>状态文案</h2><div id="labels"></div>
<h2>其他</h2>
<div id="flags"></div>
<h2>豆包状态推送</h2>
<div class="card">
<label>会话 <input id="d-session" value="当前会话"></label>
<label>状态 <select id="d-status"><option>working</option><option>waiting</option><option>done</option><option>interrupted</option><option>error</option><option>stopped</option></select></label>
<label>标题 <input id="d-title" value=""></label>
<button onclick="pushDoubao()">推送</button>
</div>
<button onclick="save()">保存全部配置</button><button onclick="load()">重新载入</button>
<script>
let cfg={};
const SKINS=['pixel','abacus','fortune','astro','lens','latte','doubao'];
const FIELD_LABELS={quip:'花絮短语',context:'上下文占用',progress:'进度条与百分比',summary_hint:'看总结提示'};
const STATUS_KEYS={working:'正在工作',waiting:'等你处理',done:'任务完成',error:'遇到问题',stopped:'已停止',interrupted:'已打断',unknown:'状态待确认'};
const FLAG_LABELS={follow_enabled:'跟随 WorkBuddy',animation:'宠物动画',summary_enabled:'允许看总结',sound_enabled:'提示音'};
function opt(list,v){return list.map(x=>`<option value="${x}" ${x===v?'selected':''}>${x}</option>`).join('')}
function renderAgents(){
  const box=document.getElementById('agents');box.innerHTML='';
  for(const src of ['workbuddy','doubao']){
    const a=cfg.agents?.[src]||{name:src,badge:'AI',skin:'pixel',enabled:true};
    const d=document.createElement('div');d.className='card';
    d.innerHTML=`<b>${src}</b><label>名称 <input id="a-${src}-name" value="${a.name??''}"></label>
      <label>徽章 <input id="a-${src}-badge" value="${a.badge??''}"></label>
      <label>皮肤 <select id="a-${src}-skin">${opt(SKINS,a.skin||'pixel')}</select></label>
      <label><input type="checkbox" id="a-${src}-enabled" ${a.enabled!==false?'checked':''}> 显示这只宠物</label>`;
    box.appendChild(d);
  }
}
function renderFields(){
  const box=document.getElementById('fields');box.innerHTML='';
  for(const [k,label] of Object.entries(FIELD_LABELS)){
    const on=cfg.fields?.[k]??(k==='progress'?false:true);
    box.innerHTML+=`<label><input type="checkbox" id="f-${k}" ${on?'checked':''}> ${label}</label>`;
  }
}
function renderLabels(){
  const box=document.getElementById('labels');box.innerHTML='';
  for(const [k,label] of Object.entries(STATUS_KEYS)){
    box.innerHTML+=`<label>${label} <input id="l-${k}" value="${cfg.labels?.[k]||label}"></label>`;
  }
}
function renderFlags(){
  const box=document.getElementById('flags');box.innerHTML='';
  for(const [k,label] of Object.entries(FLAG_LABELS)){
    box.innerHTML+=`<label><input type="checkbox" id="g-${k}" ${cfg[k]?'checked':''}> ${label}</label>`;
  }
  box.innerHTML+=`<label>音量 <input type="number" id="g-volume" min="0" max="100" value="${cfg.volume??90}"></label>`;
}
function render(){renderAgents();renderFields();renderLabels();renderFlags()}
function collect(){
  const c=JSON.parse(JSON.stringify(cfg));c.agents=c.agents||{};c.labels={};c.fields={};
  for(const src of ['workbuddy','doubao']){
    c.agents[src]={name:document.getElementById(`a-${src}-name`).value,
      badge:document.getElementById(`a-${src}-badge`).value,
      skin:document.getElementById(`a-${src}-skin`).value,
      enabled:document.getElementById(`a-${src}-enabled`).checked};
  }
  for(const k of Object.keys(FIELD_LABELS))c.fields[k]=document.getElementById(`f-${k}`).checked;
  for(const k of Object.keys(STATUS_KEYS))c.labels[k]=document.getElementById(`l-${k}`).value;
  for(const k of Object.keys(FLAG_LABELS))c[k]=document.getElementById(`g-${k}`).checked;
  c.volume=parseInt(document.getElementById('g-volume').value)||90;
  return c;
}
async function load(){
  const r=await fetch('/api/config');cfg=await r.json();render();
  document.getElementById('msg').textContent='已载入';
}
async function save(){
  const r=await fetch('/api/config',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(collect())});
  const j=await r.json();document.getElementById('msg').textContent=r.ok?(j.message||'已保存'):(j.error||'保存失败');
}
async function pushDoubao(){
  const body={session:document.getElementById('d-session').value,
    status:document.getElementById('d-status').value,
    title:document.getElementById('d-title').value};
  const r=await fetch('/api/doubao',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});
  const j=await r.json();document.getElementById('msg').textContent=r.ok?`豆包状态已推送 seq=${j.seq}`:`失败：${j.error}`;
}
load();
</script></body></html>"#;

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
        for needle in ["Agent 外观", "显示字段", "状态文案", "豆包状态推送", "skin"] {
            assert!(PAGE.contains(needle), "后台页面缺少 {needle}");
        }
    }
}
