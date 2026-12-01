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
    /// 读书排行：(书名, 阅读分钟数)。
    #[serde(default)]
    pub ranking: Vec<(String, u32)>,
    /// 偏好分类：(分类名, 权重百分比)。
    #[serde(default)]
    pub categories: Vec<(String, u32)>,
    /// 偏好时段文案。
    #[serde(default)]
    pub prefer_time_word: String,
    /// 统计周期标题（本周 / 本月 / 今年）。
    #[serde(default)]
    pub period: String,
    /// 自然日均分钟数。
    #[serde(default)]
    pub daily_avg_minutes: u32,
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
            ranking: Vec::new(),
            categories: Vec::new(),
            prefer_time_word: String::new(),
            period: String::new(),
            daily_avg_minutes: 0,
        })
    }
}

/// 示例数据（未配置 Key 时展示，并明确标注「示例数据」）。
/// 不同样式给不同的示例内容，让用户一眼看清每种样式展示什么。
pub fn demo_reading(style: &str, mode: &str) -> ReadingData {
    let period = match mode {
        "monthly" => "本月",
        "annually" => "今年",
        _ => "本周",
    };
    let mut d = ReadingData {
        title: "微信读书".into(),
        today_minutes: 49,
        week_minutes: 172,
        week_days: vec![0, 0, 15, 20, 28, 0, 0],
        read_days: 3,
        streak_percent: 49,
        books: vec![
            ("三体Ⅲ·死神永生".into(), 62),
            ("置身事内".into(), 24),
        ],
        date: "示例内容".into(),
        ranking: vec![
            ("三体Ⅲ·死神永生".into(), 120),
            ("置身事内".into(), 52),
            ("明朝那些事儿".into(), 38),
        ],
        categories: vec![("文学".into(), 80), ("历史".into(), 45), ("科技".into(), 30)],
        prefer_time_word: "偏好夜间阅读".into(),
        period: period.into(),
        daily_avg_minutes: 25,
    };
    // 让示例内容跟着样式走：不同样式强调不同字段。
    match style {
        "month" => {
            d.week_minutes = 2360;
            d.read_days = 18;
            d.daily_avg_minutes = 79;
            d.week_days = vec![35, 50, 42, 60, 0, 85, 70, 30, 40, 55, 0, 0, 45, 60, 0];
            d.date = "示例内容 · 月度".into();
        }
        "prefer" => {
            d.categories = vec![("文学".into(), 92), ("历史".into(), 64), ("科技".into(), 41),
                                ("心理".into(), 28), ("商业".into(), 20)];
            d.prefer_time_word = "偏好夜间阅读 · 21:00-23:00".into();
            d.date = "示例内容 · 偏好".into();
        }
        "ranking" => {
            d.ranking = vec![
                ("三体Ⅲ·死神永生".into(), 186),
                ("置身事内".into(), 94),
                ("明朝那些事儿".into(), 62),
                ("人类简史".into(), 45),
            ];
            d.date = "示例内容 · 排行".into();
        }
        _ => d.date = "示例内容 · 周概览".into(),
    }
    d
}

fn fmt_minutes(m: u32) -> String {
    if m >= 60 {
        format!("{}小时{}分", m / 60, m % 60)
    } else {
        format!("{m}分钟")
    }
}

/// 单张卡片自己的设置。不同卡片各自一套，互不干扰。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct CardConfig {
    #[serde(default)]
    pub enabled: bool,
    /// 数据源：weread / 文件路径 / http(s) URL。
    #[serde(default)]
    pub source: String,
    /// 微信读书 API Key（wrk-...）。
    #[serde(default)]
    pub weread_key: String,
    /// 统计周期：weekly / monthly / annually。
    #[serde(default = "default_mode")]
    pub mode: String,
    /// 卡片样式：week / month / prefer / ranking。
    #[serde(default = "default_style")]
    pub style: String,
    /// 更新频率（分钟）。
    #[serde(default = "default_every")]
    pub every_minutes: u32,
    /// 目标页面编号（1–5），空为临时页。
    #[serde(default)]
    pub page_id: String,
    /// 上次成功更新时间戳（秒），运行时管理。
    #[serde(default)]
    pub last_run: i64,
    /// 卡片类型：reading（微信读书）/ clock（时钟与待办）。
    #[serde(default = "default_kind")]
    pub kind: String,
}

fn default_kind() -> String { "reading".into() }

