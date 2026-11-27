//! 从 WorkBuddy 窗口读当前那条花絮短语。
//!
//! 为什么必须走界面：这条文案是服务端随请求流式下发的，只在渲染进程内存里，
//! 磁盘上没有任何副本。已核查的范围——`app.asar`、`AppData\Roaming\WorkBuddy`
//! 全目录（含 HTTP 缓存、leveldb、Session Storage）、`~/.workbuddy`（会话 JSONL、
//! 日志、workbuddy.db、traces）——用 UTF-8 / UTF-16LE / GBK 三种编码、原样 +
//! gzip + zlib + deflate 四种形态全扫过，一次都没命中。所以守护只读磁盘时
//! 永远拿不到它，只能自己编（即内置短语池）。
//!
//! 界面上它有两副面孔，**不能只认一种**：
//!
//! - 准备阶段（首个 token 之前）：状态行是 `准备中 你在思考大局，我在打磨细节`；
//! - 出 token 之后：同一条文案搬到状态气泡里，和 `已消耗 1.42` 同一组、紧挨着
//!   `不再显示` 按钮，每几秒换一条（`挑剔地筛选每一句`、`稍等，我去把答案捞回来`…）。
//!
//! 关键坑：历史轮次的 `准备中 <旧花絮>` 节点**会留在可访问性树里且永不更新**。
//! 只按「最后一条准备中」取，会一直读到上一轮那句死文字，`set_live_quip` 判定
//! 无变化，设备就永远不刷新（这正是「界面换了十几条、设备一次没动」的原因）。
//! 因此以界面结构定位：**最后一个 `不再显示` 按钮前面那个文本节点**才是当前花絮；
//! 没有按钮时退而取最后一个 `已消耗` 后面的第一条像花絮的文本。
//!
//! 采样时机：**只在确定要更新页面时**（`push_if_changed` 判定这一帧真要上屏
//! 之后）调一次，和这一帧一起推上去；没有独立的定时轮询——界面自己换了十几条
//! 而任务状态没变时，设备不跟着闪屏。

use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;
use std::time::Duration;

/// 采样超时。UIA 是跨进程 COM 调用，窗口卡顿时不能把守护拖住。
const PROBE_TIMEOUT: Duration = Duration::from_millis(700);

/// 读一次界面上当前的花絮；读不到时返回 None（调用方回退内置短语池）。
pub fn current_quip() -> Option<String> {
    imp::current_quip()
}

/// 可访问性树里节点的类别。只需要区分「文本」「按钮」和「其它」。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Button,
    Other,
}

/// 从（按出现顺序排好的）节点序列里挑出当前花絮。纯函数，便于单测。
///
/// 依据实测结构：状态气泡是 `… | 已消耗 1.42 <花絮> 不再显示`，
/// 花絮是 `不再显示` 前最后一个文本节点；历史轮次里的 `准备中 <旧花絮>`
/// 节点不参与判断（它会永远停在那里）。
pub fn pick_quip(items: &[(Kind, String)]) -> Option<String> {
    let mut last_text: Option<String> = None;
    let mut by_button: Option<String> = None;
    let mut last_consumed: Option<usize> = None;

    for (index, (kind, name)) in items.iter().enumerate() {
        let name = name.trim();
        match kind {
            Kind::Button if name == "不再显示" => {
                // 气泡结尾：紧挨着它的那个文本就是本轮花絮。
                if let Some(quip) = last_text.as_deref().and_then(implausible_reason_is_none) {
                    by_button = Some(quip);
                }
                last_text = None;
            }
            Kind::Text => {
                if name == "已消耗" {
                    last_consumed = Some(index);
                }
                if !name.is_empty() {
                    last_text = Some(name.to_string());
                }
            }
            _ => {}
        }
    }
    if by_button.is_some() {
        return by_button;
    }
    // 兜底：按钮被用户关掉时，取「已消耗」之后的第一个文本候选。
    let start = last_consumed?;
    items
        .iter()
        .skip(start + 1)
        .take(4)
        .filter(|(kind, _)| *kind == Kind::Text)
        .find_map(|(_, name)| implausible_reason_is_none(name))
}

