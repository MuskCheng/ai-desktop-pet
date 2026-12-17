use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Working,
    Waiting,
    Done,
    Error,
    Stopped,
    /// 任务被用户主动打断（豆包推送 interrupted；WorkBuddy 的取消仍用 Stopped）。
    /// 独立成态是为了让后台能单独配置文案与角标，不污染「已停止」的语义。
    Interrupted,
    Unknown,
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "正在工作",
            Self::Waiting => "等你处理",
            Self::Done => "任务完成",
            Self::Error => "遇到问题",
            Self::Stopped => "已停止",
            Self::Interrupted => "已打断",
            Self::Unknown => "状态待确认",
        }
    }
    /// 状态配置键，Web 后台自定义文案用。
    pub fn key(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Error => "error",
            Self::Stopped => "stopped",
            Self::Interrupted => "interrupted",
            Self::Unknown => "unknown",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "working" | "work" | "running" => Some(Self::Working),
            "waiting" | "ask" => Some(Self::Waiting),
            "done" | "completed" | "complete" | "success" => Some(Self::Done),
            "error" | "failed" | "fail" => Some(Self::Error),
            "stopped" | "stop" | "cancelled" | "canceled" => Some(Self::Stopped),
            "interrupted" | "interrupt" | "aborted" => Some(Self::Interrupted),
            "unknown" | "idle" => Some(Self::Unknown),
            _ => None,
        }
    }
    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Error | Self::Stopped | Self::Interrupted
        )
    }
    /// 是否算「有任务在跑」：前台排序只认这两种。
    pub fn active(self) -> bool {
        matches!(self, Self::Working | Self::Waiting)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Event {
    pub task_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    pub seq: u64,
    pub status: Status,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub agent: String,
    /// 本轮最后一条助手回复的纯文本，只用于完成页的「翻页看总结」。
    ///
    /// 刻意 `skip`：正文绝不写进 `state.json`（那是要长期留在磁盘上的）。
    /// 它只在内存里活一轮，守护重启后从会话记录重新取；关闭总结时压根不填。
    #[serde(default, skip)]
    pub summary: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Task {
    pub event: Event,
    pub source: String,
    pub updated_at: i64,
    pub stale: bool,
}
impl Task {
    /// 用于同屏排序的最后活动时间：优先活跃任务，否则终态时间。
    pub fn last_active(&self) -> i64 {
        self.updated_at
    }
    pub fn label(&self) -> &'static str {
        if self.status() == Status::Waiting && self.event.detail.starts_with("权限审批") {
            "等待权限审批"
        } else {
            self.status().label()
        }
    }
    pub fn status(&self) -> Status {
        if self.stale && !self.event.status.terminal() {
            Status::Unknown
        } else {
            self.event.status
        }
    }
    pub fn key(&self) -> String {
        format!("{}:{}", self.source, self.event.task_id)
    }
}
/// 单个 Agent 的外显配置：名字、徽章、宠物造型、是否显示。
///
/// `source` 是稳定身份（`workbuddy` / `doubao`），名字只是文案，
/// 用户可以在 Web 后台改而不影响跟随逻辑。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AgentProfile {
    /// 屏上显示的 Agent 名称。
    pub name: String,
    /// 该 Agent 的宠物造型 id（sprite::Skin）。
    pub skin: String,
    /// 是否参与同屏显示。关掉后该 Agent 的任务仍进模型，只是不上屏。
    pub enabled: bool,
    /// 用户在外观页拖拽出来的皮肤顺序。空表示按图鉴默认顺序。
    #[serde(default)]
    pub skin_order: Vec<String>,
}

impl Default for AgentProfile {
    fn default() -> Self {
        Self {
            name: String::new(),
            skin: default_pet_skin(),
            enabled: true,
            skin_order: Vec::new(),
        }
    }
}

/// 显示字段开关：抗闪烁与省空间都靠它。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct FieldFlags {
    pub quip: bool,
    pub context: bool,
    pub summary_hint: bool,
}

impl Default for FieldFlags {
    fn default() -> Self {
        Self {
            quip: true,
            context: true,
            summary_hint: true,
        }
    }
}

/// 状态与提示文案覆盖。键为 `Status::key()`，未覆盖的用内置默认。
pub type LabelOverrides = std::collections::BTreeMap<String, String>;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub follow_enabled: bool,
    pub animation: bool,
    pub stale_minutes: u32,
    pub sound_enabled: bool,
    pub volume: u8,
    /// 当前 Buddy 造型 id（sprite::Skin）。老 state.json 没这个字段，
    /// `default_pet_skin` 让它退回像素喵，升级不会把画面换成别的猫。
    ///
    /// 仍是 WorkBuddy 的默认造型；多 Agent 后 per-agent 的 `agents[].skin`
    /// 优先，这一项只在对应 Agent 没配皮肤时兜底，保证老用户升级画面不变。
    #[serde(default = "default_pet_skin")]
    pub pet_skin: String,
    /// 任务完成后是否允许在设备上翻看总结。
    ///
    /// 这一项要读会话里最后一条助手回复的**正文**，与「只取元数据」的默认边界
    /// 不同，所以做成可关：关掉后连读取都不做，屏幕只停在「任务完成」。
    #[serde(default = "default_true")]
    pub summary_enabled: bool,
    /// 每个 Agent 的外显配置。空 map 表示沿用内置默认。
    #[serde(default)]
    pub agents: std::collections::BTreeMap<String, AgentProfile>,
    /// 用户在「Agent 与外观」页拖拽出来的顺序。空表示按使用权重自动排。
    #[serde(default)]
    pub agent_order: Vec<String>,
    /// 状态文案覆盖。
    #[serde(default)]
    pub labels: LabelOverrides,
    /// 显示字段开关。
    #[serde(default)]
    pub fields: FieldFlags,
    /// 完成记录超过这么多分钟还没有新任务，就从同屏布局里撤掉。
    /// 有其它 Agent 在跑时，结束的那只立即让位；这条宽限只作用于闲置屏上的旧完成记录。
    /// 0 表示不隐藏。
    #[serde(default = "default_hide_minutes")]
    pub agent_hide_minutes: u32,
}

fn default_true() -> bool {
    true
}

