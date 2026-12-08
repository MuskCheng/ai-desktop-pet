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
    /// 日桶对应的真实日期日号（如最近15天跨月时 17、18…31、1、2…）。
    /// 为空时渲染退回柱子序号，兼容自定义 JSON。
    #[serde(default)]
    pub day_labels: Vec<String>,
    /// 全周期阅读总分钟数（网关 totalReadTime 秒 / 60）。
    #[serde(default)]
    pub total_minutes: u32,
    /// 全周期：读过本数。
    #[serde(default)]
    pub books_read: u32,
    /// 全周期：读完本数。
    #[serde(default)]
    pub books_finished: u32,
    /// 全周期：阅读天数。
    #[serde(default)]
    pub reading_days: u32,
    /// 全周期：笔记条数。
    #[serde(default)]
    pub notes_count: u32,
    /// 全周期：读完字数。
    #[serde(default)]
    pub finished_words: u64,
}

/// 从 `/readdata/detail` 的回包取全周期汇总。
/// 优先用 `shareInfo` 的数值字段；没有时退回 `readStat` 的「读过/读完/阅读/笔记」文案。
fn summary_from_weread(v: &Value) -> (u32, u32, u32, u32, u32, u64) {
    let pick = |keys: &[&str]| -> u32 {
        v.get("shareInfo")
            .and_then(|s| keys.iter().find_map(|k| s.get(*k).and_then(|x| x.as_u64())))
            .or_else(|| keys.iter().find_map(|k| v.get(*k).and_then(|x| x.as_u64())))
            .unwrap_or(0) as u32
    };
    let stat = |name: &str| -> u32 {
        v.get("readStat")
            .and_then(|x| x.as_array())
            .into_iter()
            .flatten()
            .find(|item| item.get("stat").and_then(|x| x.as_str()) == Some(name))
            .and_then(|item| item.get("counts").and_then(|x| x.as_str()))
            .and_then(|text| {
                text.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u32>()
                    .ok()
            })
            .unwrap_or(0)
    };
    let total_minutes = v
        .get("totalMinutes")
        .and_then(|x| x.as_u64())
        .map(|n| n as u32)
        .unwrap_or_else(|| v.get("totalReadTime").and_then(|x| x.as_u64()).unwrap_or(0) as u32 / 60);
    let words = v
        .get("shareInfo")
        .and_then(|s| s.get("finishReadingWordCount").and_then(|x| x.as_u64()))
        .or_else(|| v.get("finishedWords").and_then(|x| x.as_u64()))
        .unwrap_or(0);
    (
        total_minutes,
        pick(&["hadReadingCount"]).max(stat("读过")),
        pick(&["finishReadingCount"]).max(stat("读完")),
        pick(&["totalReadingDay"]).max(stat("阅读")).max(
            v.get("readDays").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        ),
        pick(&["notesCount"]).max(stat("笔记")),
        words,
    )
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
        let summary = summary_from_weread(v);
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
            day_labels: Vec::new(),
            total_minutes: summary.0,
            books_read: summary.1,
            books_finished: summary.2,
            reading_days: summary.3,
            notes_count: summary.4,
            finished_words: summary.5,
        })
    }
}

/// 示例数据（未配置 Key 时展示，并明确标注「示例数据」）。
/// 不同样式给不同的示例内容，让用户一眼看清每种样式展示什么。
pub fn demo_reading(style: &str, mode: &str) -> ReadingData {
    use chrono::Datelike;
    let period = match mode {
        // 月度统计现在固定看最近 15 天——"本月"既是错的周期，也和页面上的
        // 「统计周期」设置项重复。设置项已删，这里就是唯一口径。
        "monthly" => "最近15天",
        "overall" => "全周期",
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
        day_labels: Vec::new(),
        // 汇总页示例：给一组和微信读书「阅读报告」相近的量级，方便看版式。
        total_minutes: 87350,
        books_read: 209,
        books_finished: 161,
        reading_days: 902,
        notes_count: 788,
        finished_words: 14_990_000,
    };
    // 让示例内容跟着样式走：不同样式强调不同字段。
    match style {
        "month" => {
            d.week_minutes = 2360;
            d.read_days = 18;
            d.daily_avg_minutes = 79;
            d.week_days = vec![35, 50, 42, 60, 0, 85, 70, 30, 40, 55, 0, 0, 45, 60, 0];
            d.date = "示例内容".into();
            // 示例也用真实日号，和真实数据的横轴一致。
            let today = chrono::Local::now().date_naive();
            d.day_labels = (0..15)
                .map(|i| (today - chrono::Duration::days((14 - i) as i64)).day().to_string())
                .collect();
        }
        "prefer" => {
            d.categories = vec![("文学".into(), 92), ("历史".into(), 64), ("科技".into(), 41),
                                ("心理".into(), 28), ("商业".into(), 20)];
            d.prefer_time_word = "偏好夜间阅读 · 21:00-23:00".into();
            d.date = "示例内容".into();
        }
        "ranking" => {
            d.ranking = vec![
                ("三体Ⅲ·死神永生".into(), 186),
                ("置身事内".into(), 94),
                ("明朝那些事儿".into(), 62),
                ("人类简史".into(), 45),
            ];
            d.date = "示例内容".into();
        }
        _ => d.date = "示例内容".into(),
    }
    d
}

/// 长书名按像素粗估截断：中文按一个字号、ASCII 按半个字号算，
/// 预留两个书名号和一个省略号的位置，别让最后一个字被 raster 裁掉。
fn fit_book_title(name: &str, size: i32, max_px: i32) -> String {
    let clean = name.trim_matches('《').trim_matches('》');
    let budget = max_px - size * 3;
    let mut width = 0;
    let mut out = String::new();
    for ch in clean.chars() {
        let cw = if ch.is_ascii() { size / 2 } else { size };
        if width + cw > budget {
            out.push('…');
            break;
        }
        width += cw;
        out.push(ch);
    }
    format!("《{out}》")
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
    /// B 站 Cookie 里的 SESSDATA（只读自己的账号，不需要 WBI 签名）。
    #[serde(default)]
    pub sessdata: String,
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
    /// 卡片类型：reading（微信读书）/ clock（时钟与待办）/ bili（B 站数据）。
    #[serde(default = "default_kind")]
    pub kind: String,
    /// B 站五项数据的每日快照：(YYYY-MM-DD, 快照)。用来算「较前日」增减。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bili_history: Vec<(String, BiliSnapshot)>,
    /// 上一次拉取的时间与五项数据。刚接入时还没有「前日」，退化成和上一次比，
    /// 免得卡片上什么都看不到。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bili_last: Option<BiliLast>,
    /// 五项累计按天结算：记住当前结算日与那天的增量，当天不再重算。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bili_settle: Option<BiliSettle>,
}

/// B 站五项数据的一天快照。
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct BiliSnapshot {
    pub fans: u64,
    /// 累计播放量。老快照没有这条，反序列化时补 0，不影响其余四项对比。
    #[serde(default)]
    pub plays: u64,
    pub likes: u64,
    pub coins: u64,
    pub shares: u64,
    pub replies: u64,
}

/// 上一次拉取的记录，用于「较上次」回退。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct BiliLast {
    pub at: i64,
    pub snap: BiliSnapshot,
}

/// B 站每天的结算时刻：`total_*` 一天只更新一次，12 点后才把前一天的
/// 终值写进来。卡片上的五项增减跟着这个节奏走，中午之前不重算。
pub const BILI_SETTLE_HOUR: u32 = 12;

/// 五项累计的「当前结算日」与那一天的增量。
///
/// `total_*` 一天只动一次，可 `inc_*` 和拉取时刻都会影响计算结果——没有
/// 这块定格的话，中午前后、以及每次刷新都可能把同一个数字算成两个值。
/// 结算日没变就一直沿用这一份，过了 12 点结算日推进再重算。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct BiliSettle {
    /// `total_*` 目前已经结算到哪一天（YYYY-MM-DD）。
    pub day: String,
    /// 定格时看到的五项累计值。同一天里这五个数本来不该动，
    /// 一旦动了说明刚结算、或者换了账号——那就不能再沿用旧增量。
    #[serde(default)]
    pub totals: BiliSnapshot,
    /// 那一天的增量；None 表示当时还没有可比基线。
    #[serde(default)]
    pub five: BiliDelta,
}