fn default_mode() -> String { "weekly".into() }
fn default_style() -> String { "week".into() }
fn default_every() -> u32 { 60 }

/// 所有卡片的设置，按卡片 id 索引（如 "reading"、"clock"）。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct CardSettings {
    #[serde(default)]
    pub cards: std::collections::BTreeMap<String, CardConfig>,
}

impl CardSettings {
    pub fn get(&self, id: &str) -> CardConfig {
        self.cards.get(id).cloned().unwrap_or_else(|| CardConfig {
            mode: default_mode(),
            style: default_style(),
            every_minutes: default_every(),
            kind: id.to_string(),
            ..Default::default()
        })
    }
    pub fn set(&mut self, id: &str, cfg: CardConfig) {
        self.cards.insert(id.to_string(), cfg);
    }
}

pub const WEREAD_GATEWAY: &str = "https://i.weread.qq.com/api/agent/gateway";
pub const SKILL_VERSION: &str = "1.0.6";

/// 调微信读书 Agent 网关。api_name 如 `/readdata/detail`。
pub fn weread_call(api_key: &str, api_name: &str, params: Value) -> Result<Value> {
    let mut body = params;
    if !body.is_object() {
        body = json!({});
    }
    body["api_name"] = json!(api_name);
    body["skill_version"] = json!(SKILL_VERSION);
    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()?
        .post(WEREAD_GATEWAY)
        .header("Authorization", format!("Bearer {api_key}"))
        .json(&body)
        .send()
        .context("请求微信读书网关失败")?;
    let v: Value = resp.json().context("解析微信读书响应失败")?;
    let code = v.get("errcode").and_then(|x| x.as_i64()).unwrap_or(0);
    if code != 0 {
        anyhow::bail!(
            "微信读书返回错误 {code}：{}",
            v.get("errmsg").and_then(|x| x.as_str()).unwrap_or("未知错误")
        );
    }
    Ok(v)
}

/// 从微信读书 `/readdata/detail` 的回包构造卡片数据（时长字段单位是秒）。
pub fn reading_from_weread(v: &Value) -> Result<ReadingData> {
    let seconds = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    let day_seconds: Vec<u32> = v
        .get("readTimes")
        .and_then(|x| x.as_object())
        .map(|m| {
            let mut pairs: Vec<_> = m
                .iter()
                .filter_map(|(k, val)| Some((k.parse::<i64>().ok()?, val.as_u64().unwrap_or(0) as u32)))
                .collect();
            pairs.sort_by_key(|(t, _)| *t);
            pairs.into_iter().map(|(_, n)| n).collect()
        })
        .unwrap_or_default();
    let week_days: Vec<u32> = day_seconds
        .iter()
        .map(|&s| (s / 60) as u32)
        .collect();
    let books: Vec<(String, u32)> = v
        .get("readLongest")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|item| {
                    let title = item
                        .get("book")
                        .and_then(|b| b.get("title"))
                        .and_then(|t| t.as_str())
                        .or_else(|| item.get("albumInfo").and_then(|b| b.get("name")).and_then(|n| n.as_str()))?;
                    let mins = item.get("readTime").and_then(|x| x.as_u64()).unwrap_or(0) / 60;
                    Some((title.to_string(), mins.min(100) as u32))
                })
                .collect()
        })
        .unwrap_or_default();
    let total = seconds("totalReadTime");
    let compare = v
        .get("compare")
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0);
    let ranking: Vec<(String, u32)> = v
        .get("readLongest")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|item| {
                    let title = item
                        .get("book")
                        .and_then(|b| b.get("title"))
                        .and_then(|t| t.as_str())
                        .or_else(|| item.get("albumInfo").and_then(|b| b.get("name")).and_then(|n| n.as_str()))?;
                    let mins = item.get("readTime").and_then(|x| x.as_u64()).unwrap_or(0) / 60;
                    Some((title.to_string(), mins as u32))
                })
                .collect()
        })
        .unwrap_or_default();
    let categories: Vec<(String, u32)> = v
        .get("preferCategory")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    let name = c.get("categoryTitle")?.as_str()?;
                    let val = c.get("val").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    Some((name.to_string(), (val * 100.0).round() as u32))
                })
                .take(6)
                .collect()
        })
        .unwrap_or_default();
    Ok(ReadingData {
        title: "微信读书".into(),
        today_minutes: week_days.last().copied().unwrap_or(0),
        week_minutes: total / 60,
        week_days,
        read_days: seconds("readDays"),
        streak_percent: (compare * 100.0).round().abs() as u32,
        books,
        date: String::new(),
        ranking,
        categories,
        prefer_time_word: v
            .get("preferTimeWord")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .into(),
        period: String::new(),
        daily_avg_minutes: seconds("dayAverageReadTime") / 60,
    })
}