fn default_pet_skin() -> String {
    // 星芽喵是 WorkBuddy 的新默认形象（2026-12-04）。
    "sprout".into()
}

fn default_hide_minutes() -> u32 {
    10
}

/// 内置 Agent 默认配置。Web 后台第一次打开时会把这份写进 state.json。
pub fn default_agent_profile(source: &str) -> AgentProfile {
    let (name, skin) = match source {
        "workbuddy" => ("WorkBuddy", "pixel"),
        "doubao" => ("豆包工作", "doubao"),
        // opencode 有自己的一套形象（小码）：图标轮廓 + 终端屏，不再借猫。
        // 2026-12-05 起默认换成第二套「码耳」（圆头耳机 + 屏幕脸），
        // 小码退到它后面——图鉴里也是码耳排第一。
        "opencode" => ("opencode", "opencode-bot"),
        // DSH 是目前唯一「自带形象」的第四个 Agent：一头小鲸鱼
        // （墨水屏的灵感本来就是一页安静的水面，鲸鱼和小豆小码也不撞形）。
        "dsh" => ("DeepSeek Harness", "whale"),
        other => (other, "pixel"),
    };
    // 组内默认顺序：用户拖过的 `skin_order` 优先；没拖过就用这里。
    // opencode 两只造型里，码耳（默认）排在小码前面。
    let skin_order: Vec<String> = match source {
        "opencode" => vec!["opencode-bot".into(), "opencode".into()],
        _ => Vec::new(),
    };
    AgentProfile {
        name: name.into(),
        skin: skin.into(),
        enabled: true,
        skin_order,
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            follow_enabled: true,
            animation: true,
            stale_minutes: 15,
            sound_enabled: true,
            volume: 90,
            pet_skin: default_pet_skin(),
            summary_enabled: true,
            agents: std::collections::BTreeMap::new(),
            agent_order: Vec::new(),
            labels: std::collections::BTreeMap::new(),
            fields: FieldFlags::default(),
            agent_hide_minutes: default_hide_minutes(),
        }
    }
}

impl Settings {
    /// 取某 Agent 的展示配置：没配过就用内置默认；WorkBuddy 没配过时
    /// 沿用老的 `pet_skin`，这样升级不会把画面换成别的猫。
    ///
    /// 皮肤还要过一遍归属校验：豆包只有「豆包芽」，WorkBuddy 是其余六套。
    /// 手工改过 state.json、或老版本留下的越界组合在这里就地纠正，
    /// 否则屏幕上会出现「豆包顶着一只猫」这种认错人的画面。
    pub fn agent(&self, source: &str) -> AgentProfile {
        let mut p = self
            .agents
            .get(source)
            .cloned()
            .unwrap_or_else(|| default_agent_profile(source));
        if source == "workbuddy" && !self.agents.contains_key(source) {
            p.skin = self.pet_skin.clone();
        }
        let ok = crate::sprite::Skin::parse(&p.skin).is_some_and(|s| s.fits(source));
        if !ok {
            p.skin = default_agent_profile(source).skin;
        }
        // 老 state.json 里 `skin_order` 是空数组（那时还没有默认顺序），
        // 直接沿用会让码耳又掉到小码后面。这里用内置默认顺序补上；
        // 用户真正拖拽过的顺序是非空的，不会被覆盖。
        if p.skin_order.is_empty() {
            p.skin_order = default_agent_profile(source).skin_order;
        }
        p
    }

    /// 取状态文案：后台覆盖优先，否则内置默认。
    pub fn label(&self, status: Status) -> String {
        self.labels
            .get(status.key())
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| status.label().into())
    }
}
#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct Model {
    #[serde(default)]
    pub cache_version: u32,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub settings: Settings,
    /// 当前展示会话的上下文占用（已用 / 窗口），来自 WorkBuddy 的
    /// workbuddy.db `session_usage.used/size`——本地精确可读、实时更新，
    /// 比手填的云端积分余额可靠，也直接决定「还能聊多久」。
    #[serde(default)]
    pub ctx_used: Option<u32>,
    #[serde(default)]
    pub ctx_size: Option<u32>,
    /// opencode 当前会话累计消耗的 token。和 ctx_used 分开存：WorkBuddy 每拍
    /// 都会重写 ctx_used，混用会被清掉；这里只由 opencode 采样更新。
    #[serde(default)]
    pub opencode_tokens: Option<u32>,
    /// opencode 界面右侧 Context 的口径：当前会话已用的输入 token / 窗口大小。
    /// 和 `opencode_tokens`（五项累计）分开：左下角要的是这个百分比，不是总量。
    #[serde(default)]
    pub opencode_ctx_used: Option<u32>,
    #[serde(default)]
    pub opencode_ctx_size: Option<u32>,
    /// DSH 当前会话累计消耗的 token（四项相加）。和上面三组分开存的原因一样：
    /// 三个采样器各写各的，混用会互相清掉对方的数。
    #[serde(default)]
    pub dsh_tokens: Option<u32>,
    /// DSH 的上下文占用：`contextPressure.surfaceTokens` / `contextWindow`。
    /// 口径是「当前这一页上下文有多大」，不是整场累计，和 opencode 那个百分比同源。
    #[serde(default)]
    pub dsh_ctx_used: Option<u32>,
    #[serde(default)]
    pub dsh_ctx_size: Option<u32>,
    /// 设备电量百分比（0~100）。守护进程每 60 秒查一次 `device.status()` 写入；
    /// `None` 表示还没连上设备或固件不报电量，页面右上角就不画电池图标。
    #[serde(default)]
    pub device_battery: Option<u8>,
    /// 设备是否正在充电（`device.status().charging`），与 `device_battery` 同时刷新；
    /// 为 true 时电量图标左侧画一个小闪电。
    #[serde(default)]
    pub device_charging: bool,
    /// 底部花絮短语。优先用推送时刻从 WorkBuddy 界面读到的真花絮
    /// （见 `set_live_quip`）；读不到时退回内置短语池轮换。
    #[serde(default)]
    pub quip: String,
    #[serde(skip)]
    pub selected: Option<String>,
    /// 正在翻看第几页总结。`None` = 正常主界面。
    ///
    /// 与 `selected` 一样只活在内存里：设备断开、守护重启后回到主界面，
    /// 不会因为上次停在第 3 页而看不见「任务完成」。
    #[serde(skip)]
    pub summary_page: Option<usize>,
    #[serde(skip)]
    pub demo: Option<Status>,
    /// 同屏演示：`--demo-multi` 注入的是两条**真任务形状**的样例，
    /// 不走 `demo` 那条替换逻辑，但顶栏仍要标「演示」，否则配图会被当成真实状态。
    #[serde(skip)]
    pub demo_badge: bool,
}