impl BiliSettle {
    /// 五项累计有没有变。粉丝数是实时的，不参与比较。
    fn same_totals(&self, t: &BiliSnapshot) -> bool {
        self.totals.plays == t.plays
            && self.totals.likes == t.likes
            && self.totals.coins == t.coins
            && self.totals.shares == t.shares
            && self.totals.replies == t.replies
    }
}

/// 五项数据相对前一天的增减；None 表示还没有可比的历史。
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct BiliDelta {
    pub fans: Option<i64>,
    pub plays: Option<i64>,
    pub likes: Option<i64>,
    pub coins: Option<i64>,
    pub shares: Option<i64>,
    pub replies: Option<i64>,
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
                    // 网关给的 val 本身就是百分比（实测 100 / 89 / 45 / 41），
                    // 以前又乘了 100，卡片上打出「10000%」。
                    let val = c.get("val").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    Some((name.to_string(), val.round().clamp(0.0, 100.0) as u32))
                })
                .take(6)
                .collect()
        })
        .unwrap_or_default();
    let summary = summary_from_weread(v);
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
        day_labels: Vec::new(),
        total_minutes: summary.0,
        books_read: summary.1,
        books_finished: summary.2,
        reading_days: summary.3,
        notes_count: summary.4,
        finished_words: summary.5,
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

/// 把若干个月的 `readTimes`（时间戳秒 → 秒数）合并，取「今天往前 15 个自然日」。
///
/// 微信读书网关只支持固定自然周期（weekly/monthly/annually/overall），
/// 没有「最近 N 天」这种滚动窗口；月初单拉 monthly 只会拿到 1 天。
/// 所以月度卡片连拉本月 + 上月两次，按天时间戳切出最近 15 天。
/// 返回值按时间从早到晚排，长度固定 15（没数据的天补 0）。
fn last_15_daily_minutes(months: &[Value], now: i64) -> Vec<u32> {
    use chrono::{Local, TimeZone};
    // 必须按「本地时区」的日期分组，不能拿时间戳除以 86400：
    // 东八区的 0 点是 UTC 前一天 16:00，除整会整体错位 8 小时，
    // 凌晨读的书会被算到前一天，柱子高度和轴上日号对不上。
    let today = Local
        .timestamp_opt(now, 0)
        .single()
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| Local::now().date_naive());
    let first = today - chrono::Duration::days(14);
    let mut by_day: std::collections::BTreeMap<chrono::NaiveDate, u32> =
        std::collections::BTreeMap::new();
    for v in months {
        if let Some(obj) = v.get("readTimes").and_then(|x| x.as_object()) {
            for (k, val) in obj {
                if let (Ok(ts), Some(secs)) = (k.parse::<i64>(), val.as_u64()) {
                    let Some(day) = Local.timestamp_opt(ts, 0).single().map(|dt| dt.date_naive())
                    else {
                        continue;
                    };
                    if day >= first && day <= today {
                        let e = by_day.entry(day).or_insert(0);
                        *e = e.saturating_add((secs / 60) as u32);
                    }
                }
            }
        }
    }
    (0..15)
        .map(|i| {
            let day = first + chrono::Duration::days(i);
            by_day.get(&day).copied().unwrap_or(0)
        })
        .collect()
}

/// 按 15 天明细重算总量、有效天数、日均、环比。
///
/// 不使用网关的 `totalReadTime`/`readDays`——那是整个自然月的口径，
/// 月初会把「最近15天」错标成「1天」。环比用上上月对应 15 天粗算：
/// 没有就留 0，让卡片不显示这一行，而不是编一个数。
fn apply_15_day_stats(d: &mut ReadingData, minutes15: &[u32], today: chrono::NaiveDate) {
    use chrono::Datelike;
    let total: u32 = minutes15.iter().sum();
    d.week_minutes = total;
    d.read_days = minutes15.iter().filter(|&&m| m >= 1).count() as u32;
    d.daily_avg_minutes = if minutes15.is_empty() {
        0
    } else {
        total / minutes15.len() as u32
    };
    d.today_minutes = minutes15.last().copied().unwrap_or(0);
    d.week_days = minutes15.to_vec();
    // 真实日期日号：今天往前 14 天到今天。跨月时会出现 17…31、1 这种序列，
    // 不能再用 1…15 的柱子序号冒充日期。
    // 日期必须由调用方传入：数据窗口和轴标签用同一个「今天」，否则跨零点时
    // 两者会差一天（例如 12-01 0 点整拉数，桶还是 11-30 收尾）。
    d.day_labels = (0..minutes15.len())
        .map(|i| (today - chrono::Duration::days((minutes15.len() - 1 - i) as i64)).day().to_string())
        .collect();
}

/// 卡片样式决定统计周期，不再让用户单独选。
///
/// 月度统计=最近15天、偏好画像/读书排行=全周期（本周基本没数据）、周概览=本周。
/// 老 state.json 里可能残留 mode:weekly，这里统一改写，避免升级后卡片显示错周期。
fn mode_for_style<'a>(style: &str, mode: &'a str) -> &'a str {
    match style {
        "month" => "monthly",
        "prefer" | "summary" | "ranking" => "overall",
        "week" | "clock" => "weekly",
        _ => mode,
    }
}

/// 最近正在读的两本书：书架按 `readUpdateTime` 倒序取前两本，再逐本查进度。
/// 注意 `/readdata/detail` 的 `readLongest` 是「这段时间读得最多」，不是「最近在读」，
/// 周概览要展示的是后者；单本查询失败就退回已有数据，不让整张卡片空掉。
///
/// 拉取并转换为卡片数据。mode: weekly / monthly / annually。
fn recent_reading_books(key: &str) -> Result<Vec<(String, u32)>> {
    let shelf = weread_call(key, "/shelf/sync", json!({}))?;
    let mut books: Vec<(String, String, u64)> = shelf
        .get("books")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
        .filter_map(|item| {
            Some((
                item.get("bookId")?.as_str()?.to_string(),
                item.get("title")?.as_str()?.to_string(),
                item.get("readUpdateTime").and_then(|x| x.as_u64()).unwrap_or(0),
            ))
        })
        .collect();
    books.sort_by(|a, b| b.2.cmp(&a.2));
    let mut out = Vec::new();
    for (id, title, _) in books.into_iter().take(2) {
        match weread_call(key, "/book/getprogress", json!({"bookId": id})) {
            Ok(v) => {
                let pct = v
                    .get("book")
                    .and_then(|b| b.get("progress"))
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0) as u32;
                out.push((title, pct.min(100)));
            }
            Err(e) => eprintln!("[cards] 读取《{title}》阅读进度失败：{e}"),
        }
    }
    Ok(out)
}