/// 名字读起来像不像一条花絮；像就返回它，不像返回 None。
///
/// 排掉的是实测中混进来的邻居：消耗数值、进度时长、`深度思考` 之类状态词，
/// 以及气泡被替换成产品引导时的长句（`在「设置 > 个性化」中设置…。`）。
fn implausible_reason_is_none(name: &str) -> Option<String> {
    let text = name.trim();
    let len = text.chars().count();
    if !(4..=30).contains(&len) {
        return None;
    }
    // 引导文案以句号收尾、爱用「」，花絮从不这样。
    if text.ends_with('。') || text.contains('「') {
        return None;
    }
    // 状态词和标签不是花絮；`准备中 …` 那种占位也是。
    const LABELS: [&str; 8] = [
        "已处理",
        "已完成",
        "准备中",
        "深度思考",
        "正在执行命令",
        "已消耗",
        "不再显示",
        "预计消耗",
    ];
    if LABELS.iter().any(|label| text.starts_with(label)) {
        return None;
    }
    // 纯数字/时长/省略号。
    if !text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        return None;
    }
    Some(text.to_string())
}

/// 豆包界面上能直接读到的进度信息。
///
/// 豆包的对话正文确实在 UIA 树里，但它在窗口最小化时整棵树会缩到只剩边框
/// （实测 345 个节点 → 14 个），所以这里只挑两类**长期稳定**的节点：
/// 每轮回答头部的计时按钮（`已处理 4 分 27 秒` / `共用时 1 分 31 秒`）
/// 和阶段文案（`继续处理任务中`）。两者都是界面自己渲染的字，不依赖正文抓取。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// `已处理 4 分 27 秒` / `共用时 1 分 31 秒`，原样保留界面文字。
    pub elapsed: Option<String>,
    /// `继续处理任务中` 这类当前阶段文案。
    pub phase: Option<String>,
    /// 界面上同时出现「允许」「拒绝」两个按钮：这是一张等你点头的确认卡。
    /// 比阶段词可靠——确认卡上的阶段词各家文案不一样，按钮是固定的。
    pub confirm: bool,
    /// 只是诊断：树里出现的、和「要不要你点头」沾边的原文（最多几条）。
    /// 判定不用它——确认卡的按钮文案会改版，抓下原文才能按真实文案修白名单。
    pub suspect: Vec<String>,
}

pub fn snapshot(needle: &str) -> Option<Snapshot> {
    imp::snapshot(needle)
}

/// 豆包界面上的阶段文案。只认实测见过的几种，宁可漏也不要误读。
const PHASES: [&str; 8] = [
    "继续处理任务中",
    "正在处理任务",
    "正在生成",
    "正在思考",
    "正在执行",
    "等待你的确认",
    "任务已完成",
    "已停止",
];

/// 从按树序排好的节点里取最后一次计时与阶段。纯函数，便于单测。
pub fn pick_snapshot(items: &[(Kind, String)]) -> Snapshot {
    let mut out = Snapshot::default();
    let mut allow = false;
    let mut deny = false;
    for (kind, name) in items {
        let text = name.trim();
        if text.is_empty() {
            continue;
        }
        if *kind == Kind::Button {
            if text.starts_with("已处理") || text.starts_with("共用时") {
                out.elapsed = Some(text.to_string());
            }
            // 确认卡：允许 / 拒绝成对出现才算，单独一个「拒绝」可能只是按钮文案。
            if text.contains("允许") || text.starts_with("批准") || text.starts_with("同意")
                || text.contains("授权")
            {
                allow = true;
            }
            if text.starts_with("拒绝")
                || text.contains("不批准")
                || text.contains("不允许")
                || text.starts_with("取消执行")
                || text == "取消"
            {
                deny = true;
            }
        }
        if *kind == Kind::Text && PHASES.iter().any(|p| text.starts_with(p)) {
            out.phase = Some(text.to_string());
        }
        // 抓样：确认卡出现过的原文要到日志里留一份。只认按钮与短题干——
        // 长段落是对话正文，正文里出现「允许」「拒绝」太常见，抄进日志只会误导。
        if out.suspect.len() < 4 {
            let short = text.chars().count() <= 24;
            let button_like = *kind == Kind::Button
                && (text.contains("允许")
                    || text.contains("拒绝")
                    || text.contains("批准")
                    || text.contains("授权"));
            let asking_text = *kind == Kind::Text
                && short
                && (text.starts_with("需要你的确认")
                    || text.starts_with("请确认")
                    || text.starts_with("是否允许"));
            let is_noise = text.starts_with("已处理")
                || text.starts_with("共用时")
                || text == "按需确认"
                || text.starts_with("继续处理任务中");
            if (button_like || asking_text)
                && !is_noise
                && !out.suspect.iter().any(|s| s == text)
            {
                out.suspect.push(text.to_string());
            }
        }
    }
    out.confirm = allow && deny;
    out
}