/// 拟人花絮短语池。只取动作中的幽默状态，不碰任务内容。
const QUIPS: [&str; 16] = [
    "正在搜肠刮肚，肚子已经刮完了",
    "正在绞尽脑汁，汁水四溅",
    "正在翻箱倒柜找思路",
    "正在脑内疯狂充电",
    "正在敲锣打鼓跑代码",
    "正在低头猛干，勿扰",
    "正在翻阅祖传笔记",
    "正在和 bug 斗智斗勇",
    "正在给思路抛光打蜡",
    "正在榨干最后一点脑力",
    "正在闭关修炼，请勿打扰",
    "正在灵光乍现的边缘试探",
    "正在搬运思想的砖",
    "正在苦思冥想，香火勿断",
    "正在整理脑内书架",
    "正在给灵感浇水",
];

/// 轮换一条与当前不同的短语。用纳秒做伪随机即可——没必要引入 rand。
fn next_quip(current: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(0);
    let mut idx = nanos % QUIPS.len();
    if QUIPS[idx] == current {
        idx = (idx + 1) % QUIPS.len();
    }
    QUIPS[idx].to_string()
}

/// 花絮短语池（测试与文档用）。
pub fn quip_pool() -> &'static [&'static str] {
    &QUIPS
}

/// 花絮在 400×300 画面上只占右下角一条（11 号字、约 214px 宽），
/// 超过 18 个汉字就会顶到左边的上下文占用标签上。
const QUIP_MAX_CHARS: usize = 20;

/// 压到一行的宽度内；超长时截断加省略号，而不是任由它撞到左边的标签。
fn fit_quip(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= QUIP_MAX_CHARS {
        return chars.into_iter().collect();
    }
    let mut out: String = chars[..QUIP_MAX_CHARS - 1].iter().collect();
    out.push('…');
    out
}
fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b))
}
pub fn clean(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(max)
        .collect()
}
pub const TASKS_PER_PAGE: usize = 4;

/// 主卡换人需要新任务领先这么多秒。两个会话并行时各自每几秒写一条记录，
/// 时间差一直很小；只有对方确实领先一大截（自己长时间没动）才值得换屏。
const FOCUS_HYSTERESIS: i64 = 120;

/// 后台未确认标注：豆包界面上读不到这个会话了，但状态还写着「在跑」。
/// 屏幕照旧显示「正在工作」就是撒谎，加这个尾巴说明清楚。
pub const UNCONFIRMED_SUFFIX: &str = " · 未确认";

/// 后台读数最多保留这么久。超过就当这条记录已经没法核实，交给闲置退场规则。
pub const UNCONFIRMED_SECS: i64 = 30 * 60;

/// 同屏展示的一行 Agent：聚合该来源下所有未终结的任务，
/// 并记住最近一次终态用于角标常驻（方案 B：直到该 Agent 开新任务才清）。
#[derive(Clone, Debug)]
pub struct AgentLine {
    pub source: String,
    pub name: String,
    pub skin: String,
    /// 该 Agent 是否在跑（Working / Waiting）。决定上下排序。
    pub active: bool,
    /// 既没有活跃任务、也没有历史终态：显示「空闲」而不是「状态待确认」。
    pub idle: bool,
    /// 展示状态：有活跃任务取最热的，否则取最近终态。
    pub status: Status,
    /// 该来源下所有活跃任务（最多 3 条，同屏全显示不轮播）。
    pub tasks: Vec<Task>,
    /// 最近终态任务（角标常驻用；开新任务时自动被活跃任务取代）。
    pub last_terminal: Option<Task>,
    /// 展示标题：活跃任务取第一条，否则取终态任务标题。
    pub title: String,
}

impl AgentLine {
    /// 角标文案：空闲时明确写「空闲」；其余后台自定义优先，否则内置状态名。
    /// 只剩「后台未确认」这一类读数时，改写成「后台运行」——画面必须承认
    /// 这个会话现在不在界面上，不能替它继续声称「正在工作」。
    pub fn label_text(&self, settings: &Settings) -> String {
        if self.idle {
            "空闲".into()
        } else if self.status == Status::Working
            && !self.tasks.is_empty()
            && self
                .tasks
                .iter()
                .all(|t| t.event.detail.ends_with(UNCONFIRMED_SUFFIX))
        {
            "后台运行".into()
        } else {
            settings.label(self.status)
        }
    }
}

impl Model {
    /// 页面右上角电量显示状态：(百分比, 是否在充电)。还没读到电量时为 `None`。
    pub fn battery_state(&self) -> Option<(u8, bool)> {
        self.device_battery.map(|p| (p, self.device_charging))
    }

    /// 重建一次派生的跟随缓存（沿用上游迁移语义）；外部 Agent 事件与设置保留。
    /// 版本 2：轮次 ID 改为时间戳格式（-u<ts>），旧的序号式 ID（-t<N>）全部作废，
    /// 否则尾读重数后的新事件会被旧任务的 seq 挡在门外。
    pub fn migrate_cache(&mut self) -> bool {
        if self.cache_version < 2 {
            self.tasks.retain(|t| t.source != "workbuddy");
            self.cache_version = 2;
        }
        // v3：旧版只有全局 pet_skin。把它搬进 workbuddy 的 per-agent 配置，
        // 老用户升级后宠物造型不变；豆包用内置默认的镜头喵。
        let migrated = self.cache_version < 3;
        if migrated {
            self.cache_version = 3;
            if !self.settings.agents.contains_key("workbuddy") {
                let mut p = default_agent_profile("workbuddy");
                p.skin = self.settings.pet_skin.clone();
                self.settings.agents.insert("workbuddy".into(), p);
            }
        }
        migrated
    }