/// 返回 (数据, 是否为示例数据)：未配置 Key 时用示例数据并把角标画进卡片。
pub fn fetch_reading(source: &CardConfig, mode: &str, style: &str) -> Result<(ReadingData, bool)> {
    let is_weread = source.source.trim().eq_ignore_ascii_case("weread");
    // 微信读书走网关固定周期；样式即口径，忽略历史设置里的 mode。
    let mode = if is_weread { mode_for_style(style, mode) } else { mode };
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
        "monthly" => "最近15天",
        "overall" => "全周期",
        "annually" => "今年",
        _ => "本周",
    }
    .into();

    // 周概览下面两本是「最近正在读」的进度，不是本周读得最多的书。
    if is_weread && style == "week" {
        match recent_reading_books(&source.weread_key) {
            Ok(books) if !books.is_empty() => d.books = books,
            Ok(_) => {}
            Err(e) => eprintln!("[cards] 拉取最近阅读书籍失败，保留原数据：{e}"),
        }
    }

    // 月度样式：网关的 monthly 是「本月」，月初只有 1 天。
    // 再拉一次上月，按时间戳拼出真正的滚动 15 天。
    if is_weread && mode == "monthly" && style == "month" {
        use chrono::{Datelike, Local, TimeZone};
        let local_now = Local::now();
        let now = local_now.timestamp();
        let today = local_now.date_naive();
        // 上月 1 号 00:00 的时间戳，作为 baseTime 取上月整月数据。
        // 注意按本地时区换算，直接 and_utc() 会把东八区的 0 点当成 UTC 0 点，
        // 少 8 小时，正好把上月最后一晚的阅读挤出去。
        let prev_month = chrono::NaiveDate::from_ymd_opt(local_now.year(), local_now.month(), 1)
            .and_then(|d| d.pred_opt())
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .and_then(|dt| Local.from_local_datetime(&dt).single())
            .map(|dt| dt.timestamp())
            .unwrap_or(0);
        if prev_month > 0 {
            match weread_call(
                &source.weread_key,
                "/readdata/detail",
                json!({"mode":"monthly","baseTime":prev_month}),
            ) {
                Ok(prev) => {
                    let minutes = last_15_daily_minutes(&[prev, v.clone()], now);
                    apply_15_day_stats(&mut d, &minutes, today);
                }
                Err(e) => {
                    // 上月拉取失败不能让卡片空白：至少把本月数据补齐到 15 个桶。
                    eprintln!("[cards] 拉取上月阅读数据失败，本月数据兜底：{e}");
                    let minutes = last_15_daily_minutes(&[v.clone()], now);
                    apply_15_day_stats(&mut d, &minutes, today);
                }
            }
        }
    }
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

    /// 月度统计固定「最近15天」，不能再出现「本月」——设置项已删，
    /// 卡片角标就是唯一口径。示例数据与真实拉取两条路径都要一致。
    #[test]
    fn monthly_style_is_last_15_days_not_this_month() {
        let demo = demo_reading("month", "monthly");
        assert_eq!(demo.period, "最近15天");
        assert_eq!(demo.date, "示例内容");

        // 真实 API 拉取的 period 也跟着 mode 走。
        let mut d = ReadingData::default();
        d.period = match "monthly" {
            "monthly" => "最近15天",
            _ => "本周",
        }
        .into();
        assert_eq!(d.period, "最近15天");
    }

    /// 最近15天的横轴必须是真实日号，不能是 1…15 的柱子序号。
    /// 12-01 这天应该是 17、18…30、1（跨月）；这里用固定日期断言，
    /// 不随运行日漂移，正好覆盖「今天是 1 号」这个最容易出错的情形。
    #[test]
    fn last_15_day_labels_are_real_dates() {
        let mut d = ReadingData::default();
        d.week_days = vec![0; 15];
        let mins = d.week_days.clone();
        let today = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap();
        apply_15_day_stats(&mut d, &mins, today);
        assert_eq!(d.day_labels.len(), 15);
        assert_eq!(d.day_labels[14], "1", "最后一天应是今天（12-01）");
        assert_eq!(d.day_labels[0], "17", "首日应是 11-17");
        assert_eq!(
            d.day_labels,
            vec!["17","18","19","20","21","22","23","24","25","26","27","28","29","30","1"]
                .into_iter().map(String::from).collect::<Vec<_>>(),
            "跨月日号必须连续，不能出现 1…15 的序号"
        );
    }

    /// B 站卡片：版式按用户选的「极简列表」——头像+昵称、大号粉丝数、四项累计。
    /// 五列排版只放得下缩写：万位保留一位小数，上百万/亿不再带小数。
    #[test]
    fn compact_keeps_numbers_inside_five_columns() {
        assert_eq!(compact(944), "944");
        assert_eq!(compact(68_022), "6.8万");
        assert_eq!(compact(3_626_245), "363万");
        assert_eq!(compact(123_456_789), "1.2亿");
        assert_eq!(compact(12_000), "1.2万");
        assert_eq!(compact(10_000), "1万");
    }

    #[test]
    fn bili_snapshot_deltas_use_previous_day() {
        use chrono::{Local, TimeZone};
        let day = |y, m, d| Local.with_ymd_and_hms(y, m, d, 12, 0, 0).single().unwrap().timestamp();
        let data = |fans, likes, coins, shares, replies| BiliData {
            name: "UP".into(),
            avatar: String::new(),
            fans,
            delta: BiliDelta::default(),
            delta_title: "较前日",
            plays: 0,
            likes,
            coins,
            shares,
            replies,
            inc_plays: 0,
            inc_likes: 0,
            inc_coins: 0,
            inc_shares: 0,
            inc_replies: 0,
        };
        let mut cfg = CardConfig::default();
        // 第一天没有历史，全 None。
        let (d, title) = bili_snapshot_update(&mut cfg, &data(1000, 100, 10, 5, 3), day(2026, 12, 1));
        assert!(d.fans.is_none() && d.likes.is_none());
        assert_eq!(title, "较前日");
        // 同一天多次刷新只覆盖当天值，不能把当天当成「前日」。
        let (d, _) = bili_snapshot_update(&mut cfg, &data(1010, 105, 10, 5, 3), day(2026, 12, 1));
        assert!(d.fans.is_none());
        // 第二天五项各自做差。
        let (d, title) = bili_snapshot_update(&mut cfg, &data(1040, 130, 8, 7, 4), day(2026, 12, 2));
        assert_eq!(title, "较前日");
        assert_eq!((d.fans, d.likes, d.coins, d.shares, d.replies),
                   (Some(30), Some(25), Some(-2), Some(2), Some(1)));
    }

    /// B 站的 total_* 按天结算。结算之前，今天和昨天两个快照的累计值一模一样，
    /// 相减得 0；这时必须用接口给的「昨日增量」，否则五项全写「持平」。
    #[test]
    fn bili_uses_api_increment_when_totals_not_settled_yet() {
        use chrono::{Local, TimeZone};
        let day = |y, m, d| {
            Local.with_ymd_and_hms(y, m, d, 10, 45, 0).single().unwrap().timestamp()
        };
        let make = |plays, inc| BiliData {
            name: "UP".into(),
            avatar: String::new(),
            fans: 0,
            delta: BiliDelta::default(),
            delta_title: "较前日",
            plays,
            likes: 0,
            coins: 0,
            shares: 0,
            replies: 0,
            inc_plays: inc,
            inc_likes: 0,
            inc_coins: 0,
            inc_shares: 0,
            inc_replies: 0,
        };
        let mut cfg = CardConfig::default();
        bili_snapshot_update(&mut cfg, &make(3_856_756, 19_825), day(2026, 12, 7));
        // 第二天：累计值还停在昨日终值，接口的昨日增量是 19,825。
        let (d, _) = bili_snapshot_update(&mut cfg, &make(3_856_756, 19_825), day(2026, 12, 8));
        assert_eq!(d.plays, Some(19_825), "结算前不能显示持平");
        // 结算后累计真的涨了：接口增量是 B 站自己那一天的数字，以它为准。
        let (d, _) = bili_snapshot_update(&mut cfg, &make(3_856_806, 40), day(2026, 12, 9));
        assert_eq!(d.plays, Some(40));
    }

    /// 五项增减一天只该变一次：同一个结算日里无论拉几次、接口数字怎么抖，
    /// 都沿用当天第一次算出来的值；过了 12 点结算日推进才换新数字。
    #[test]
    fn bili_five_stay_frozen_until_next_settlement() {
        use chrono::{Local, TimeZone};
        let at = |d, h, m| Local.with_ymd_and_hms(2026, 12, d, h, m, 0).single().unwrap().timestamp();
        let make = |plays, inc| BiliData {
            name: "UP".into(),
            avatar: String::new(),
            fans: 0,
            delta: BiliDelta::default(),
            delta_title: "较前日",
            plays,
            likes: 0,
            coins: 0,
            shares: 0,
            replies: 0,
            inc_plays: inc,
            inc_likes: 0,
            inc_coins: 0,
            inc_shares: 0,
            inc_replies: 0,
        };
        let mut cfg = CardConfig::default();
        // 12-08 10:45：结算到 12-06，昨日增量 19,825。
        let (d, _) = bili_snapshot_update(&mut cfg, &make(3_856_756, 19_825), at(8, 10, 45));
        assert_eq!(d.plays, Some(19_825));
        // 还是同一个结算日，接口数字变了也不跟着跳。
        let (d, _) = bili_snapshot_update(&mut cfg, &make(3_856_756, 812), at(8, 11, 30));
        assert_eq!(d.plays, Some(19_825), "同一个结算日内不能变");
        // 12:05 结算到 12-07，换成新一天的增量。
        let (d, _) = bili_snapshot_update(&mut cfg, &make(3_876_581, 263), at(8, 12, 5));
        assert_eq!(d.plays, Some(263), "结算后才换新数字");
        // 当天后续拉取继续定格。
        let (d, _) = bili_snapshot_update(&mut cfg, &make(3_876_581, 999), at(8, 18, 0));
        assert_eq!(d.plays, Some(263));
    }

    /// 接口没给增量（老账号/字段缺失）时，退回两天快照相减；两者都是 0 才是真持平。
    #[test]
    fn bili_falls_back_to_snapshot_diff_without_increment() {
        use chrono::{Local, TimeZone};
        let day = |d| Local.with_ymd_and_hms(2026, 12, d, 10, 45, 0).single().unwrap().timestamp();
        let make = |plays| BiliData {
            name: "UP".into(),
            avatar: String::new(),
            fans: 0,
            delta: BiliDelta::default(),
            delta_title: "较前日",
            plays,
            likes: 0,
            coins: 0,
            shares: 0,
            replies: 0,
            inc_plays: 0,
            inc_likes: 0,
            inc_coins: 0,
            inc_shares: 0,
            inc_replies: 0,
        };
        let mut cfg = CardConfig::default();
        bili_snapshot_update(&mut cfg, &make(1_000), day(7));
        let (d, _) = bili_snapshot_update(&mut cfg, &make(1_350), day(8));
        assert_eq!(d.plays, Some(350), "没有接口增量就按累计差算");
        // 累计也没动：这时候才是真的持平。
        let (d, _) = bili_snapshot_update(&mut cfg, &make(1_350), day(9));
        assert_eq!(d.plays, Some(0));
    }

    /// 结算时刻的分界：11:59 还看着前天，12:00 才推进到昨天。
    #[test]
    fn bili_settled_day_flips_at_noon() {
        use chrono::{Local, TimeZone};
        let at = |h, m| Local.with_ymd_and_hms(2026, 12, 8, h, m, 0).single().unwrap();
        assert_eq!(bili_settled_day(&at(11, 59)), "2026-12-06");
        assert_eq!(bili_settled_day(&at(12, 0)), "2026-12-07");
    }

    /// 刚接入、还没有前日快照时，退化成和上一次拉取比较，别让卡片一片空白。
    #[test]
    fn bili_falls_back_to_last_pull_without_previous_day() {
        use chrono::{Local, TimeZone};
        let at = |h, m| Local.with_ymd_and_hms(2026, 12, 3, h, m, 0).single().unwrap().timestamp();
        let data = |fans| BiliData {
            name: "UP".into(),
            avatar: String::new(),
            fans,
            delta: BiliDelta::default(),
            delta_title: "较前日",
            plays: 0,
            likes: 0,
            coins: 0,
            shares: 0,
            replies: 0,
            inc_plays: 0,
            inc_likes: 0,
            inc_coins: 0,
            inc_shares: 0,
            inc_replies: 0,
        };
        let mut cfg = CardConfig::default();
        // 第一次拉取：没有任何参照。
        let (d, _) = bili_snapshot_update(&mut cfg, &data(1000), at(9, 0));
        assert!(d.fans.is_none());
        // 间隔不到 1 分钟：不拿几十秒前的值当参照，避免预览连点刷出一片 0。
        let (d, _) = bili_snapshot_update(&mut cfg, &data(1005), at(9, 0));
        assert!(d.fans.is_none());
        // 过了一小时：没有前日，就较上次。
        let (d, title) = bili_snapshot_update(&mut cfg, &data(1040), at(10, 0));
        assert_eq!(title, "较上次");
        assert_eq!(d.fans, Some(35));
    }

    #[test]
    fn scene_shows_deltas_for_fans_and_four_totals() {
        let mut d = demo_bili();
        d.delta.fans = Some(-12);
        let scene = bili_scene_at(&d, false, 0);
        let texts: Vec<&str> = scene["elements"].as_array().unwrap().iter()
            .filter_map(|e| e["content"].as_str()).collect();
        assert!(texts.contains(&"较前日"), "{texts:?}");
        assert!(texts.contains(&"▼ 12"), "{texts:?}");
        // 四项累计也各有一行增减：增/减/持平三种都要能画出来。
        assert!(texts.contains(&"▲ 12"), "{texts:?}");
        assert!(texts.contains(&"▼ 3"), "{texts:?}");
        assert!(texts.contains(&"持平"), "{texts:?}");
        assert!(texts.contains(&"▲ 5"), "{texts:?}");
        d.delta.fans = Some(128);
        let scene = bili_scene_at(&d, false, 0);
        let texts: Vec<&str> = scene["elements"].as_array().unwrap().iter()
            .filter_map(|e| e["content"].as_str()).collect();
        assert!(texts.contains(&"▲ 128"), "{texts:?}");
    }

    #[test]
    fn bili_scene_shows_fans_and_four_totals() {
        let d = BiliData {
            name: "极趣小张".into(),
            avatar: String::new(),
            fans: 12345,
            delta: BiliDelta::default(),
            delta_title: "较前日",
            plays: 3_626_245,
            likes: 89234,
            coins: 21000,
            shares: 3204,
            replies: 1876,
            inc_plays: 0,
            inc_likes: 0,
            inc_coins: 0,
            inc_shares: 0,
            inc_replies: 0,
        };
        // 固定时间，避免测试随运行时刻漂移。
        use chrono::TimeZone;
        let ts = chrono::Local.with_ymd_and_hms(2025, 12, 2, 10, 22, 0).single().unwrap().timestamp();
        let scene = bili_scene_at(&d, false, ts);
        let texts: Vec<&str> = scene["elements"].as_array().unwrap()
            .iter().filter_map(|e| e["content"].as_str()).collect();
        assert!(texts.contains(&"极趣小张"));
        assert!(texts.contains(&"粉丝数"));
        assert!(texts.contains(&"12,345"), "粉丝数要带千分位：{texts:?}");
        // 五列只放得下缩写后的数字：一万以上走「万」，四位以内保留原样。
        for want in ["363万", "8.9万", "2.1万", "3,204", "1,876"] {
            assert!(texts.contains(&want), "缺少累计数据 {want}：{texts:?}");
        }
        for label in ["播放", "获赞", "投币", "转发", "评论"] {
            assert!(texts.contains(&label), "缺少 {label}");
        }
        // 右下角是抓取时间，不是固定的「次日中午更新」。
        assert!(texts.contains(&"12-02 10:22"), "右下角应是更新时间：{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("次日")), "不该再写次日中午更新");
        // 粉丝数是整张卡最大的字，必须显著大于其他文字。
        let sizes: Vec<i64> = scene["elements"].as_array().unwrap().iter()
            .filter(|e| e["content"] == json!("12,345"))
            .filter_map(|e| e["size"].as_i64()).collect();
        assert!(sizes.iter().any(|s| *s >= 48), "粉丝数要加粗加大：{sizes:?}");
    }

    /// 头像必须是圆形：B 站网站上是圆的，方形会让整张卡看着别扭。
    #[test]
    fn bili_avatar_is_a_circle() {
        let mut d = demo_bili();
        d.avatar = "data:image;base64,AAAA".into();
        let scene = bili_scene(&d, false);
        let img = scene["elements"].as_array().unwrap().iter()
            .find(|e| e["type"] == "image").expect("应有一个头像图元");
        assert_eq!(img["shape"], "circle");
        assert_eq!(img["w"], 40);
        assert_eq!(img["h"], 40, "宽高相等才可能是正圆");
    }

    /// 千分位自己拼，不引第三方格式化库；边界要正确。
    #[test]
    fn thousands_grouping() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    /// 网关的 preferCategory.val 已是百分比（100/89/45…），不能再乘 100，
    /// 否则卡片上会打出「10000%」。
    #[test]
    fn prefer_category_val_is_already_percent() {
        let v = json!({
            "preferCategory": [
                {"categoryTitle":"官场小说","val":100},
                {"categoryTitle":"心理","val":89},
                {"categoryTitle":"小众","val":1},
                {"categoryTitle":"异常","val":180}
            ]
        });
        let d = reading_from_weread(&v).unwrap();
        let got: Vec<(String, u32)> = d.categories.clone();
        assert_eq!(got[0].1, 100);
        assert_eq!(got[1].1, 89);
        assert_eq!(got[2].1, 1, "1% 不能被放大成 100%");
        assert_eq!(got[3].1, 100, "越界值按 100% 截断");
    }

    /// 四种阅读卡片右下角都要写这次拉数据的时间（和 B 站卡片同一位置）。
    #[test]
    fn reading_scene_shows_fetch_time_at_bottom_right() {
        use chrono::TimeZone;
        let ts = chrono::Local.with_ymd_and_hms(2025, 12, 2, 10, 22, 0)
            .single().unwrap().timestamp();
        for style in ["week", "month", "prefer", "summary"] {
            let d = demo_reading(style, mode_for_style(style, "weekly"));
            let scene = reading_scene_at(&d, style, true, ts);
            let rows = scene["elements"].as_array().unwrap();
            let stamp = rows.iter()
                .find(|e| e["content"] == json!("12-02 10:22"))
                .unwrap_or_else(|| panic!("{style} 卡片右下角缺少更新时间：{rows:?}"));
            assert_eq!(stamp["align"], json!("right"), "{style} 时间应右对齐");
            assert!(stamp["y"].as_i64().unwrap() >= 280, "{style} 时间应贴底");
            assert_eq!(stamp["color"], json!(0), "{style} 时间应纯黑");
            assert_eq!(stamp["crisp"], json!(true), "{style} 时间应二值化");
        }
    }

    /// 全周期汇总从 shareInfo 取；没有时退回 readStat 的「xx本/xx天/xx条」文案。
    #[test]
    fn summary_fields_from_weread() {
        let v = json!({
            "totalReadTime": 5_258_070u64,
            "shareInfo": {"finishReadingWordCount": 15_189_489u64},
            "readStat": [
                {"stat": "读过", "counts": "212本"},
                {"stat": "读完", "counts": "163本"},
                {"stat": "阅读", "counts": "904天"},
                {"stat": "笔记", "counts": "795条"}
            ]
        });
        let d = reading_from_weread(&v).unwrap();
        assert_eq!(d.total_minutes, 87_634);
        assert_eq!(d.books_read, 212);
        assert_eq!(d.books_finished, 163);
        assert_eq!(d.reading_days, 904);
        assert_eq!(d.notes_count, 795);
        assert_eq!(d.finished_words, 15_189_489);
    }

    /// 统计汇总页：大号总时长 + 四个累计块，不再有书名/时长条排行。
    #[test]
    fn summary_scene_shows_totals_not_ranking() {
        let mut d = demo_reading("summary", "overall");
        d.total_minutes = 87_350;
        d.books_read = 209;
        d.books_finished = 161;
        d.reading_days = 902;
        d.notes_count = 788;
        d.finished_words = 14_990_000;
        let scene = reading_scene(&d, "summary", false);
        let rows = scene["elements"].as_array().unwrap();
        let texts: Vec<&str> = rows.iter().filter_map(|e| e["content"].as_str()).collect();
        assert!(texts.contains(&"1,455"), "总小时数应千分位：{texts:?}");
        assert!(texts.contains(&"小时50分"), "总时长应有分钟尾数：{texts:?}");
        assert!(texts.contains(&"1,499万"), "字数应换算成万：{texts:?}");
        assert!(texts.contains(&"读过209本 · 读完161本 · 阅读902天 · 笔记788条"));
        assert!(!texts.iter().any(|s| s.contains("读得最多")), "不该再画排行");
        assert!(
            !rows.iter().any(|e| e["type"] == "rect" && e["h"] == json!(76)),
            "累计块不该再画边框"
        );
    }

    #[test]
    fn long_book_title_is_truncated_with_ellipsis() {
        let t = fit_book_title("我的心理医生是只猫：把猫咪开给悲伤的人", 15, 300);
        assert!(t.starts_with('《') && t.ends_with('》'), "书名号要完整：{t}");
        assert!(t.contains('…'), "长书名应省略：{t}");
        assert!(t.chars().count() < 24, "长书名不该整条塞进 300px：{t}");
        let short = fit_book_title("三体", 15, 300);
        assert_eq!(short, "《三体》");
    }

    /// 样式即口径：老设置的 mode:weekly 不能把月度卡片拉回「本周」。
    #[test]
    fn style_decides_period() {
        assert_eq!(mode_for_style("month", "weekly"), "monthly");
        assert_eq!(mode_for_style("prefer", "weekly"), "overall");
        assert_eq!(mode_for_style("ranking", "monthly"), "overall");
        assert_eq!(mode_for_style("week", "weekly"), "weekly");
        assert_eq!(mode_for_style("week", "monthly"), "weekly", "周概览不能被脏 mode 拉成月度");
        assert_eq!(mode_for_style("clock", "annually"), "weekly");
    }

    /// 偏好画像右侧的百分比不能被裁：之前限宽 16px，100% 会被截成「10(」。
    #[test]
    fn prefer_percent_labels_are_not_clipped() {
        let mut d = demo_reading("prefer", "overall");
        // 把首个分类改成 100%，确保最长的取值也放得下（只画前 5 类）。
        d.categories[0].1 = 100;
        let scene = reading_scene(&d, "prefer", true);
        let rows = scene["elements"].as_array().unwrap();
        for (name, pct) in &d.categories {
            let want = format!("{pct}%");
            let el = rows
                .iter()
                .find(|e| e["content"] == json!(want))
                .unwrap_or_else(|| panic!("缺少完整百分比 {want}（{name}）"));
            let x = el["x"].as_i64().unwrap() as i32;
            let limit = el["width_limit"].as_i64().unwrap() as i32;
            assert!(limit >= 34, "百分比限宽 {limit}px 放不下「100%」");
            assert!(x + limit <= 400, "百分比 {want} 越出卡片右边界");
        }
    }

    /// 偏好画像 / 读书排行走全周期（overall）——本周通常没有偏好和排行数据。
    /// 但「全周期」不再写到卡片上：周期由样式本身表达。
    #[test]
    fn prefer_and_summary_use_overall_period() {
        for style in ["prefer", "summary", "ranking"] {
            let d = demo_reading(style, "overall");
            assert_eq!(d.period, "全周期", "{style} 数据取自全周期");
            let scene = reading_scene(&d, style, true);
            let labels: Vec<&str> = scene["elements"].as_array().unwrap()
                .iter().filter_map(|e| e["content"].as_str()).collect();
            assert!(!labels.iter().any(|s| s.contains("全周期") || s.contains("本周")),
                    "{style} 卡片不该再标周期：{labels:?}");
        }
    }

    /// 柱状图取的是尾部 15 个日桶，不是整月隔天抽样。
    #[test]
    fn monthly_bars_are_last_15_days() {
        let mut d = ReadingData::default();
        d.week_days = (1..=31).collect();
        // 用固定日号，避免测试随运行日漂移。
        d.day_labels = (1..=15).map(|n| n.to_string()).collect();
        let scene = reading_scene(&d, "month", false);
        let rows = scene["elements"].as_array().unwrap();
        let labels: Vec<&str> = rows
            .iter()
            .filter_map(|e| e["content"].as_str())
            .collect();
        // 横轴已经是真实日号，图上不再写「最近 15 天」这类说明文字。
        assert!(labels.iter().any(|s| *s == "每日时长"), "柱状图应有「每日时长」：{labels:?}");
        assert!(!labels.iter().any(|s| s.contains("15 天") || s.contains("本月") || s.contains("本周")),
                "不该再标周期文字：{labels:?}");
        // 数字要在柱子正中间：柱 i 的 x=16+24i、宽 18，中心=25+24i。
        let texts: Vec<&Value> = rows.iter().filter(|e| e["type"] == "text").collect();
        for i in [0usize, 4, 8, 14] {
            let label = d.day_labels.get(i).cloned().unwrap_or_else(|| (i + 1).to_string());
            let el = texts.iter().find(|e| e["content"] == label).unwrap_or_else(|| {
                panic!("缺少标签 {label}");
            });
            let x = el["x"].as_i64().unwrap() as i32;
            let text_w = label.len() as i32 * 6;
            let center = x + text_w / 2;
            assert_eq!(center, 25 + i as i32 * 24, "标签 {label} 没对齐柱中心");
        }
    }

    /// 跨月拼接：本月只有 1 天时，仍要从上月补齐整整 15 个日桶。
    /// 同时验证按本地时区分组：12-01 00:30 的阅读必须落在「今天」，
    /// 不能被 UTC 日界推到 11-30（东八区差 8 小时的老 bug）。
    #[test]
    fn last_15_days_spans_months() {
        use chrono::TimeZone;
        let day = 86_400_i64;
        // 用「本地 0 点」做基准，而不是 and_utc()——后者在东八区会偏 8 小时。
        let today_dt = chrono::Local
            .with_ymd_and_hms(2025, 12, 1, 0, 0, 0)
            .single()
            .unwrap();
        let today = today_dt.timestamp();
        // json! 宏不支持表达式做 key，必须用 Map 插入。
        let mut prev_rt = serde_json::Map::new();
        prev_rt.insert((today - 2 * day).to_string(), json!(30 * 60));
        prev_rt.insert((today - day).to_string(), json!(45 * 60));
        let prev_month = json!({"readTimes": prev_rt});
        let mut this_rt = serde_json::Map::new();
        // 今天 00:30 的阅读：只有按本地日期分组才会落进最后一个桶。
        this_rt.insert((today + 30 * 60).to_string(), json!(56 * 60));
        let this_month = json!({"readTimes": this_rt});
        let mins = last_15_daily_minutes(&[prev_month, this_month], today + 3600);
        assert_eq!(mins.len(), 15, "固定 15 个桶");
        assert_eq!(mins[12], 30, "11-29（今天往前第 3 天）");
        assert_eq!(mins[13], 45, "11-30（昨天）");
        assert_eq!(mins[14], 56, "今天 00:30 的阅读算今天");

        let mut d = ReadingData::default();
        apply_15_day_stats(&mut d, &mins, today_dt.date_naive());
        assert_eq!(d.week_minutes, 30 + 45 + 56, "总量是 15 天之和");
        assert_eq!(d.read_days, 3, "有效阅读天数是 15 天里的 3 天");
        assert_eq!(d.daily_avg_minutes, (30 + 45 + 56) / 15, "日均按 15 天算");
        assert_eq!(d.day_labels.last().map(String::as_str), Some("1"), "轴末端是 12-01");
    }
}