/// WorkBuddy 窗口里的一个可访问性节点。只用于诊断/探测输入框位置。
#[derive(Clone, Debug)]
pub struct Node {
    pub control: String,
    pub class: String,
    pub name: String,
    pub focusable: bool,
    /// 支持的 UIA 模式（value / text / invoke…），空表示只有基础属性。
    pub patterns: String,
}

/// 把 WorkBuddy 窗口整棵可访问性树摊平成节点列表（诊断用，400+ 节点）。
pub fn dump_nodes() -> Vec<Node> {
    imp::dump_nodes()
}

/// 诊断：把标题里含 `needle` 的窗口摊平（豆包等其它客户端也走同一套 UIA）。
pub fn dump_window(needle: &str) -> Vec<Node> {
    imp::dump_window(needle)
}

/// 当前前台窗口的标题。豆包的对话内容既不落盘（加密）也不在 UIA 树里，
/// 只剩「窗口标题 = 会话名」这一个可读信号。
pub fn foreground_title() -> Option<String> {
    imp::foreground_title()
}

/// 距离最后一次键盘/鼠标输入过了多少秒。用来判断人是不是还坐在这儿。
pub fn idle_seconds() -> Option<u64> {
    imp::idle_seconds()
}

/// 窗口的 UIA 后代节点数。比 `dump_window` 轻量得多——只取计数、
/// 不读属性，用来判断豆包是否正在生成（生成时文字流入会让节点数持续增长）。
pub fn descendant_count(needle: &str) -> Option<usize> {
    imp::descendant_count(needle)
}