    pub fn apply(&mut self, mut event: Event, source: &str, at: i64) -> Result<bool> {
        if !valid_id(&event.task_id) || event.seq == 0 {
            bail!("task_id 须为字母、数字或 -_: .，seq 须大于 0")
        }
        if event.title.trim().is_empty()
            || event.title.chars().count() > 120
            || event.detail.chars().count() > 240
            || event.agent.chars().count() > 40
        {
            bail!("任务标题不能为空，标题/详情/Agent 名称最多 120/240/40 个字符")
        }
        event.title = clean(event.title.trim(), 120);
        event.detail = clean(&event.detail, 240);
        event.agent = clean(&event.agent, 40);
        if event.title.is_empty() {
            bail!("任务标题无有效字符")
        }
        // 记录旧状态：花絮只在状态真正变了才换。同一个「等你处理」每 2 秒
        // 被重复上报（等待期间事件持续产生）时，换花絮会让整屏反复刷新。
        let task_id = event.task_id.clone();
        let before = self
            .tasks
            .iter()
            .find(|t| t.source == source && t.event.task_id == task_id)
            .map(|t| t.status());
        if let Some(t) = self
            .tasks
            .iter_mut()
            .find(|t| t.source == source && t.event.task_id == event.task_id)
        {
            if event.seq < t.event.seq {
                return Ok(false);
            }
            if event.seq == t.event.seq {
                // 同一条记录被重新推导（守护重启后的全新扫描）：记录本身没变，
                // 但派生字段可能变了——最典型的是会话标题在会话中途被重新生成，
                // 重新扫描才第一次读到；总结正文同理（它不落盘，重启后第一拍
                // 才有机会补进来）。内容有变就更新文案，完全一致才去重。
                if event.status != t.event.status {
                    return Ok(false);
                }
                let text_changed = event.title != t.event.title || event.detail != t.event.detail;
                let summary_changed =
                    !event.summary.is_empty() && event.summary != t.event.summary;
                if !text_changed && !summary_changed {
                    return Ok(false);
                }
                t.event.title = event.title;
                t.event.detail = event.detail;
                if summary_changed {
                    t.event.summary = event.summary;
                }
                return Ok(true);
            }
            // 会话文件会把上一轮的完成记录延迟补写进下一轮（实测存在）：
            // terminal 任务随后收到更新的非终态事件时必须复活，否则整轮从此静默。
            // 只有「终态改终态」仍然拒绝，外部 Agent 乱报完成态不受影响。
            if t.event.status.terminal() && event.status.terminal() {
                bail!("任务已结束且新事件也是终态；新任务请使用新的 task_id")
            }
            *t = Task {
                event,
                source: source.into(),
                updated_at: at,
                stale: false,
            };
        } else {
            self.tasks.push(Task {
                event,
                source: source.into(),
                updated_at: at,
                stale: false,
            });
        }
        self.tasks
            .sort_by_key(|t| std::cmp::Reverse((t.updated_at, t.event.seq)));
        self.tasks.truncate(100);
        // 状态真的变了才换花絮：同一状态的心跳/等待重复上报不再改动画面。
        if before != Some(self.status_of(&task_id, source)) {
            self.quip = next_quip(&self.quip);
        }
        Ok(true)
    }