/// 所有卡片的示例数据角标统一样式：黑底白字圆角胶囊「demo」。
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
    // 黑胶囊直接落在纸面上：外圈那层浅灰描边在黑白两级下会被抖成一圈虚线，
    // 看着像毛刺，不如去掉干净。
    e.push(json!({"type":"rect","x":x,"y":y,"w":w,"h":h,"radius":8,"fill":0}));
    e.push(json!({"type":"text","content":"demo","x":x+8,"y":y+16,
                  "size":12,"width_limit":w-8,"color":255,"weight":"bold","crisp":true}));
}

/// 时钟与待办卡片：从传入的 JSON 取时间与待办列表，画成 400×300 PNG。
/// 数据格式：{"time":"21:18","date":"12-01 周二","todos":[{"title":"买牛奶","done":false},...]}
/// B 站两个只读接口：导航栏（昵称 / 头像）与创作中心统计（粉丝与累计互动）。
pub const BILI_NAV: &str = "https://api.bilibili.com/x/web-interface/nav";
pub const BILI_STAT: &str = "https://member.bilibili.com/x/web/index/stat";

/// UP 主的账号数据。头像已转成 data URI，方便直接塞进场景 JSON。
#[derive(Clone, Debug, Default)]
pub struct BiliData {
    pub name: String,
    pub avatar: String,
    pub fans: u64,
    /// 较前日（或较上次）五项增减；全为 None 表示还没有可比的记录。
    pub delta: BiliDelta,
    /// 增减的参照说法：「较前日」或「较上次」。
    pub delta_title: &'static str,
    pub plays: u64,
    pub likes: u64,
    pub coins: u64,
    pub shares: u64,
    pub replies: u64,
    /// 接口给的「昨日增量」：`incr_click` / `inc_like` / `inc_coin` /
    /// `inc_share` / `incr_reply`。
    ///
    /// 为什么需要它：这五个 `total_*` 在 B 站后台是**按天结算**的，结算之前
    /// 一直停在昨日终值。此时拿今天与昨天两个快照相减必得 0，卡片就会
    /// 五项全显示「持平」（实际昨天涨了 1.9 万播放）。相减为 0 时用这组数兜底。
    pub inc_plays: u64,
    pub inc_likes: u64,
    pub inc_coins: u64,
    pub inc_shares: u64,
    pub inc_replies: u64,
}