/// 从数据源拉取 JSON 文本：weread 模式走官方 API，其余走文件/URL。
pub fn fetch_json(source: &CardConfig) -> Result<Value> {
    if source.source.trim().eq_ignore_ascii_case("weread") {
        if source.weread_key.trim().is_empty() {
            anyhow::bail!("未配置微信读书 API Key");
        }
        return weread_call(&source.weread_key, "/readdata/detail", json!({"mode":"weekly"}));
    }
    let raw = if source.source.starts_with("http://") || source.source.starts_with("https://") {
        let resp = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()?
            .get(&source.source)
            .send()?;
        resp.text()?
    } else {
        std::fs::read_to_string(&source.source)
            .with_context(|| format!("读取数据源失败：{}", source.source))?
    };
    serde_json::from_str(&raw).context("数据源不是合法 JSON")
}

/// 拉取并转换为卡片数据。mode: weekly / monthly / annually。
/// 返回 (数据, 是否为示例数据)：未配置 Key 时用示例数据并把角标画进卡片。
pub fn fetch_reading(source: &CardConfig, mode: &str, style: &str) -> Result<(ReadingData, bool)> {
    let is_weread = source.source.trim().eq_ignore_ascii_case("weread");
    if is_weread && source.weread_key.trim().is_empty() {
        return Ok((demo_reading(style, mode), true));
    }
    let v = if is_weread {
        weread_call(&source.weread_key, "/readdata/detail", json!({"mode":mode}))?
    } else {
        fetch_json(source)?
    };
    let mut d = if is_weread {
        reading_from_weread(&v)?
    } else {
        ReadingData::from_value(&v)?
    };
    d.period = match mode {
        "monthly" => "本月",
        "annually" => "今年",
        _ => "本周",
    }
    .into();
    Ok((d, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 微信读书时长字段单位是秒，必须转成分钟；readTimes 按天分桶。
    #[test]
    fn weread_seconds_map_to_minutes() {
        let v = json!({
            "totalReadTime": 10740u64,
            "readDays": 5u32,
            "compare": 0.2f64,
            "readTimes": {
                "1764000000": 1800u64,
                "1764086400": 2940u64
            },
            "readLongest": [
                {"book": {"title": "三体"}, "readTime": 3600u64},
                {"albumInfo": {"name": "有声书"}, "readTime": 600u64}
            ]
        });
        let d = reading_from_weread(&v).unwrap();
        assert_eq!(d.week_minutes, 179, "10740 秒 = 179 分钟");
        assert_eq!(d.read_days, 5);
        assert_eq!(d.streak_percent, 20, "compare=0.2 表示增长 20%");
        assert_eq!(d.week_days, vec![30, 49], "readTimes 按天分桶转分钟");
        assert_eq!(d.books[0], ("三体".into(), 60));
        assert_eq!(d.books[1], ("有声书".into(), 10));
    }

    /// 未配置 key 时数据源应明确报错，而不是空跑。
    #[test]
    fn weread_requires_key() {
        let src = CardConfig { source: "weread".into(), ..Default::default() };
        // 未配 Key 时返回示例数据而不是报错，且标记为示例。
        let (_, is_demo) = fetch_reading(&src, "weekly", "week").unwrap();
        assert!(is_demo);
    }
}

/// 所有卡片的示例数据角标统一样式：黑底白字圆角胶囊「demo」，外圈浅色描边。
/// anchor: "br" 右下（默认）/ "tr" 右上 / "bl" 左下 / "tl" 左上。
/// 各卡片可按内容留白情况选择角落，避免遮挡正文。
fn demo_badge(e: &mut Vec<Value>, anchor: &str) {
    let (w, h) = (48, 22);
    let (x, y) = match anchor {
        "tr" => (400 - 16 - w, 6),
        "tl" => (16, 6),
        "bl" => (16, 300 - 8 - h),
        _ => (400 - 16 - w, 300 - 8 - h),
    };
    // 外圈浅色描边（图2那种细边效果）
    e.push(json!({"type":"rect","x":x-2,"y":y-2,"w":w+4,"h":h+4,
                  "radius":10,"fill":235}));
    // 黑色胶囊
    e.push(json!({"type":"rect","x":x,"y":y,"w":w,"h":h,"radius":8,"fill":0}));
    e.push(json!({"type":"text","content":"demo","x":x+8,"y":y+16,
                  "size":12,"width_limit":w-8,"color":255,"weight":"bold"}));
}

/// 时钟与待办卡片：从传入的 JSON 取时间与待办列表，画成 400×300 PNG。
/// 数据格式：{"time":"21:18","date":"12-01 周二","todos":[{"title":"买牛奶","done":false},...]}
pub fn clock_scene(v: &Value, is_demo: bool) -> Value {
    let mut e: Vec<Value> = Vec::new();
    fn text(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, w: i32, bold: bool) {
        e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":w,
                      "weight": if bold {"bold"} else {"regular"}}));
    }
    fn rect(e: &mut Vec<Value>, x: i32, y: i32, w: i32, h: i32, fill: u8) {
        e.push(json!({"type":"rect","x":x,"y":y,"w":w,"h":h,"fill":fill}));
    }
    let time = v.get("time").and_then(|x| x.as_str()).unwrap_or("--:--");
    let date = v.get("date").and_then(|x| x.as_str()).unwrap_or("");
    let todos: Vec<(String, bool)> = v
        .get("todos")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    let title = t.get("title").and_then(|x| x.as_str())?;
                    let done = t.get("done").and_then(|x| x.as_bool()).unwrap_or(false);
                    Some((title.to_string(), done))
                })
                .collect()
        })
        .unwrap_or_default();
    let todos = if todos.is_empty() {
        vec![
            ("整理今日计划".into(), false),
            ("回复工作消息".into(), false),
            ("取快递".into(), true),
        ]
    } else {
        todos
    };

    rect(&mut e, 16, 10, 368, 96, 235);
    text(&mut e, time, 28, 88, 62, 240, true);
    if !date.is_empty() {
        text(&mut e, date, 250, 48, 15, 120, false);
    }
    text(&mut e, "今日待办", 16, 138, 16, 200, true);
    for (i, (title, done)) in todos.iter().take(5).enumerate() {
        let y = 166 + i as i32 * 26;
        let mark = if *done { "✓" } else { "□" };
        text(&mut e, mark, 18, y, 14, 20, true);
        let label = if *done { format!("{title}（完成）") } else { title.clone() };
        text(&mut e, &label, 46, y, 14, 300, false);
    }
    if is_demo {
        demo_badge(&mut e, "br");
    }
    json!({"canvas":{"w":400,"h":300},"elements":e})
}