/// 找到标题含 `needle` 的窗口并返回完整标题（前台无关）。
/// 豆包在后台生成时前台标题拿不到，用它读会话名。
pub fn window_title_matching(needle: &str) -> Option<String> {
    imp::window_title_matching(needle)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::core::VARIANT;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, TreeScope_Descendants,
        UIA_ButtonControlTypeId, UIA_ControlTypePropertyId, UIA_TextControlTypeId,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextW,
        IsWindowVisible,
    };

    /// 待命的工作线程：UIA 必须在初始化过 COM 的线程上调用，且一旦常驻，
    /// 后续采样就只剩一次进程内消息投递的代价。
    static CLIENT: OnceLock<Sender<Sender<Option<String>>>> = OnceLock::new();

    pub fn current_quip() -> Option<String> {
        let tx = CLIENT.get_or_init(spawn).clone();
        let (reply_tx, reply_rx) = mpsc::channel();
        tx.send(reply_tx).ok()?;
        reply_rx.recv_timeout(PROBE_TIMEOUT).ok().flatten()
    }

    /// 诊断通道：同样是「独占 COM 的常驻线程」，避免每次探测都重开 COM。
    /// 参数是窗口标题关键字，这样同一个线程也能摊平豆包等其它客户端的窗口。
    enum DumpReq {
        Nodes(String, Sender<Vec<Node>>),
        Count(String, Sender<Option<usize>>),
        Title(String, Sender<Option<String>>),
        Snapshot(String, Sender<Option<Snapshot>>),
    }
    static DUMP: OnceLock<Sender<DumpReq>> = OnceLock::new();

    pub fn dump_nodes() -> Vec<Node> {
        dump_window("WorkBuddy")
    }

    pub fn dump_window(needle: &str) -> Vec<Node> {
        let tx = DUMP.get_or_init(spawn_dump).clone();
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx.send(DumpReq::Nodes(needle.to_string(), reply_tx)).is_err() {
            return vec![];
        }
        reply_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_default()
    }

    pub fn descendant_count(needle: &str) -> Option<usize> {
        let tx = DUMP.get_or_init(spawn_dump).clone();
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx.send(DumpReq::Count(needle.to_string(), reply_tx)).is_err() {
            return None;
        }
        reply_rx.recv_timeout(Duration::from_secs(5)).ok().flatten()
    }

    pub fn window_title_matching(needle: &str) -> Option<String> {
        let tx = DUMP.get_or_init(spawn_dump).clone();
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx.send(DumpReq::Title(needle.to_string(), reply_tx)).is_err() {
            return None;
        }
        reply_rx.recv_timeout(Duration::from_secs(5)).ok().flatten()
    }

    pub fn snapshot(needle: &str) -> Option<Snapshot> {
        let tx = DUMP.get_or_init(spawn_dump).clone();
        let (reply_tx, reply_rx) = mpsc::channel();
        if tx.send(DumpReq::Snapshot(needle.to_string(), reply_tx)).is_err() {
            return None;
        }
        reply_rx.recv_timeout(Duration::from_secs(5)).ok().flatten()
    }

    fn spawn_dump() -> Sender<DumpReq> {
        let (tx, rx) = mpsc::channel::<DumpReq>();
        std::thread::Builder::new()
            .name("uia-dump".into())
            .spawn(move || {
                let automation: Option<IUIAutomation> = unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
                };
                for req in rx {
                    match req {
                        DumpReq::Nodes(needle, reply) => {
                            let value = match &automation {
                                Some(a) => read_nodes(a, &needle),
                                None => vec![],
                            };
                            let _ = reply.send(value);
                        }
                        DumpReq::Count(needle, reply) => {
                            let value = automation.as_ref().and_then(|a| count_nodes(a, &needle));
                            let _ = reply.send(value);
                        }
                        DumpReq::Title(needle, reply) => {
                            let value = automation.as_ref().and_then(|a| title_of(a, &needle));
                            let _ = reply.send(value);
                        }
                        DumpReq::Snapshot(needle, reply) => {
                            let value = automation.as_ref().and_then(|a| read_snapshot(a, &needle));
                            let _ = reply.send(value);
                        }
                    }
                }
            })
            .ok();
        tx
    }

    /// 只取后代数量，不读任何属性——比 read_nodes 轻量一个量级。
    fn count_nodes(automation: &IUIAutomation, needle: &str) -> Option<usize> {
        let root = element_by_title(automation, needle)?;
        let condition = unsafe { automation.CreateTrueCondition() }.ok()?;
        let found = unsafe { root.FindAll(TreeScope_Descendants, &condition) }.ok()?;
        let count = unsafe { found.Length() }.ok()?;
        Some(count as usize)
    }

    /// 取窗口的完整标题（比如「主对话 - 豆包工作」），用于后台窗口时读会话名。
    fn title_of(automation: &IUIAutomation, needle: &str) -> Option<String> {
        let root = element_by_title(automation, needle)?;
        let name = unsafe { root.CurrentName() }.ok()?;
        let name = name.to_string();
        if name.trim().is_empty() { None } else { Some(name) }
    }

    fn spawn() -> mpsc::Sender<Sender<Option<String>>> {
        let (tx, rx) = mpsc::channel::<Sender<Option<String>>>();
        std::thread::Builder::new()
            .name("uia-probe".into())
            .spawn(move || {
                // SAFETY: 线程独占 COM 初始化；失败时下面会自然退化成「读不到」。
                let automation: Option<IUIAutomation> = unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
                };
                for reply in rx {
                    let value = match &automation {
                        Some(a) => read_quip(a),
                        None => None,
                    };
                    // 调用方可能已经超时走人，发送失败属正常。
                    let _ = reply.send(value);
                }
            })
            .ok();
        tx
    }

    /// 摊平整棵树（诊断用）。控件类型按 UIA 的 50000 段编号翻成短名。
    fn read_nodes(automation: &IUIAutomation, needle: &str) -> Vec<Node> {
        let Some(root) = element_by_title(automation, needle) else {
            return vec![];
        };
        let Ok(condition) = (unsafe { automation.CreateTrueCondition() }) else {
            return vec![];
        };
        let Ok(found) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) }) else {
            return vec![];
        };
        let Ok(count) = (unsafe { found.Length() }) else {
            return vec![];
        };
        let mut nodes = Vec::with_capacity(count as usize);
        for index in 0..count {
            let Ok(element) = (unsafe { found.GetElement(index) }) else {
                continue;
            };
            let control = match unsafe { element.CurrentControlType() } {
                Ok(t) => match t.0 {
                    50000 => "Button".into(),
                    50001 => "Calendar".into(),
                    50002 => "CheckBox".into(),
                    50003 => "ComboBox".into(),
                    50004 => "Edit".into(),
                    50005 => "Hyperlink".into(),
                    50006 => "Image".into(),
                    50007 => "ListItem".into(),
                    50008 => "List".into(),
                    50009 => "Menu".into(),
                    50010 => "MenuBar".into(),
                    50011 => "MenuItem".into(),
                    50012 => "ProgressBar".into(),
                    50013 => "RadioButton".into(),
                    50014 => "ScrollBar".into(),
                    50015 => "Slider".into(),
                    50016 => "Spinner".into(),
                    50017 => "StatusBar".into(),
                    50018 => "Tab".into(),
                    50019 => "TabItem".into(),
                    50020 => "Text".into(),
                    50021 => "ToolBar".into(),
                    50022 => "ToolTip".into(),
                    50023 => "Tree".into(),
                    50024 => "TreeItem".into(),
                    50025 => "Custom".into(),
                    50026 => "Group".into(),
                    50027 => "Thumb".into(),
                    50028 => "DataGrid".into(),
                    50029 => "DataItem".into(),
                    50030 => "Document".into(),
                    50031 => "SplitButton".into(),
                    50032 => "Window".into(),
                    50033 => "Pane".into(),
                    other => format!("t{other}"),
                },
                Err(_) => continue,
            };
            let class = unsafe { element.CurrentClassName() }
                .map(|b| b.to_string())
                .unwrap_or_default();
            let name = unsafe { element.CurrentName() }
                .map(|b| b.to_string())
                .unwrap_or_default();
            let focusable = unsafe { element.CurrentIsKeyboardFocusable() }
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let mut patterns = Vec::new();
            if unsafe {
                element
                    .GetCurrentPatternAs::<windows::Win32::UI::Accessibility::IUIAutomationValuePattern>(
                        windows::Win32::UI::Accessibility::UIA_ValuePatternId,
                    )
            }
            .is_ok()
            {
                patterns.push("value");
            }
            if unsafe {
                element
                    .GetCurrentPatternAs::<windows::Win32::UI::Accessibility::IUIAutomationTextPattern>(
                        windows::Win32::UI::Accessibility::UIA_TextPatternId,
                    )
            }
            .is_ok()
            {
                patterns.push("text");
            }
            if unsafe {
                element
                    .GetCurrentPatternAs::<windows::Win32::UI::Accessibility::IUIAutomationInvokePattern>(
                        windows::Win32::UI::Accessibility::UIA_InvokePatternId,
                    )
            }
            .is_ok()
            {
                patterns.push("invoke");
            }
            nodes.push(Node {
                control,
                class,
                name,
                focusable,
                patterns: patterns.join(","),
            });
        }
        nodes
    }

    /// 只把「文本 + 按钮」两类节点按树序摊平，再交给 `pick_quip` / `pick_snapshot` 判定。
    /// 用 UIA 的 Or 条件让过滤发生在目标进程里——整棵 Electron 树有几百个节点，
    /// 全部拉回本地逐个读属性会慢一个数量级。
    /// UIA 保证 `FindAll` 的结果是树序（深度优先），两个 pick 都依赖这个顺序。
    fn text_and_button_items(
        automation: &IUIAutomation,
        needle: &str,
    ) -> Option<Vec<(Kind, String)>> {
        let root = element_by_title(automation, needle)?;
        items_of(automation, &root)
    }

    /// 快照专用：把**所有**标题沾边的可见 Chromium 窗口都摊平合并。
    /// 豆包的确认卡有可能是独立顶层窗口（标题不含「豆包工作」），只看面积最大的
    /// 那一扇就会漏掉「允许/拒绝」。合并顺序按面积从大到小，主窗在最前面。
    fn text_and_button_items_all(
        automation: &IUIAutomation,
        needle: &str,
    ) -> Option<Vec<(Kind, String)>> {
        let roots = elements_matching(automation, needle);
        if roots.is_empty() {
            return None;
        }
        let mut items = Vec::new();
        for root in roots {
            if let Some(mut more) = items_of(automation, &root) {
                items.append(&mut more);
            }
        }
        Some(items)
    }

    fn items_of(
        automation: &IUIAutomation,
        root: &IUIAutomationElement,
    ) -> Option<Vec<(Kind, String)>> {
        let text_condition = unsafe {
            automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_TextControlTypeId.0),
            )
        }
        .ok()?;
        let button_condition = unsafe {
            automation.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_ButtonControlTypeId.0),
            )
        }
        .ok()?;
        let condition = unsafe { automation.CreateOrCondition(&text_condition, &button_condition) }
            .ok()?;
        let found = unsafe { root.FindAll(TreeScope_Descendants, &condition) }.ok()?;
        let count = unsafe { found.Length() }.ok()?;
        let mut items = Vec::with_capacity(count as usize);
        for index in 0..count {
            let Ok(element) = (unsafe { found.GetElement(index) }) else {
                continue;
            };
            let kind = match unsafe { element.CurrentControlType() } {
                Ok(t) if t == UIA_TextControlTypeId => Kind::Text,
                Ok(t) if t == UIA_ButtonControlTypeId => Kind::Button,
                _ => continue,
            };
            let name = unsafe { element.CurrentName() }
                .map(|b| b.to_string())
                .unwrap_or_default();
            items.push((kind, name));
        }
        Some(items)
    }

    fn read_quip(automation: &IUIAutomation) -> Option<String> {
        pick_quip(&text_and_button_items(automation, "WorkBuddy")?)
    }

    fn read_snapshot(automation: &IUIAutomation, needle: &str) -> Option<Snapshot> {
        Some(pick_snapshot(&text_and_button_items_all(automation, needle)?))
    }

    /// 所有标题沾边、可见、面积够大的 Chromium 窗口，按面积从大到小。
    /// 豆包把弹窗（含确认卡）单开一扇窗时，靠这个把人一起收进来。
    fn elements_matching(automation: &IUIAutomation, needle: &str) -> Vec<IUIAutomationElement> {
        struct Search {
            found: Vec<(i64, HWND)>,
            needle: String,
        }
        unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
            // SAFETY: lparam 由本函数下方传入，始终指向栈上的 Search。
            let search = unsafe { &mut *(lparam.0 as *mut Search) };
            if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                let title = window_title(hwnd);
                if title.contains(&search.needle) && class_name(hwnd) == "Chrome_WidgetWin_1" {
                    let mut rect = RECT::default();
                    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
                        let area =
                            i64::from(rect.right - rect.left) * i64::from(rect.bottom - rect.top);
                        // 太小的多半是 tooltip / 阴影之类的辅助窗，收进来只有噪音。
                        if area >= 40_000 {
                            search.found.push((area, hwnd));
                        }
                    }
                }
            }
            BOOL(1)
        }
        let mut search = Search { found: Vec::new(), needle: needle.to_string() };
        // SAFETY: 回调只在本调用期间使用 search；EnumWindows 同步执行。
        unsafe { EnumWindows(Some(callback), LPARAM(&mut search as *mut Search as isize)) }.ok();
        search.found.sort_by_key(|(area, _)| std::cmp::Reverse(*area));
        search
            .found
            .into_iter()
            .take(4)
            .filter_map(|(_, hwnd)| unsafe { automation.ElementFromHandle(hwnd) }.ok())
            .collect()
    }

    /// 按标题找面积最大的窗口。同时要求 Chromium 窗口类名——WorkBuddy 与豆包
    /// 都是 Chromium 壳，这样不会误选到命令行窗口或输入法候选框。
    fn element_by_title(automation: &IUIAutomation, needle: &str) -> Option<IUIAutomationElement> {
        struct Search {
            best: Option<(i64, HWND)>,
            needle: String,
        }
        unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
            // SAFETY: lparam 由本函数下方传入，始终指向栈上的 Search。
            let search = unsafe { &mut *(lparam.0 as *mut Search) };
            if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                let title = window_title(hwnd);
                if title.contains(&search.needle) && class_name(hwnd) == "Chrome_WidgetWin_1" {
                    let mut rect = RECT::default();
                    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
                        let area = i64::from(rect.right - rect.left)
                            * i64::from(rect.bottom - rect.top);
                        if search.best.is_none_or(|(best, _)| area > best) {
                            search.best = Some((area, hwnd));
                        }
                    }
                }
            }
            BOOL(1)
        }
        let mut search = Search { best: None, needle: needle.to_string() };
        // SAFETY: 回调只在本调用期间使用 search；EnumWindows 同步执行。
        unsafe { EnumWindows(Some(callback), LPARAM(&mut search as *mut Search as isize)) }.ok()?;
        let (_, hwnd) = search.best?;
        unsafe { automation.ElementFromHandle(hwnd) }.ok()
    }

    pub fn foreground_title() -> Option<String> {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return None;
        }
        let title = window_title(hwnd);
        if title.trim().is_empty() { None } else { Some(title) }
    }

    pub fn idle_seconds() -> Option<u64> {
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if unsafe { GetLastInputInfo(&mut info) }.as_bool() {
            let tick = unsafe { GetTickCount() };
            Some(u64::from(tick.wrapping_sub(info.dwTime)) / 1000)
        } else {
            None
        }
    }

    fn window_title(hwnd: HWND) -> String {
        let mut buf = [0u16; 512];
        let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
        String::from_utf16_lossy(&buf[..len.max(0) as usize])
    }

    fn class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        let len = unsafe { GetClassNameW(hwnd, &mut buf) };
        String::from_utf16_lossy(&buf[..len.max(0) as usize])
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn current_quip() -> Option<String> {
        None
    }

    pub fn confirmation_visible() -> Option<bool> {
        None
    }

    pub fn dump_window(_needle: &str) -> Vec<Node> {
        vec![]
    }

    pub fn descendant_count(_needle: &str) -> Option<usize> {
        None
    }

    pub fn window_title_matching(_needle: &str) -> Option<String> {
        None
    }

    pub fn snapshot(_needle: &str) -> Option<Snapshot> {
        None
    }

    pub fn foreground_title() -> Option<String> {
        None
    }

    pub fn idle_seconds() -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{pick_quip, Kind};

    fn text(name: &str) -> (Kind, String) {
        (Kind::Text, name.to_string())
    }
    fn button(name: &str) -> (Kind, String) {
        (Kind::Button, name.to_string())
    }

    #[test]
    fn takes_the_text_right_before_the_dismiss_button() {
        // 实测结构：… 已消耗 1.42 <花絮> 不再显示
        let items = vec![
            text("WorkBuddy"),
            text("预计消耗"),
            text("0.57 ~ 20.09"),
            text("已处理 1m17s"),
            text("正在执行命令"),
            text("|"),
            text("已消耗"),
            text("1.42"),
            text("挑剔地筛选每一句"),
            button("不再显示"),
        ];
        assert_eq!(pick_quip(&items).as_deref(), Some("挑剔地筛选每一句"));
    }

    /// 回归：历史轮次留下的 `准备中 <旧花絮>` 节点永远不更新，
    /// 曾经因为「取最后一条准备中」而让设备一次都刷不出来。
    #[test]
    fn ignores_stale_preparing_lines_from_earlier_turns() {
        let items = vec![
            text("准备中 你在思考大局，我在打磨细节"),
            text("已完成 29m"),
            text("准备中 …"),
            text("已处理 27s"),
            text("已消耗"),
            text("0.9"),
            text("稍等，我去把答案捞回来"),
            button("不再显示"),
        ];
        assert_eq!(pick_quip(&items).as_deref(), Some("稍等，我去把答案捞回来"));
    }

    #[test]
    fn falls_back_to_the_text_after_spending_when_the_button_is_gone() {
        let items = vec![
            text("已消耗"),
            text("1.42"),
            text("别慌，办法总比困难多，多到我得挑一个"),
        ];
        assert_eq!(
            pick_quip(&items).as_deref(),
            Some("别慌，办法总比困难多，多到我得挑一个")
        );
    }

    #[test]
    fn rejects_neighbours_that_are_not_quips() {
        // 气泡被替换成产品引导长句时不能当花絮。
        let items = vec![
            text("已消耗"),
            text("1.42"),
            text("在「设置 > 个性化」中设置希望被怎样称呼，让对话从第一句就更自然。"),
            button("不再显示"),
        ];
        assert_eq!(pick_quip(&items), None);
        // 空文本、纯数值、状态词都不算。
        assert_eq!(pick_quip(&[text("已消耗"), text("1.42"), button("不再显示")]), None);
        assert_eq!(pick_quip(&[]), None);
    }

    /// 真机联通性：窗口不在或读不到时返回 None 也算通过，只验证不 panic、不卡死。
    /// `cargo test -- --ignored` 手动跑。
    #[test]
    #[ignore = "需要 WorkBuddy 正在运行"]
    fn probes_live_window_without_panicking() {
        let _ = super::current_quip();
    }

    #[test]
    fn snapshot_takes_the_newest_elapsed_and_phase() {
        // 实测结构：每轮回答头部有一个计时按钮，对话区底部有阶段文案。
        let items = vec![
            text("整理本周待办"),
            text("继续处理任务中"),
            button("共用时 1 分 31 秒"),
            text("旧一轮的阶段文案不会出现，这里只是防串位"),
            button("已处理 4 分 27 秒"),
            text("继续处理任务中"),
        ];
        let snap = super::pick_snapshot(&items);
        assert_eq!(snap.elapsed.as_deref(), Some("已处理 4 分 27 秒"));
        assert_eq!(snap.phase.as_deref(), Some("继续处理任务中"));
    }

    #[test]
    fn snapshot_ignores_unrelated_buttons_and_text() {
        // 侧边栏、输入框占位、正文片段都不能被当成计时或阶段。
        let items = vec![
            button("对话列表设置"),
            button("朗读"),
            text("发消息或创建任务... / 使用技能 @ 添加资料"),
            text("AI 生成可能有误 请核实"),
            text("看完了。项目在"),
        ];
        let snap = super::pick_snapshot(&items);
        assert_eq!(snap, super::Snapshot::default());
    }

    #[test]
    fn confirmation_card_is_detected_by_its_button_pair() {
        // 确认卡：一个「允许」一个「拒绝」。计时还停在「已处理」时也算等你确认。
        let items = vec![
            button("已处理 1 分 20 秒"),
            text("要执行这条命令吗？"),
            button("允许"),
            button("拒绝"),
        ];
        let snap = super::pick_snapshot(&items);
        assert!(snap.confirm);
        assert_eq!(snap.elapsed.as_deref(), Some("已处理 1 分 20 秒"));
    }

    #[test]
    fn a_lone_deny_button_is_not_a_confirmation() {
        let items = vec![button("拒绝"), button("已处理 2 分 3 秒")];
        assert!(!super::pick_snapshot(&items).confirm);
    }

    #[test]
    fn confirmation_card_survives_reworded_buttons() {
        // 改版后的常见措辞：一边是「允许一次 / 始终授权」，另一边是「取消」。
        let one = vec![button("允许一次"), button("取消")];
        assert!(super::pick_snapshot(&one).confirm);
        let two = vec![button("始终授权该工具"), button("不允许")];
        assert!(super::pick_snapshot(&two).confirm);
        // 「按需确认」是执行模式按钮，界面常年挂着，绝不能当成确认卡。
        let mode = vec![button("按需确认"), button("已处理 20 秒")];
        assert!(!super::pick_snapshot(&mode).confirm);
    }

    #[test]
    fn ambiguity_around_confirmation_is_captured_for_the_log() {
        // 抓样：连题干一起抄下来，日志里能看到「它到底在等什么」。
        let items = vec![
            text("需要你的确认后继续执行"),
            button("允许"),
            button("拒绝"),
        ];
        let snap = super::pick_snapshot(&items);
        assert!(snap.suspect.iter().any(|s| s.contains("需要你的确认")));
        assert!(snap.suspect.iter().any(|s| s == "允许"));
    }

    #[test]
    fn ordinary_interface_leaves_no_suspect_trail() {
        // 平时的侧边栏 / 模式按钮不该产生噪音日志。
        let items = vec![
            button("按需确认"),
            button("已处理 12 分 7 秒"),
            text("继续处理任务中"),
        ];
        assert!(super::pick_snapshot(&items).suspect.is_empty());
    }
}