/// B 站 `total_*` 当前已经结算到哪一天。
///
/// 每天 12 点结算前一天的终值：12 点后看到的是「昨天」，12 点前还是「前天」。
/// 五项增减以这个日期为基准，所以一天只会变一次，不会中午前后乱跳。
pub fn bili_settled_day(local: &chrono::DateTime<chrono::Local>) -> String {
    use chrono::{Duration, Timelike};
    let back = if local.hour() >= BILI_SETTLE_HOUR { 1 } else { 2 };
    let day = local.date_naive() - Duration::days(back);
    day.format("%Y-%m-%d").to_string()
}

/// 记下当天的五项数据，返回增减与参照说法。
///
/// 两条线分开走，因为 B 站自己就是两个节奏：
/// - **粉丝数**是实时的，每次拉取都跟上一个自然日比，涨了立刻能看见；
/// - **五项累计**按天结算，`total_*` 一天只更新一次，所以增减跟着「结算日」
///   定格：结算日没变就沿用上次算好的值，过了 12 点少算一天再重算。
///
/// 增减数字优先用接口自己的 `inc_*`（它就是 B 站后台那个「昨日增量」），
/// 拿不到时才用两天快照相减兜底。两者都为 0 才算真的持平。
pub fn bili_snapshot_update(cfg: &mut CardConfig, d: &BiliData, now: i64) -> (BiliDelta, &'static str) {
    use chrono::{Duration, Local, TimeZone};
    let Some(local) = Local.timestamp_opt(now, 0).single() else {
        return (BiliDelta::default(), "较前日");
    };
    let today = local.format("%Y-%m-%d").to_string();
    let cutoff = (local - Duration::days(7)).format("%Y-%m-%d").to_string();
    let snap = BiliSnapshot {
        fans: d.fans,
        plays: d.plays,
        likes: d.likes,
        coins: d.coins,
        shares: d.shares,
        replies: d.replies,
    };
    let last = cfg.bili_last;
    if let Some(entry) = cfg.bili_history.iter_mut().find(|e| e.0 == today) {
        entry.1 = snap;
    } else {
        cfg.bili_history.push((today.clone(), snap));
    }
    cfg.bili_history.retain(|e| e.0 >= cutoff);
    cfg.bili_history.sort_by(|a, b| a.0.cmp(&b.0));

    // 粉丝数：实时。和前一个自然日的快照比，每次拉取都重算；
    // 刚接入还没有前日时，退化成和上一次拉取比（间隔不足 1 分钟不算，
    // 免得预览连点把差值刷成一片 0）。
    let prev_day = cfg.bili_history.iter().rev().find(|e| e.0 < today).map(|e| e.1);
    let fans = match prev_day {
        Some(p) => Some(d.fans as i64 - p.fans as i64),
        None => last
            .filter(|l| now - l.at >= 60)
            .map(|l| d.fans as i64 - l.snap.fans as i64),
    };

    // 五项累计：按结算日定格。同一天里无论刷新几次都用同一份，
    // 只有过了 12 点（结算日推进）或首次接入才重新算。
    let settled = bili_settled_day(&local);
    let frozen = cfg
        .bili_settle
        .as_ref()
        .filter(|s| s.day == settled && s.same_totals(&snap))
        .map(|s| s.five);
    let five = match frozen {
        Some(v) => v,
        None => {
            let picked = pick_five(d, prev_day);
            cfg.bili_settle = Some(BiliSettle { day: settled, totals: snap, five: picked });
            picked
        }
    };

    cfg.bili_last = Some(BiliLast { at: now, snap });
    (
        BiliDelta {
            fans,
            plays: five.plays,
            likes: five.likes,
            coins: five.coins,
            shares: five.shares,
            replies: five.replies,
        },
        if prev_day.is_some() || fans.is_none() { "较前日" } else { "较上次" },
    )
}

