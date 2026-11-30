//! 极趣云平台开放 API 客户端（https://cloud.zectrix.com/open/v1/）。
//!
//! 作为局域网 SDK 之外的第二条推送通道：设备离线时仍能通过云端把画面推过去。
//! API Key 只存在本机 state.json，不写日志、不进仓库。
//!
//! 接口：GET /devices、POST /devices/{id}/display/{image,text,structured-text}。
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

pub const BASE: &str = "https://cloud.zectrix.com/open/v1";

/// 云端设置，持久化在 state.json。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct CloudSettings {
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub device_id: String,
    /// 图片推送是否用抖动算法（默认 true）。
    #[serde(default = "default_dither")]
    pub dither: bool,
    /// 默认页面编号 1–5；空表示不指定，云端当作临时页面。
    #[serde(default)]
    pub page_id: String,
    /// 推送通道：lan / cloud / both。
    #[serde(default = "default_channel")]
    pub channel: String,
    /// 自动推送：任务完成时把摘要推到云端。
    #[serde(default)]
    pub auto_push_done: bool,
    /// 自动推送：需要用户操作时推提醒。
    #[serde(default)]
    pub auto_push_waiting: bool,
}

fn default_dither() -> bool { true }
fn default_channel() -> String { "lan".into() }

impl CloudSettings {
    pub fn configured(&self) -> bool {
        !self.api_key.trim().is_empty() && !self.device_id.trim().is_empty()
    }
}

/// GET /devices 返回的一条设备。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CloudDevice {
    #[serde(rename = "deviceId")]
    pub device_id: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub board: String,
}

#[derive(Deserialize)]
struct Envelope {
    code: i32,
    #[serde(default)]
    msg: String,
    #[serde(default)]
    data: serde_json::Value,
}

fn client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .context("创建 HTTP 客户端失败")
}

fn key(cfg: &CloudSettings) -> Result<&str> {
    let k = cfg.api_key.trim();
    if k.is_empty() {
        return Err(anyhow!("未配置 API Key"));
    }
    Ok(k)
}

fn check(e: Envelope) -> Result<serde_json::Value> {
    if e.code != 0 {
        return Err(anyhow!("云端返回错误 {}：{}", e.code, e.msg));
    }
    Ok(e.data)
}

/// 拉取账号下的设备列表，供后台选择 deviceId。
pub fn devices(cfg: &CloudSettings) -> Result<Vec<CloudDevice>> {
    let r = client()?
        .get(format!("{BASE}/devices"))
        .header("X-API-Key", key(cfg)?)
        .send()
        .context("请求设备列表失败")?;
    let e: Envelope = r.json().context("解析设备列表失败")?;
    let data = check(e)?;
    serde_json::from_value(data).context("解析设备列表内容失败")
}

#[derive(Deserialize)]
struct PushData {
    #[serde(default)]
    total_pages: i32,
    #[serde(default)]
    pushed_pages: i32,
}

fn push_result(e: Envelope) -> Result<(i32, i32)> {
    let data = check(e)?;
    let d: PushData = serde_json::from_value(data).context("解析推送结果失败")?;
    Ok((d.total_pages, d.pushed_pages))
}

/// 推送纯文本。
pub fn push_text(cfg: &CloudSettings, text: &str, font_size: u8, page_id: Option<&str>) -> Result<(i32, i32)> {
    let mut body = serde_json::json!({ "text": text, "fontSize": font_size });
    if let Some(p) = page_id.filter(|p| !p.is_empty()) {
        body["pageId"] = serde_json::json!(p);
    }
    let r = client()?
        .post(format!("{BASE}/devices/{}/display/text", cfg.device_id))
        .header("X-API-Key", key(cfg)?)
        .json(&body)
        .send()
        .context("推送文本失败")?;
    let e: Envelope = r.json().context("解析推送响应失败")?;
    push_result(e)
}

/// 推送标题 + 正文（墨水屏上排版更清楚）。
pub fn push_structured(cfg: &CloudSettings, title: &str, body: &str, page_id: Option<&str>) -> Result<(i32, i32)> {
    let mut v = serde_json::json!({ "title": title, "body": body });
    if let Some(p) = page_id.filter(|p| !p.is_empty()) {
        v["pageId"] = serde_json::json!(p);
    }
    let r = client()?
        .post(format!("{BASE}/devices/{}/display/structured-text", cfg.device_id))
        .header("X-API-Key", key(cfg)?)
        .json(&v)
        .send()
        .context("推送标题正文失败")?;
    let e: Envelope = r.json().context("解析推送响应失败")?;
    push_result(e)
}

/// 推送图片（我们渲染的 400×300 PNG，通常只有几十 KB）。
pub fn push_image(cfg: &CloudSettings, path: &Path, page_id: Option<&str>) -> Result<(i32, i32)> {
    let mut form = reqwest::blocking::multipart::Form::new();
    form = form.text("dither", cfg.dither.to_string());
    if let Some(p) = page_id.filter(|p| !p.is_empty()) {
        form = form.text("pageId", p.to_string());
    }
    let file = reqwest::blocking::multipart::Part::bytes(
        std::fs::read(path).with_context(|| format!("读取图片失败：{}", path.display()))?,
    )
    .file_name(path.file_name().unwrap_or_default().to_string_lossy().into_owned())
    .mime_str("image/png")?;
    form = form.part("images", file);

    let r = client()?
        .post(format!("{BASE}/devices/{}/display/image", cfg.device_id))
        .header("X-API-Key", key(cfg)?)
        .multipart(form)
        .send()
        .context("推送图片失败")?;
    let e: Envelope = r.json().context("解析推送响应失败")?;
    push_result(e)
}

/// 删除页面（page_id 为空则删除全部）。
pub fn delete_page(cfg: &CloudSettings, page_id: Option<&str>) -> Result<()> {
    let url = match page_id.filter(|p| !p.is_empty()) {
        Some(p) => format!("{BASE}/devices/{}/display/pages/{p}", cfg.device_id),
        None => format!("{BASE}/devices/{}/display/pages", cfg.device_id),
    };
    let r = client()?
        .delete(url)
        .header("X-API-Key", key(cfg)?)
        .send()
        .context("删除页面失败")?;
    let e: Envelope = r.json().context("解析删除响应失败")?;
    check(e)?;
    Ok(())
}
