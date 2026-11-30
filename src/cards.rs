//! 功能性图片卡片生成器。
//!
//! 用 `raster` 的 400×300 画布把外部数据源（微信读书阅读统计等）画成一张
//! 墨水屏友好的灰度图，再由 web 接口 / 定时任务推送到设备。
//! 数据源是纯数据（JSON），程序只做「取数 → 渲染」，不碰账号密码。
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// 微信读书数据。外部 API 拿到的字段映射到这个结构。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ReadingData {
    #[serde(default)]
    pub title: String,
    /// 今日阅读分钟数。
    #[serde(default)]
    pub today_minutes: u32,
    /// 本周阅读分钟数。
    #[serde(default)]
    pub week_minutes: u32,
    /// 本周每天阅读分钟数（周一到周日）。
    #[serde(default)]
    pub week_days: Vec<u32>,
    /// 本周已读天数。
    #[serde(default)]
    pub read_days: u32,
    /// 连续阅读百分比（0-100）。
    #[serde(default)]
    pub streak_percent: u32,
    /// 最近在读的书：(书名, 进度百分比)。
    #[serde(default)]
    pub books: Vec<(String, u32)>,
    #[serde(default)]
    pub date: String,
}

impl ReadingData {
    /// 从任意 JSON 解析：接受标准字段名或常见别名。
    pub fn from_value(v: &Value) -> Result<Self> {
        let pick_u32 = |keys: &[&str]| -> u32 {
            keys.iter()
                .find_map(|k| v.get(*k).and_then(|x| x.as_u64()))
                .unwrap_or(0) as u32
        };
        let days: Vec<u32> = v
            .get("weekDays")
            .or_else(|| v.get("week_days"))
            .and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_u64()).map(|n| n as u32).collect())
            .unwrap_or_default();
        let books: Vec<(String, u32)> = v
            .get("books")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|b| {
                        let name = b.get("title").or_else(|| b.get("name"))?.as_str()?;
                        let pct = b
                            .get("progress")
                            .or_else(|| b.get("percent"))
                            .and_then(|x| x.as_u64())
                            .unwrap_or(0) as u32;
                        Some((name.to_string(), pct))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            title: v
                .get("title")
                .and_then(|x| x.as_str())
                .unwrap_or("微信读书")
                .into(),
            today_minutes: pick_u32(&["todayMinutes", "today_minutes", "today"]),
            week_minutes: pick_u32(&["weekMinutes", "week_minutes", "week"]),
            week_days: days,
            read_days: pick_u32(&["readDays", "read_days"]),
            streak_percent: pick_u32(&["streakPercent", "streak_percent", "streak"]),
            books,
            date: v.get("date").and_then(|x| x.as_str()).unwrap_or("").into(),
        })
    }
}

/// 示例数据（没有数据源时可预览生成器效果）。
pub fn demo_reading() -> ReadingData {
    ReadingData {
        title: "微信读书".into(),
        today_minutes: 49,
        week_minutes: 172,
        week_days: vec![0, 0, 15, 20, 28, 0, 0],
        read_days: 3,
        streak_percent: 49,
        books: vec![
            ("《三体Ⅲ·死神永生》".into(), 62),
            ("《置身事内：中国政府与经济发展》".into(), 24),
        ],
        date: "10-23 周五".into(),
    }
}

fn fmt_minutes(m: u32) -> String {
    if m >= 60 {
        format!("{}小时{}分", m / 60, m % 60)
    } else {
        format!("{m}分钟")
    }
}

/// 数据源配置：定时从本地 JSON 文件或 HTTP URL 拉取阅读数据。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct CardSource {
    #[serde(default)]
    pub enabled: bool,
    /// json 文件路径或 http(s) URL。
    #[serde(default)]
    pub source: String,
    /// 定时分钟数（0 = 不定时，只在手动触发时更新）。
    #[serde(default)]
    pub every_minutes: u32,
    /// 上次成功拉取的时间戳（秒），不写配置由运行时管理。
    #[serde(default)]
    pub last_run: i64,
}

/// 从本地文件或 HTTP 拉取 JSON 文本。
pub fn fetch_json(source: &str) -> Result<Value> {
    let raw = if source.starts_with("http://") || source.starts_with("https://") {
        let resp = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()?
            .get(source)
            .send()?;
        resp.text()?
    } else {
        std::fs::read_to_string(source)
            .with_context(|| format!("读取数据源失败：{source}"))?
    };
    serde_json::from_str(&raw).context("数据源不是合法 JSON")
}

/// 把阅读数据渲染成场景 JSON，交给 raster 画成 PNG。
pub fn reading_scene(d: &ReadingData) -> Value {
    let mut e: Vec<Value> = Vec::new();
    fn text(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, w: i32) {
        e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":w,
                      "weight": if size >= 22 {"bold"} else {"regular"}}));
    }
    fn rect(e: &mut Vec<Value>, x: i32, y: i32, w: i32, h: i32, fill: u8) {
        e.push(json!({"type":"rect","x":x,"y":y,"w":w,"h":h,"fill":fill}));
    }

    // 顶栏
    text(&mut e, &d.title, 16, 28, 22, 250);
    if !d.date.is_empty() {
        text(&mut e, &d.date, 280, 25, 13, 104);
    }
    rect(&mut e, 16, 36, 368, 0, 0);

    // 今日 / 本周
    text(&mut e, "今日", 16, 66, 14, 120);
    text(&mut e, &fmt_minutes(d.today_minutes), 16, 106, 34, 200);
    text(&mut e, "本周", 216, 66, 14, 120);
    text(&mut e, &fmt_minutes(d.week_minutes), 216, 96, 22, 180);
    text(&mut e, &format!("已读{}天", d.read_days), 216, 124, 14, 180);
    text(&mut e, &format!("+{}%", d.streak_percent), 320, 124, 14, 64);

    // 一周柱状图
    let days: Vec<u32> = if d.week_days.is_empty() {
        vec![0; 7]
    } else {
        d.week_days.iter().take(7).cloned().collect()
    };
    let max = days.iter().copied().max().unwrap_or(1).max(1);
    let labels = ["一", "二", "三", "四", "五", "六", "日"];
    for (i, m) in days.iter().enumerate() {
        let x = 20 + i as i32 * 52;
        text(&mut e, labels[i], x + 14, 168, 11, 24);
        let h = if *m == 0 { 2 } else { (28 * *m / max).max(4) as i32 };
        rect(&mut e, x + 8, 158 - h, 28, h, if i == 4 { 0 } else { 110 });
    }

    // 书目进度条
    for (i, (name, pct)) in d.books.iter().take(2).enumerate() {
        let y = 200 + i as i32 * 42;
        text(&mut e, &format!("《{}》", name.trim_matches('《').trim_matches('》')), 16, y, 15, 300);
        text(&mut e, &format!("{pct}%"), 340, y, 12, 44);
        rect(&mut e, 16, y + 8, 368, 8, 220);
        rect(&mut e, 16, y + 8, (368 * (*pct).min(100) / 100) as i32, 8, 0);
    }

    json!({"canvas":{"w":400,"h":300},"elements":e})
}