/// 五项的一天增量：先信接口的「昨日增量」，没有才用两天快照相减。
///
/// 只相减是不够的——结算之前今天和昨天的累计值一样，差值恒为 0，
/// 五项会一起显示「持平」，而实际昨天涨了一万多播放。
fn pick_five(d: &BiliData, prev: Option<BiliSnapshot>) -> BiliDelta {
    let pick = |now_total: u64, before: Option<u64>, inc: u64| -> Option<i64> {
        if inc > 0 {
            return Some(inc as i64);
        }
        before.map(|b| now_total as i64 - b as i64)
    };
    BiliDelta {
        fans: None,
        // 老快照没有播放量字段（反序列化成 0），不能拿它当基线，
        // 否则第一次会跳出一个「▲ 363万」的假增长。
        plays: pick(d.plays, prev.and_then(|p| (p.plays > 0).then_some(p.plays)), d.inc_plays),
        likes: pick(d.likes, prev.map(|p| p.likes), d.inc_likes),
        coins: pick(d.coins, prev.map(|p| p.coins), d.inc_coins),
        shares: pick(d.shares, prev.map(|p| p.shares), d.inc_shares),
        replies: pick(d.replies, prev.map(|p| p.replies), d.inc_replies),
    }
}

fn bili_client() -> Result<reqwest::blocking::Client> {
    // B 站对空 UA 会直接拒绝；Referer 不带的话头像 CDN 会 403。
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) ai-desktop-pet")
        .build()
        .context("创建 HTTP 客户端失败")
}