/// 把阅读数据渲染成场景 JSON，交给 raster 画成 PNG。
/// style: week（周概览）/ month（月度统计）/ prefer（偏好画像）/ ranking（读书排行）。
pub fn reading_scene(d: &ReadingData, style: &str, is_demo: bool) -> Value {
    let mut e: Vec<Value> = Vec::new();
    fn text(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, w: i32) {
        e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":w,
                      "weight": if size >= 22 {"bold"} else {"regular"}}));
    }
    fn rect(e: &mut Vec<Value>, x: i32, y: i32, w: i32, h: i32, fill: u8) {
        e.push(json!({"type":"rect","x":x,"y":y,"w":w,"h":h,"fill":fill}));
    }
    fn bar(e: &mut Vec<Value>, x: i32, y: i32, w: i32, h: i32, pct: u32) {
        rect(e, x, y, w, h, 220);
        rect(e, x, y, (w * pct.min(100) as i32 / 100) as i32, h, 0);
    }

    // 顶栏
    let period = if d.period.is_empty() { "本周" } else { &d.period };
    text(&mut e, &d.title, 16, 28, 22, 250);
    text(&mut e, period, 300, 26, 13, 84);
    rect(&mut e, 16, 36, 368, 0, 0);

    match style {
        "month" => {
            // 月度统计：总量、天数、日均、环比 + 日桶柱状图
            text(&mut e, "累计", 16, 66, 14, 120);
            text(&mut e, &fmt_minutes(d.week_minutes), 16, 108, 34, 360);
            text(&mut e, &format!("已读 {} 天", d.read_days), 16, 138, 14, 160);
            text(&mut e, &format!("日均 {}", fmt_minutes(d.daily_avg_minutes)), 180, 138, 14, 200);
            if d.streak_percent > 0 {
                let sign = if d.streak_percent > 0 { "+" } else { "-" };
                text(&mut e, &format!("{}{}% 较上期", sign, d.streak_percent), 16, 162, 12, 200);
            }
            let days: Vec<u32> = d.week_days.iter().take(31).cloned().collect();
            if !days.is_empty() {
                let max = days.iter().copied().max().unwrap_or(1).max(1);
                let n = days.len().min(15);
                let step = if days.len() > 15 { 2 } else { 1 };
                for i in 0..n {
                    let m = days[i * step];
                    let x = 16 + i as i32 * 24;
                    let h = (50 * m / max).max(2) as i32;
                    rect(&mut e, x, 240 - h, 18, h, if h > 0 { 90 } else { 200 });
                    // 日期标签每隔 4 根柱子标一次（1、5、9…），与对应柱子对齐。
                    if i % 4 == 0 {
                        text(&mut e, &(i * step + 1).to_string(), x + 5, 254, 10, 14);
                    }
                }
                text(&mut e, &format!("每日时长（{} 天）", days.len()), 16, 270, 11, 200);
            }
        }
        "prefer" => {
            // 偏好画像：分类条形 + 偏好时段文案
            text(&mut e, "阅读偏好", 16, 66, 16, 200);
            for (i, (name, pct)) in d.categories.iter().take(5).enumerate() {
                let y = 92 + i as i32 * 32;
                text(&mut e, name, 16, y, 13, 110);
                bar(&mut e, 130, y - 12, 230, 10, *pct);
                text(&mut e, &format!("{pct}%"), 368, y, 11, 16);
            }
            if !d.prefer_time_word.is_empty() {
                rect(&mut e, 16, 256, 368, 22, 235);
                text(&mut e, &d.prefer_time_word, 28, 272, 13, 340);
            }
        }
        "ranking" => {
            // 读书排行：书名 + 时长条
            text(&mut e, "读得最多", 16, 66, 16, 200);
            let list: Vec<(String, u32)> = if d.ranking.is_empty() { d.books.clone() } else { d.ranking.clone() };
            let max = list.iter().map(|(_, m)| *m).max().unwrap_or(1).max(1);
            for (i, (name, mins)) in list.iter().take(5).enumerate() {
                let y = 96 + i as i32 * 36;
                let clean = name.trim_matches('《').trim_matches('》');
                text(&mut e, &format!("{}. {}", i + 1, clean), 16, y, 13, 280);
                let pct = (mins * 100 / max) as u32;
                bar(&mut e, 16, y + 6, 340, 8, pct);
                text(&mut e, &fmt_minutes(*mins), 300, y, 11, 84);
            }
        }
        _ => {
            // 周概览（默认）：今日/本周 + 一周柱状图 + 在读进度
            text(&mut e, "今日", 16, 66, 14, 120);
            text(&mut e, &fmt_minutes(d.today_minutes), 16, 106, 34, 200);
            text(&mut e, "本周", 216, 66, 14, 120);
            text(&mut e, &fmt_minutes(d.week_minutes), 216, 96, 22, 180);
            text(&mut e, &format!("已读{}天", d.read_days), 216, 124, 14, 180);
            if d.streak_percent > 0 {
                text(&mut e, &format!("+{}%", d.streak_percent), 320, 124, 14, 64);
            }
            let days: Vec<u32> = if d.week_days.is_empty() { vec![0; 7] } else { d.week_days.iter().take(7).cloned().collect() };
            let max = days.iter().copied().max().unwrap_or(1).max(1);
            let labels = ["一", "二", "三", "四", "五", "六", "日"];
            for (i, m) in days.iter().enumerate() {
                let x = 20 + i as i32 * 52;
                text(&mut e, labels[i], x + 14, 168, 11, 24);
                let h = if *m == 0 { 2 } else { (28 * *m / max).max(4) as i32 };
                rect(&mut e, x + 8, 158 - h, 28, h, if i == 4 { 0 } else { 110 });
            }
            for (i, (name, pct)) in d.books.iter().take(2).enumerate() {
                let y = 200 + i as i32 * 42;
                text(&mut e, &format!("《{}》", name.trim_matches('《').trim_matches('》')), 16, y, 15, 300);
                text(&mut e, &format!("{pct}%"), 340, y, 12, 44);
                bar(&mut e, 16, y + 8, 368, 8, *pct);
            }
        }
    }

    // 示例数据角标：统一成「demo」胶囊，按样式留白放在合适角落。
    if is_demo {
        demo_badge(&mut e, "br");
    }

    json!({"canvas":{"w":400,"h":300},"elements":e})
}