    /// 把一条会话从跟随里整条移除（如被识别为定时任务类型）：
    /// 该会话的所有轮次一并退场，正在上屏的也会立刻让位。
    /// 返回是否真的删掉了东西，调用方据此决定要不要刷新画面。
    pub fn forget_session(&mut self, source: &str, thread_id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| {
            !(t.source == source && t.event.thread_id.as_deref() == Some(thread_id))
        });
        if self.tasks.len() != before {
            // 选中项可能指向被移除的任务，留着会让翻页行为悬空。
            let selected_gone = self
                .selected
                .as_ref()
                .is_some_and(|key| self.tasks.iter().all(|t| &t.key() != key));
            if selected_gone {
                self.selected = None;
            }
            true
        } else {
            false
        }
    }

    /// 按 task_id 查当前状态（花絮轮换判定用）。
    fn status_of(&self, task_id: &str, source: &str) -> Status {
        self.tasks
            .iter()
            .find(|t| t.source == source && t.event.task_id == task_id)
            .map(|t| t.status())
            .unwrap_or(Status::Unknown)
    }

    /// 把推送时刻从 WorkBuddy 界面读到的真花絮写上屏。
    ///
    /// 只保留拟人短句本身（去掉「准备中」前缀，超长截断），返回画面是否变了。
    /// 读界面的活由 `uia` 模块负责，这里只做落库判定，便于单测。
    pub fn set_live_quip(&mut self, quip: &str) -> bool {
        let quip = fit_quip(quip.trim());
        // 与池里短语同一标准：至少像个短句，别把空白/分隔符顶上去。
        if quip.chars().count() < 4 || !quip.chars().any(|c| c.is_alphabetic()) {
            return false;
        }
        if self.quip == quip {
            return false;
        }
        self.quip = quip;
        true
    }
    pub fn visible(&self, now: i64) -> Vec<Task> {
        let mut tasks: Vec<_> = self
            .tasks
            .iter()
            .filter(|t| t.source != "workbuddy" || self.settings.follow_enabled)
            .cloned()
            .collect();
        tasks.sort_by_key(|t| std::cmp::Reverse((t.updated_at, t.event.seq)));
        for t in &mut tasks {
            // 时钟回拨/脏数据：比「现在」还晚的记录不能当刚发生。机器重启时系统时间
            // 可能短暂跳错，那几拍写下的 updated_at 就成了未来时间——它永远「新鲜」，
            // 于是一直算在跑，设备再也等不到可以交还的那一刻。
            if t.updated_at > now + 60 {
                t.stale = true;
            }
            // 等待用户处理的这一条不算「陈旧」：它不会自己往前走，但它仍然有效——
            // 屏幕要一直停在「等你确认」，不能过 15 分钟就变成「状态待确认」，
            // 更不能因此被交还设备。陈旧只用来降级那些没人管的工作态。
            if t.event.status != Status::Waiting
                && now.saturating_sub(t.updated_at) > self.settings.stale_minutes as i64 * 60
            {
                t.stale = true;
            }
        }
        tasks
    }
    /// 每个聊天只保留最新一轮；旧的未结束轮次不得并排显示为并行工作。
    pub fn live(&self, now: i64) -> Vec<Task> {
        let mut seen = std::collections::HashSet::new();
        self.visible(now)
            .into_iter()
            .filter(|t| {
                if t.source == "workbuddy" {
                    if let Some(id) = &t.event.thread_id {
                        if !seen.insert(id.clone()) {
                            return false;
                        }
                    }
                }
                true
            })
            .collect()
    }
    pub fn running(&self, now: i64) -> Vec<Task> {
        let mut tasks: Vec<_> = self
            .live(now)
            .into_iter()
            .filter(|t| matches!(t.status(), Status::Working | Status::Waiting))
            .collect();
        // Heartbeats and waiting transitions must not move a task between rows.
        tasks.sort_by(|a, b| {
            (
                &a.source,
                a.event.thread_id.as_ref().unwrap_or(&a.event.task_id),
            )
                .cmp(&(
                    &b.source,
                    b.event.thread_id.as_ref().unwrap_or(&b.event.task_id),
                ))
        });
        tasks
    }
    /// 自动跟随「该显示的那一条」：已经上屏的任务只要还活着就不换人。
    ///
    /// 两个会话并行时（比如这边在跑、另一个项目也在跑），每来一条新记录
    /// `updated_at` 都会往后走，若每帧重算「最新的那个」，主卡就会几秒一换，
    /// 水墨屏跟着反复刷新。这里只在当前这条结束、消失时才重新挑一条。
    pub fn auto_focus(&mut self, now: i64) {
        let active = self.running(now);
        if active.is_empty() {
            return;
        }
        let best = active
            .iter()
            .filter(|t| t.status() == Status::Working)
            .max_by_key(|t| t.updated_at)
            .or_else(|| active.iter().max_by_key(|t| t.updated_at));
        let Some(best) = best else {
            return;
        };
        if let Some(key) = &self.selected {
            if let Some(cur) = active.iter().find(|t| &t.key() == key) {
                // 只有新任务明显更「热」才换人：两个会话交替写记录时，
                // 时间差只有几秒，换人就是来回闪屏。
                if best.updated_at.saturating_sub(cur.updated_at) <= FOCUS_HYSTERESIS {
                    return;
                }
            }
        }
        self.selected = Some(best.key());
    }

    /// 演示任务：只活在内存里，供 `preview --demo` / `push --demo` 调版式。
    pub fn demo_task(status: Status, now: i64) -> Task {
        Task {
            event: Event {
                task_id: "demo".into(),
                thread_id: None,
                seq: 1,
                status,
                title: "整理今天的待办".into(),
                detail: "状态演示，不代表真实任务".into(),
                agent: "演示".into(),
                summary: "这是一段演示用的任务总结：打开新会话，把今天的待办按优先级排好，先做影响面最大的两件，剩下的放进明天的清单。".into(),
            },
            source: "demo".into(),
            updated_at: now,
            stale: false,
        }
    }

    pub fn current(&self, now: i64) -> Option<Task> {
        if let Some(status) = self.demo {
            return Some(Self::demo_task(status, now));
        }
        let active = self.running(now);
        let tasks = if active.len() > 1 {
            active
        } else {
            self.visible(now)
        };
        if let Some(key) = &self.selected {
            if let Some(t) = tasks.iter().find(|t| &t.key() == key) {
                return Some(t.clone());
            }
        }
        let tasks = self.live(now);
        // 有人正在干活就显示它（最新的那一轮）；没人干活时才让位给等待确认的。
        // 旧顺序把 Waiting 无条件排在 Working 前面，一条几分钟前就处理完的等待
        // 会长期霸屏，看起来像「宠物不跟了」——实测设备一直停在别的会话的
        // 「等你处理」，而这边正常在跑。
        tasks
            .iter()
            .filter(|t| t.status() == Status::Working)
            .max_by_key(|t| t.updated_at)
            .or_else(|| {
                tasks
                    .iter()
                    .filter(|t| t.status() == Status::Waiting)
                    .max_by_key(|t| t.updated_at)
            })
            .or_else(|| tasks.first())
            .cloned()
    }
    /// 按 source 聚合出同屏的 Agent 行。
    ///
    /// 排序只有一条规则：**有任务在跑的 Agent 在上**（与 OS 窗口焦点无关）。
    /// 两个都在跑时按最近更新时间；都不跑时按固定顺序 workbuddy → doubao → 其他。
    /// 关闭的 Agent 不出现在结果里，但任务仍留在模型中。
    pub fn agent_lines(&self, now: i64) -> Vec<AgentLine> {
        let visible = self.visible(now);
        let mut sources: Vec<String> = vec![
            "workbuddy".into(),
            "doubao".into(),
            "opencode".into(),
            "dsh".into(),
        ];
        for t in &visible {
            if !sources.contains(&t.source) {
                sources.push(t.source.clone());
            }
        }
        let mut lines = Vec::new();
        for source in sources {
            let profile = self.settings.agent(&source);
            if !profile.enabled {
                continue;
            }
            // 演示模式：把合成任务放进 WorkBuddy 卡，其余 Agent 保持空闲，
            // 这样 `preview --demo` 仍是「一只在跑、一只在旁边」的真实观感。
            let mut mine: Vec<Task> = if let (Some(status), "workbuddy") = (self.demo, source.as_str()) {
                vec![Self::demo_task(status, now)]
            } else {
                visible
                    .iter()
                    .filter(|t| t.source == source)
                    .cloned()
                    .collect()
            };
            // 同一会话只留最新一轮，避免旧轮次把同屏撑满。
            let mut seen = std::collections::HashSet::new();
            mine.retain(|t| {
                match &t.event.thread_id {
                    Some(id) => seen.insert(id.clone()),
                    None => true,
                }
            });
            // 等确认的那条永远排第一：屏幕一次只画三条，它要是被挤到第四条，
            // 用户只看得到「正在工作」，根本不知道该回哪条去确认；排第一之后
            // 行状态也跟着变成「等你处理」，和真实情况一致。
            // 其余仍按时间倒序，避免心跳把它们换来换去。
            let order = |t: &Task| {
                (
                    t.status() != Status::Waiting,
                    std::cmp::Reverse((t.updated_at, t.event.seq)),
                )
            };
            mine.sort_by_key(order);
            // 豆包共用一个窗口：界面上只读得到当前标签那一个会话，所以正常活跃行
            // 只留一条；另一条留给「后台未确认」——它曾经读到在跑、切走后读不到了，
            // 标着未确认继续占一行，让屏幕别假装那是当前会话。
            let active_limit = if source == "doubao" { 2 } else { 3 };
            let mut active: Vec<Task> = mine
                .iter()
                // 陈旧下来的工作态不再上屏（等待确认例外：球还在用户这边）；
                // 后台未确认的记录按自己的 30 分钟窗口算，不受普通 stale 一刀切。
                .filter(|t| {
                    if !t.status().active() {
                        return false;
                    }
                    if t.event.detail.ends_with(UNCONFIRMED_SUFFIX) {
                        return now.saturating_sub(t.updated_at) <= UNCONFIRMED_SECS;
                    }
                    !(t.stale && t.status() != Status::Waiting)
                })
                .take(active_limit)
                .cloned()
                .collect();
            // 活跃任务内部固定按「等确认优先、其余按时间倒序」，避免心跳把它们换来换去。
            active.sort_by_key(order);
            let last_terminal = mine
                .iter()
                .find(|t| t.status().terminal())
                .cloned();
            let Some(first) = active.first() else {
                // 没有在跑 / 等确认的任务：只留一条完成记录兜底（总结入口还要靠它），
                // 彻底没有记录的 Agent 不占行。完成记录放太久也退场，别在闲置屏上挂着旧账。
                let Some(last) = last_terminal.clone() else {
                    continue;
                };
                let hide_after = i64::from(self.settings.agent_hide_minutes) * 60;
                if hide_after > 0 && now - last.updated_at > hide_after {
                    continue;
                }
                let terminal_title = last.event.title.clone();
                lines.push(AgentLine {
                    source,
                    name: profile.name,
                    skin: profile.skin,
                    active: false,
                    idle: true,
                    status: last.status(),
                    tasks: Vec::new(),
                    last_terminal: Some(last),
                    title: terminal_title,
                });
                continue;
            };
            let status = first.status();
            let title = first.event.title.clone();
            lines.push(AgentLine {
                source,
                name: profile.name,
                skin: profile.skin,
                active: true,
                idle: false,
                status,
                tasks: active,
                last_terminal,
                title,
            });
        }
        // 有至少一只 Agent 在干活时，其它已经结束的 Agent 不挂在屏上占地方——
        // 一只在跑就只显示这一只。都没在跑时，完成记录留着给总结入口和完成角标。
        let any_active = lines.iter().any(|l| l.active);
        if any_active {
            lines.retain(|l| l.active);
        }
        // 前台优先；同级按最后活动时间；都没任务时固定顺序。
        lines.sort_by(|a, b| {
            b.active
                .cmp(&a.active)
                .then_with(|| {
                    let ta = a.tasks.first().map(|t| t.last_active());
                    let tb = b.tasks.first().map(|t| t.last_active());
                    tb.cmp(&ta)
                })
                .then_with(|| {
                    let order = |s: &str| match s {
                        "workbuddy" => 0u8,
                        "doubao" => 1,
                        "opencode" => 2,
                        "dsh" => 3,
                        _ => 4,
                    };
                    order(&a.source).cmp(&order(&b.source))
                })
        });
        lines
    }

    /// 当前任务是否需要用户回电脑处理（等待选择）。
    pub fn needs_action(&self, now: i64) -> bool {
        self.current(now)
            .map(|t| t.status() == Status::Waiting)
            .unwrap_or(false)
    }
    pub fn cycle(&mut self, step: i32, now: i64) {
        self.demo = None;
        // 单个活跃任务时上下键无事可做：翻到历史任务只会让人困惑。
        let active = self.running(now);
        if active.len() <= 1 {
            return;
        }
        if active.len() > TASKS_PER_PAGE {
            let page = self
                .selected
                .as_ref()
                .and_then(|key| active.iter().position(|t| &t.key() == key))
                .unwrap_or(0)
                / TASKS_PER_PAGE;
            let pages = active.len().div_ceil(TASKS_PER_PAGE);
            let next = (page as i32 + step).rem_euclid(pages as i32) as usize;
            self.selected = Some(active[next * TASKS_PER_PAGE].key());
            return;
        }
        let tasks = active;
        if tasks.is_empty() {
            self.selected = None;
            return;
        }
        let key = self.current(now).map(|t| t.key());
        let idx = tasks.iter().position(|t| Some(t.key()) == key).unwrap_or(0) as i32;
        self.selected = Some(tasks[(idx + step).rem_euclid(tasks.len() as i32) as usize].key());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ev(seq: u64, status: Status) -> Event {
        Event {
            task_id: "test".into(),
            thread_id: None,
            seq,
            status,
            title: "真实任务".into(),
            detail: String::new(),
            agent: "Agent".into(),
            summary: String::new(),
        }
    }
    #[test]
    fn rebuilds_legacy_cache_once_without_losing_agent_tasks_or_settings() {
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        m.settings.volume = 35;
        m.apply(ev(1, Status::Stopped), "workbuddy", 100).unwrap();
        m.apply(ev(1, Status::Done), "agent", 100).unwrap();
        assert!(m.migrate_cache());
        assert_eq!(m.tasks.len(), 1);
        assert_eq!(m.tasks[0].source, "agent");
        assert!(m.settings.follow_enabled);
        assert_eq!(m.settings.volume, 35);
        m.apply(ev(2, Status::Working), "workbuddy", 101).unwrap();
        let mut restored: Model = serde_json::from_slice(&serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(!restored.migrate_cache());
        assert_eq!(restored.tasks.len(), 2);
    }
    /// 等确认的任务即使是最旧的一条，也要排到最前面：屏幕一次只画三条，
    /// 它被挤下去的话，用户只看到「正在工作」，不知道该回哪条去确认。
    #[test]
    fn waiting_task_is_listed_first_even_when_it_is_the_oldest() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        for (id, status, at) in [
            ("a", Status::Working, now),
            ("b", Status::Working, now - 10),
            ("c", Status::Working, now - 20),
            ("d", Status::Waiting, now - 30),
        ] {
            let mut e = ev(1, status);
            e.task_id = id.into();
            e.thread_id = Some(id.into());
            e.title = format!("任务{id}");
            m.apply(e, "opencode", at).unwrap();
        }
        let lines = m.agent_lines(now);
        let line = lines
            .iter()
            .find(|l| l.source == "opencode")
            .expect("opencode 该有一行");
        assert_eq!(line.status, Status::Waiting, "行状态要跟着变成等你处理");
        assert_eq!(
            line.tasks[0].event.task_id,
            "d",
            "等确认的任务要排第一，实际顺序：{:?}",
            line.tasks
                .iter()
                .map(|t| t.event.task_id.as_str())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn running_shows_multiple_chats_but_not_old_turns_or_stale_work() {
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        let mut e = ev(1, Status::Working);
        e.thread_id = Some("chat-a".into());
        m.apply(e.clone(), "workbuddy", 10).unwrap();
        e.task_id = "new-turn".into();
        e.seq = 2;
        e.status = Status::Done;
        m.apply(e.clone(), "workbuddy", 10).unwrap();
        assert!(m.running(11).is_empty());
        e.task_id = "other".into();
        e.thread_id = Some("chat-b".into());
        e.status = Status::Working;
        m.apply(e.clone(), "workbuddy", 12).unwrap();
        e.task_id = "third".into();
        e.thread_id = Some("chat-c".into());
        e.status = Status::Waiting;
        m.apply(e, "workbuddy", 13).unwrap();
        assert_eq!(m.running(14).len(), 2);
        assert_eq!(m.running(14)[0].event.task_id, "other");
        assert_eq!(m.running(14)[1].status(), Status::Waiting);
        // 有会话在跑就显示在跑的那条；等待确认的排它后面。
        assert_eq!(m.current(14).unwrap().event.task_id, "other");
        assert_eq!(m.current(14).unwrap().status(), Status::Working);
        m.selected = Some("workbuddy:new-turn".into());
        assert_eq!(m.current(14).unwrap().status(), Status::Working);
        let mut update = m.running(14)[0].event.clone();
        update.seq += 1;
        update.status = Status::Waiting;
        m.apply(update, "workbuddy", 15).unwrap();
        assert_eq!(m.running(15)[0].event.task_id, "other");
        assert!(m.running(2000).len() == 2);
        // 等待确认不会自己过期：20 分钟后仍留在列表里——屏幕必须一直显示它，
        // 直到有人处理或这一轮真正结束。
        assert!(m.running(2000).iter().all(|t| t.status() == Status::Waiting));
    }

    #[test]
    fn older_active_doubao_survives_newer_terminal_record() {
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        let now = 1_700_000_000;
        let mut done = ev(1, Status::Done);
        done.title = "手机自动化".into();
        m.apply(done, "doubao", now - 155).unwrap();
        let mut work = ev(2, Status::Working);
        work.title = "整理本周待办".into();
        m.apply(work, "doubao", now - 353).unwrap();
        let lines = m.agent_lines(now);
        assert_eq!(lines.len(), 1, "豆包只有一行");
        assert!(lines[0].active, "还在跑的旧轮次要成活跃行");
        assert_eq!(lines[0].title, "整理本周待办");
    }

    #[test]
    fn stale_working_does_not_occupy_a_row() {
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        let now = 1_700_000_000;
        let mut old = ev(1, Status::Working);
        old.title = "旧会话".into();
        m.apply(old, "workbuddy", now - 20 * 60).unwrap();
        let lines = m.agent_lines(now);
        assert!(lines.is_empty(), "陈旧下来的工作态不该占行：{lines:?}");
    }

    #[test]
    fn background_unconfirmed_doubao_reads_as_background() {
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        let now = 1_700_000_000;
        let mut e = ev(1, Status::Working);
        e.title = "整理本周待办".into();
        e.thread_id = Some("整理本周待办".into());
        e.detail = format!("已处理12分{UNCONFIRMED_SUFFIX}");
        m.apply(e, "doubao", now - 60).unwrap();
        let lines = m.agent_lines(now);
        assert_eq!(lines.len(), 1);
        // 界面上读不到的会话不能继续自称「正在工作」。
        assert_eq!(lines[0].label_text(&m.settings), "后台运行");
    }

    #[test]
    fn unconfirmed_row_leaves_after_its_window() {
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        let now = 1_700_000_000;
        let mut e = ev(1, Status::Working);
        e.title = "整理本周待办".into();
        e.thread_id = Some("整理本周待办".into());
        e.detail = format!("已处理12分{UNCONFIRMED_SUFFIX}");
        // 超过 30 分钟仍然读不到：这条记录已经无法核实，不该继续占屏。
        m.apply(e, "doubao", now - 40 * 60).unwrap();
        assert!(m.agent_lines(now).is_empty());
    }
    #[test]
    fn auto_focus_keeps_the_card_still_until_it_ends() {
        // 两个会话并行时，谁写一条新记录谁就「最新」。如果每帧重算，主卡会
        // 几秒一换、水墨屏被反复刷白；已经上屏的那条只要还在跑就不该换。
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        let mut a = ev(1, Status::Working);
        a.task_id = "a".into();
        a.thread_id = Some("ta".into());
        m.apply(a, "workbuddy", 100).unwrap();
        m.auto_focus(100);
        assert_eq!(m.selected.as_deref(), Some("workbuddy:a"));

        let mut b = ev(1, Status::Working);
        b.task_id = "b".into();
        b.thread_id = Some("tb".into());
        m.apply(b, "workbuddy", 110).unwrap();
        m.auto_focus(110);
        assert_eq!(
            m.current(110).unwrap().event.task_id,
            "a",
            "已经上屏的任务还在跑，不许因为别人更新就换"
        );

        // A 结束：主卡换到还在跑的 B。
        let mut done = ev(2, Status::Done);
        done.task_id = "a".into();
        done.thread_id = Some("ta".into());
        m.apply(done, "workbuddy", 120).unwrap();
        m.auto_focus(120);
        assert_eq!(m.current(120).unwrap().event.task_id, "b");
    }

    #[test]
    fn a_live_task_beats_an_older_waiting_one() {
        // 实测：A 会话几分钟前弹过确认（后来已放行），B 会话正在跑；
        // 旧逻辑无条件优先 Waiting，设备就一直停在 A 的「等你处理」上，
        // 看起来像「宠物不跟了」。有人干活时必须显示干活的。
        let mut m = Model::default();
        m.settings.follow_enabled = true;
        let mut waiting = ev(1, Status::Waiting);
        waiting.task_id = "old".into();
        waiting.thread_id = Some("chat-a".into());
        waiting.detail = "有写入操作等你确认 · 请回电脑点允许".into();
        m.apply(waiting, "workbuddy", 100).unwrap();

        let mut working = ev(2, Status::Working);
        working.task_id = "live".into();
        working.thread_id = Some("chat-b".into());
        m.apply(working, "workbuddy", 200).unwrap();
        assert_eq!(m.current(210).unwrap().event.task_id, "live");

        // 没人干活时才轮到等待确认的那条——它才是需要人处理的。
        let mut done = ev(3, Status::Done);
        done.task_id = "live".into();
        done.thread_id = Some("chat-b".into());
        m.apply(done, "workbuddy", 300).unwrap();
        assert_eq!(m.current(310).unwrap().event.task_id, "old");
        assert_eq!(m.current(310).unwrap().status(), Status::Waiting);
    }

    #[test]
    fn terminal_task_revives_on_later_nonterminal_event() {
        let mut m = Model::default();
        // 真实场景：上一轮的 completed 记录延迟落盘，排在新一轮 user 之后，
        // 同一 task 先被判完成；随后的工具活动必须能把任务复活。
        assert!(m.apply(ev(1, Status::Working), "workbuddy", 10).unwrap());
        assert!(m.apply(ev(2, Status::Done), "workbuddy", 11).unwrap());
        assert!(m.apply(ev(3, Status::Working), "workbuddy", 12).unwrap());
        assert_eq!(m.current(13).unwrap().status(), Status::Working);
        // 终态改终态仍然拒绝
        assert!(m.apply(ev(4, Status::Error), "workbuddy", 13).unwrap());
        assert!(m.apply(ev(5, Status::Done), "workbuddy", 14).is_err());
    }
    #[test]
    fn ordered_idempotent_and_terminal() {
        let mut m = Model::default();
        assert!(m.apply(ev(2, Status::Working), "agent", 10).unwrap());
        assert!(!m.apply(ev(1, Status::Done), "agent", 11).unwrap());
        assert!(m.apply(ev(3, Status::Done), "agent", 12).unwrap());
        // 完成态之后回到工作态必须复活（补写记录场景），再报完成则拒绝。
        assert!(m.apply(ev(4, Status::Working), "agent", 13).unwrap());
        assert!(m.apply(ev(5, Status::Done), "agent", 14).unwrap());
        assert!(m.apply(ev(6, Status::Stopped), "agent", 15).is_err());
        assert_eq!(m.current(16).unwrap().status(), Status::Done);
    }
    #[test]
    fn stale_never_becomes_success() {
        let mut m = Model::default();
        m.apply(ev(1, Status::Working), "agent", 10).unwrap();
        let t = m.current(1000).unwrap();
        assert_eq!(t.status(), Status::Unknown);
        m.apply(ev(2, Status::Done), "agent", 1001).unwrap();
        assert_eq!(m.current(3000).unwrap().status(), Status::Done);
    }
    #[test]
    fn sources_are_isolated_and_demo_is_not_persisted() {
        let mut m = Model::default();
        m.settings.follow_enabled = false;
        m.apply(ev(1, Status::Working), "workbuddy", 10).unwrap();
        assert!(m.current(11).is_none());
        m.apply(ev(1, Status::Waiting), "agent", 11).unwrap();
        m.demo = Some(Status::Done);
        assert_eq!(m.current(12).unwrap().source, "demo");
        let saved = serde_json::to_string(&m).unwrap();
        let restored: Model = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.current(12).unwrap().status(), Status::Waiting);
    }

    #[test]
    fn forget_session_removes_every_turn_and_releases_the_device() {
        let mut m = Model::default();
        let mut e = ev(1, Status::Working);
        e.thread_id = Some("chat-a".into());
        m.apply(e.clone(), "workbuddy", 10).unwrap();
        e.task_id = "turn-2".into();
        e.seq = 2;
        m.apply(e, "workbuddy", 11).unwrap();
        let mut other = ev(3, Status::Working);
        other.thread_id = Some("chat-b".into());
        m.apply(other, "workbuddy", 12).unwrap();
        m.selected = Some("workbuddy:turn-2".into());

        assert!(m.forget_session("workbuddy", "chat-a"));
        assert!(
            m.tasks.iter().all(|t| t.event.thread_id.as_deref() != Some("chat-a")),
            "该会话的所有轮次都要退场"
        );
        assert_eq!(m.selected, None, "指向被移除任务的选中项必须清掉");
        assert_eq!(m.current(13).unwrap().event.thread_id.as_deref(), Some("chat-b"));
        assert!(!m.forget_session("workbuddy", "chat-a"), "重复清理不应再报变化");
        assert!(!m.forget_session("workbuddy", "chat-x"), "不存在的会话不算变化");
    }

    #[test]
    fn live_quip_wins_but_still_fits_one_line() {
        let mut m = Model::default();
        assert!(m.set_live_quip("你在思考大局，我在打磨细节"));
        assert_eq!(m.quip, "你在思考大局，我在打磨细节");
        // 同一条重复采到不算变化，否则同一帧会被反复推。
        assert!(!m.set_live_quip("你在思考大局，我在打磨细节"));
        // 界面花絮比内置池长，超宽要截断到 20 字（末位省略号），
        // 不能顶到左边的上下文占用标签上。
        assert!(m.set_live_quip("这是一条特别特别特别特别特别特别长的界面花絮短语"));
        assert_eq!(m.quip.chars().count(), 20);
        assert!(m.quip.ends_with('…'));
        // 只有分隔符/空白时不采信，保留原来的句子。
        let kept = m.quip.clone();
        assert!(!m.set_live_quip("  ·· "));
        assert_eq!(m.quip, kept);
    }
}