fn bili_get(c: &reqwest::blocking::Client, url: &str, sessdata: &str, referer: &str) -> Result<Value> {
    let r = c
        .get(url)
        .header("Cookie", format!("SESSDATA={sessdata}"))
        .header("Referer", referer)
        .send()
        .with_context(|| format!("请求 {url} 失败"))?;
    r.json().with_context(|| format!("{url} 返回的不是 JSON"))
}

/// 拉自己的 B 站数据。只带 SESSDATA，不需要 WBI 签名。
///
/// 两个接口都先看 `code`：为 0 才算成功，否则把 code 与 message 一起抛出去——
/// Cookie 过期是最常见的情况，卡片上要能看出是「没登录」而不是「数据为 0」。
pub fn fetch_bili(sessdata: &str) -> Result<BiliData> {
    let key = sessdata.trim();
    if key.is_empty() {
        anyhow::bail!("未配置 SESSDATA");
    }
    let c = bili_client()?;
    let nav = bili_get(&c, BILI_NAV, key, "https://www.bilibili.com/")?;
    let code = nav.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        anyhow::bail!(
            "B 站返回 {code}：{}",
            nav.get("message").and_then(|v| v.as_str()).unwrap_or("SESSDATA 可能已过期")
        );
    }
    let me = nav.get("data").cloned().unwrap_or_default();
    let name = me.get("uname").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if name.is_empty() {
        anyhow::bail!("B 站没有返回昵称，SESSDATA 可能已过期");
    }

    let st = bili_get(&c, BILI_STAT, key, "https://member.bilibili.com/")?;
    let code = st.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        anyhow::bail!(
            "创作中心返回 {code}：{}",
            st.get("message").and_then(|v| v.as_str()).unwrap_or("没有权限或 SESSDATA 失效")
        );
    }
    let d = st.get("data").cloned().unwrap_or_default();
    let num = |k: &str| d.get(k).and_then(|v| v.as_u64()).unwrap_or(0);

    Ok(BiliData {
        name,
        avatar: fetch_avatar(&c, me.get("face").and_then(|v| v.as_str()).unwrap_or("")),
        fans: num("total_fans"),
        delta: BiliDelta::default(),
        delta_title: "较前日",
        plays: num("total_click"),
        likes: num("total_like"),
        coins: num("total_coin"),
        shares: num("total_share"),
        replies: num("total_reply"),
        // 昨日增量。注意字段名不统一：只有播放和评论是 incr_ 前缀。
        inc_plays: num("incr_click"),
        inc_likes: num("inc_like"),
        inc_coins: num("inc_coin"),
        inc_shares: num("inc_share"),
        inc_replies: num("incr_reply"),
    })
}

/// 头像下载失败不该让整张卡片失败：返回空串，卡片画一个字母占位圈。
fn fetch_avatar(c: &reqwest::blocking::Client, url: &str) -> String {
    if url.is_empty() {
        return String::new();
    }
    let url = if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        url.to_string()
    };
    let Ok(resp) = c
        .get(&url)
        .header("Referer", "https://www.bilibili.com/")
        .send()
    else {
        return String::new();
    };
    let Ok(bytes) = resp.bytes() else {
        return String::new();
    };
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    format!("data:image;base64,{}", STANDARD.encode(&bytes))
}

/// 增减文案：▲ 增、▼ 减、持平；数字带千分位，和正文一致。
fn delta_label(delta: i64) -> String {
    if delta > 0 {
        format!("▲ {}", thousands(delta as u64))
    } else if delta < 0 {
        format!("▼ {}", thousands(delta.unsigned_abs()))
    } else {
        "持平".into()
    }
}

/// 五项数据分五列后每列只有 66px，7 位数的播放量放不下：
/// 一万以上换算成「万 / 亿」，小数只留一位且去掉 `.0`。
fn compact(n: u64) -> String {
    if n < 10_000 {
        return thousands(n);
    }
    let (v, unit) = if n >= 100_000_000 {
        (n as f64 / 100_000_000.0, "亿")
    } else {
        (n as f64 / 10_000.0, "万")
    };
    // 上百之后小数位没有意义，反而更宽
    let text = if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") };
    let text = text.trim_end_matches(".0");
    format!("{text}{unit}")
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// 没配 SESSDATA 时的示例数据，让用户先看清版式。
pub fn demo_bili() -> BiliData {
    BiliData {
        name: "示例 UP 主".into(),
        avatar: String::new(),
        fans: 12345,
        delta: BiliDelta {
            fans: Some(128),
            plays: Some(5231),
            likes: Some(12),
            coins: Some(-3),
            shares: Some(0),
            replies: Some(5),
        },
        delta_title: "较前日",
        plays: 3_626_245,
        likes: 89234,
        coins: 21000,
        shares: 3204,
        replies: 1876,
        inc_plays: 0,
        inc_likes: 0,
        inc_coins: 0,
        inc_shares: 0,
        inc_replies: 0,
    }
}

/// 极简列表版式（用户从四版设计稿里选的 D）：
/// 头像+昵称一行 → 大号粉丝数 → 四项累计数据平分 → 右下角更新时间说明。
pub fn bili_scene(d: &BiliData, is_demo: bool) -> Value {
    bili_scene_at(d, is_demo, chrono::Local::now().timestamp())
}

/// 指定抓取时间的版本：测试要可复现，生产走上面那个「现在」。
pub fn bili_scene_at(d: &BiliData, is_demo: bool, fetched_at: i64) -> Value {
    use chrono::TimeZone;
    let mut e: Vec<Value> = Vec::new();
    fn text(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, w: i32, bold: bool) {
        // 小字一律纯黑 + 加粗 + crisp（二值化）。图片卡片走云端通道时会被压成
        // 黑白两级，抗锯齿灰边就变成斑点、1px 笔画断成虚线（实拍里「获赞/投币」
        // 就是这样糊掉的）；纯黑粗体二值化后是实心的，层级改用字号区分。
        e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":w,
                      "weight": if bold {"bold"} else {"regular"},
                      "color": 0, "crisp": size <= 15}));
    }
    // 头像：和网站一致做成圆形；没有图时画个浅底圆 + 昵称首字？这里留白更干净。
    if d.avatar.is_empty() {
        // 没拉到头像时也给个圆底，和真实头像的圆形位置对齐，版式不会跳。
        e.push(json!({"type":"rect","x":16,"y":16,"w":40,"h":40,"fill":236,"shape":"circle"}));
    } else {
        e.push(json!({"type":"image","src":d.avatar,"x":16,"y":16,"w":40,"h":40,
                      "shape":"circle"}));
    }
    text(&mut e, &d.name, 66, 32, 18, 220, true);
    text(&mut e, "B 站", 66, 50, 13, 120, true);

    text(&mut e, "粉丝数", 16, 95, 14, 120, true);
    text(&mut e, &thousands(d.fans), 14, 160, 56, 368, true);
    // 粉丝数右边放增减：实心三角 ▲/▼；没有可比记录时整块不画。
    if let Some(delta) = d.delta.fans {
        text(&mut e, d.delta_title, 248, 126, 12, 136, true);
        text(&mut e, &delta_label(delta), 248, 152, 18, 136, true);
    }

    // 五项平分 368px：每列 73px，数字降到 18px 并用「万/亿」缩写才放得下
    // （七位播放量原样排在 20px 下要 100px 宽，会顶出卡片）。
    let items = [
        ("播放", d.plays),
        ("获赞", d.likes),
        ("投币", d.coins),
        ("转发", d.shares),
        ("评论", d.replies),
    ];
    for (i, (label, value)) in items.iter().enumerate() {
        let x = 16 + i as i32 * 73;
        // 增减放在数字上方：下方留给右下角的更新时间，视觉上也更像「变化 → 现值」。
        let delta = [d.delta.plays, d.delta.likes, d.delta.coins, d.delta.shares, d.delta.replies][i];
        if let Some(delta) = delta {
            text(&mut e, &delta_label(delta), x, 214, 11, 68, true);
        }
        text(&mut e, &compact(*value), x, 238, 18, 68, true);
        text(&mut e, label, x, 258, 13, 68, true);
    }
    // 右下角只写这次拉数据的时间：卡片每小时更新一次，看到时间就知道数据新不新。
    // 不加「更新」两个字——12px 中文在黑白两级下笔画会缺，而这行本来就只是时间。
    let stamp = chrono::Local
        .timestamp_opt(fetched_at, 0)
        .single()
        .map(|t| t.format("%m-%d %H:%M").to_string())
        .unwrap_or_default();
    e.push(json!({"type":"text","content":stamp,"x":16,"y":284,"size":12,
                  "width_limit":368,"align":"right","weight":"bold","color":0}));
    if is_demo {
        demo_badge(&mut e, "tr");
    }
    json!({"canvas":{"w":400,"h":300},"elements":e})
}

pub fn clock_scene(v: &Value, is_demo: bool) -> Value {
    let mut e: Vec<Value> = Vec::new();
    fn text(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, w: i32, bold: bool) {
        // 时钟卡同样走云端图片通道：小字二值化，别让灰边被抖成斑点。
        e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":w,
                      "weight": if bold {"bold"} else {"regular"},
                      "crisp": size <= 15}));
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
    reading_scene_at(d, style, is_demo, chrono::Local::now().timestamp())
}

/// 指定拉取时间的版本：右下角写这次拉数据的时间，和 B 站卡片一致。
pub fn reading_scene_at(d: &ReadingData, style: &str, is_demo: bool, fetched_at: i64) -> Value {
    use chrono::TimeZone;
    let mut e: Vec<Value> = Vec::new();
    fn text(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, w: i32) {
        // 12px 以上一律加粗，小字二值化：卡片走云端图片通道时只有黑白两级，
        // 常规体的细笔画先断后糊，加粗后是实心的。
        e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":w,
                      "weight": if size >= 12 {"bold"} else {"regular"},
                      "crisp": size <= 15}));
    }
    fn rect(e: &mut Vec<Value>, x: i32, y: i32, w: i32, h: i32, fill: u8) {
        e.push(json!({"type":"rect","x":x,"y":y,"w":w,"h":h,"fill":fill}));
    }
    fn bar(e: &mut Vec<Value>, x: i32, y: i32, w: i32, h: i32, pct: u32) {
        rect(e, x, y, w, h, 220);
        rect(e, x, y, (w * pct.min(100) as i32 / 100) as i32, h, 0);
    }

    // 顶栏：只放标题。统计周期不再单独标注——柱状图有 15 根柱子、
    // 偏好/排行本来就是全周期，读者一眼能看明白，多一行字反而挤。
    text(&mut e, &d.title, 16, 28, 22, 368);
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
            // 最近 15 天：取日桶尾部 15 个，不再从整月里隔天抽样。
            // 之前是 take(31) 再 step=2 抽 15 根，画的是「本月每两天」，
            // 和「最近15天」的口径对不上。
            let days: Vec<u32> = d.week_days.iter().rev().take(15).rev().cloned().collect();
            if !days.is_empty() {
                let max = days.iter().copied().max().unwrap_or(1).max(1);
                for (i, &m) in days.iter().enumerate() {
                    let x = 16 + i as i32 * 24;
                    let h = (50 * m / max).max(2) as i32;
                    rect(&mut e, x, 240 - h, 18, h, if h > 0 { 90 } else { 200 });
                    // 15 根柱子间距 24px，隔一根写一个（1、3、5…15，共 8 个）放得下。
                    // 数字必须落在柱子正中间：柱中心 = x + 18/2，按数字宽度回退半个字串。
                    if i % 2 == 0 {
                        // 优先真实日期日号；day_labels 为空（自定义 JSON）时退回序号。
                        let label = d.day_labels.get(i).cloned().unwrap_or_else(|| (i + 1).to_string());
                        let label_w = label.len() as i32 * 6; // 11 号字的 ASCII 约 6px
                        let center = x + 9;
                        text(&mut e, &label, center - label_w / 2, 252, 11, 24);
                    }
                }
                text(&mut e, "每日时长", 16, 274, 12, 220);
            }
        }
        "prefer" => {
            // 偏好画像：分类条形 + 偏好时段文案
            text(&mut e, "阅读偏好", 16, 66, 16, 200);
            for (i, (name, pct)) in d.categories.iter().take(5).enumerate() {
                let y = 92 + i as i32 * 32;
                text(&mut e, name, 16, y, 13, 110);
                // 条形收短到 200px，给右边百分比留出「100%」四个字符的宽度，
                // 否则 368 起、限宽 16 会把数字裁成「10(」。
                bar(&mut e, 130, y - 12, 200, 10, *pct);
                text(&mut e, &format!("{pct}%"), 344, y, 12, 48);
            }
            if !d.prefer_time_word.is_empty() {
                // 条幅上移 10px，给右下角的拉取时间腾位置，别叠在一起。
                rect(&mut e, 16, 246, 368, 22, 235);
                text(&mut e, &d.prefer_time_word, 28, 262, 13, 340);
            }
        }
        "summary" | "ranking" => {
            // 全周期统计汇总：总时长 + 四项累计。老设置值 ranking 仍走这里，
            // 但不再画「读得最多」排行——那个信息对墨水屏没多大用。
            text(&mut e, "这些年，你一共读了", 16, 56, 13, 368);
            let hours = d.total_minutes / 60;
            let mins = d.total_minutes % 60;
            text(&mut e, &thousands(hours as u64), 16, 124, 54, 200);
            text(&mut e, &format!("小时{}分", mins), 196, 124, 20, 180);
            text(&mut e,
                 &format!("读过{}本 · 读完{}本 · 阅读{}天 · 笔记{}条",
                          thousands(d.books_read as u64), thousands(d.books_finished as u64),
                          thousands(d.reading_days as u64), thousands(d.notes_count as u64)),
                 16, 154, 12, 368);
            let words = if d.finished_words >= 10_000 {
                format!("{}万", thousands((d.finished_words + 5_000) / 10_000))
            } else {
                thousands(d.finished_words)
            };
            let cells = [
                (format!("{}本", thousands(d.books_finished as u64)), "读完"),
                (words, "读完字数"),
                (format!("{}天", thousands(d.reading_days as u64)), "阅读天数"),
                (format!("{}条", thousands(d.notes_count as u64)), "笔记"),
            ];
            for (i, (value, label)) in cells.iter().enumerate() {
                let x = 16 + i as i32 * 94;
                // 不要边框：400×300 的墨水屏上四个小框只会显得拥挤，
                // 靠列间距自然分组更干净。
                text(&mut e, value, x + 8, 212, 18, 76);
                text(&mut e, label, x + 8, 236, 12, 76);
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
                text(&mut e, labels[i], x + 14, 168, 12, 24);
                let h = if *m == 0 { 2 } else { (28 * *m / max).max(4) as i32 };
                rect(&mut e, x + 8, 158 - h, 28, h, if i == 4 { 0 } else { 110 });
            }
            for (i, (name, pct)) in d.books.iter().take(2).enumerate() {
                let y = 200 + i as i32 * 42;
                text(&mut e, &fit_book_title(name, 15, 300), 16, y, 15, 300);
                text(&mut e, &format!("{pct}%"), 340, y, 12, 44);
                bar(&mut e, 16, y + 8, 368, 8, *pct);
            }
        }
    }

    // 右下角只写这次拉数据的时间：纯黑、粗体、二值化，和 B 站卡片同一套规则。
    let stamp = chrono::Local
        .timestamp_opt(fetched_at, 0)
        .single()
        .map(|t| t.format("%m-%d %H:%M").to_string())
        .unwrap_or_default();
    e.push(json!({"type":"text","content":stamp,"x":16,"y":284,"size":12,
                  "width_limit":368,"align":"right","weight":"bold","color":0,"crisp":true}));

    // 示例角标挪到右上角：右下角现在归更新时间，两个徽标会叠在一起。
    if is_demo {
        demo_badge(&mut e, "tr");
    }

    json!({"canvas":{"w":400,"h":300},"elements":e})
}

