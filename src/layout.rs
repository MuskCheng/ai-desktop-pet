use crate::model::{AgentLine, Model, Status, Task, UNCONFIRMED_SUFFIX};
use crate::sprite;
use serde_json::{json, Value};

fn rect(e: &mut Vec<Value>, x: i32, y: i32, w: i32, h: i32, fill: Option<u8>) {
    let mut v = json!({"type":"rect","x":x,"y":y,"w":w,"h":h});
    if let Some(f) = fill {
        v["fill"] = json!(f);
    }
    e.push(v);
}
/// 圆角矩形（黑底白字徽章用）。
fn rect_r(e: &mut Vec<Value>, x: i32, y: i32, w: i32, h: i32, r: i32, fill: Option<u8>) {
    let mut v = json!({"type":"rect","x":x,"y":y,"w":w,"h":h,"radius":r});
    if let Some(f) = fill {
        v["fill"] = json!(f);
    }
    e.push(v);
}
/// 黑底白字徽章里的文字（白色粗体）。
fn text_white(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, width: i32) {
    e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":width,"weight":"bold","color":255}));
}
fn text(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, width: i32) {
    e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":width,"weight":if size>=24 {"bold"} else {"regular"}}));
}
/// 浅一档的正文：运行细节（「正在阅读文件」这类）用它，
/// 深色留给标题，扫读时先看到在做哪件事，再看进展到哪一步。
fn text_dim(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, width: i32) {
    e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":width,
                  "weight":"regular","color":110}));
}

/// 粗体：任务标题用它，19 号常规体在墨水屏上偏细，压不住版面。
fn text_bold(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, width: i32) {
    e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":width,"weight":"bold"}));
}
fn text_right(e: &mut Vec<Value>, s: &str, x: i32, y: i32, size: i32, width: i32) {
    e.push(json!({"type":"text","content":s,"x":x,"y":y,"size":size,"width_limit":width,"align":"right","weight":"regular"}));
}
fn title_lines(value: &str, width: usize, max: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut used = 0.0;
    for ch in value.chars() {
        // 本机渲染用微软雅黑：ASCII 实宽约为 CJK 的 0.3 倍，按 1 估会把单词拦腰截断
        let w = if ch.is_ascii() { 0.6 } else { 2.0 };
        if used + w > width as f32 {
            if lines.len() == max {
                let last = lines.last_mut().unwrap();
                last.pop();
                last.push('…');
                break;
            }
            lines.push(String::new());
            used = 0.0;
        }
        lines.last_mut().unwrap().push(ch);
        used += w;
    }
    lines
}

/// 标题只占一行：能显示多少显示多少，放不下的直接 `...` 打断，绝不折行。
/// 折行会把第二行字挤进 detail 区、破坏整块布局——用户宁可看半截标题加省略号。
fn one_line_title(value: &str, size: i32, bold: bool, max_px: i32) -> String {
    let budget = max_px - char_width('.', size, bold) * 3;
    let mut out = String::new();
    let mut used = 0;
    for ch in value.chars() {
        let cw = char_width(ch, size, bold);
        if used + cw > budget {
            break;
        }
        out.push(ch);
        used += cw;
    }
    if out.chars().count() < value.chars().count() {
        out.push_str("...");
    }
    out
}

/// 单个字符的像素宽度估算。
///
/// 字体只在 raster 里加载，layout 拿不到字形的真实 advance，只能用标定出来的
/// 比例：雅黑粗体 ASCII 约 0.70 个字号、常规 ASCII 约 0.62、全宽字符按 1.0。
/// **宁可估宽**——估窄了会让 raster 按 width_limit 把最后一个字的笔画裁掉，
/// 屏幕上看就是「WorkBuddy」后面粘了半个括号。
fn char_width(ch: char, size: i32, bold: bool) -> i32 {
    if ch.is_ascii() {
        size * if bold { 70 } else { 62 } / 100
    } else if ch.is_ascii_whitespace() {
        size / 4
    } else {
        size
    }
}

fn text_width(s: &str, size: i32, bold: bool) -> i32 {
    s.chars().map(|c| char_width(c, size, bold)).sum()
}

/// 「名字 + 间距 + 状态」要一起塞进 `max_w` 时的字号。
///
/// 从 `max_size` 逐级往下降，直到整行放得下；名字绝不截断，靠降字号容纳。
/// 真降到 `min_size` 还放不下（超长名字 + 长状态），就返回 `min_size`，
/// 由调用方按整行宽度绘制，让名字先占满、状态自然溢出——总比把名字截半截强。
fn fit_status_size(
    name: &str,
    label: &str,
    max_w: i32,
    gap: i32,
    max_size: i32,
    min_size: i32,
) -> i32 {
    let mut size = max_size;
    while size > min_size && text_width(name, size, true) + gap + text_width(label, size, false) > max_w {
        size -= 1;
    }
    size
}

/// 千分位格式化：2023.15 → "2,023.15"（与设置页显示一致）。
pub fn draw(model: &Model, now: i64, frame: usize) -> Value {
    // 总结视图优先：用户按了上下键就是明确要看这一页，别再混进任务状态。
    if let (Some(page), Some(t)) = (model.summary_page, model.current(now)) {
        if model.settings.summary_enabled
            && t.status() == Status::Done
            && !t.event.summary.is_empty()
        {
            return summary(&t, page, model.battery_state()).0;
        }
    }
    render_multi(model, now, frame)
}

/// 同屏展示所有 Agent。
///
/// 不再给每个 Agent 画卡片框：框线要吃掉上下两圈留白，两只就是白扔一条
/// 一百多像素高的横带。改成整幅排版 + 一条只在文字侧延伸的细分隔线，
/// 省出来的高度正好把宠物放大一档，两只还能左右错开。
///
/// 宠物先用全分辨率画一遍；整帧元素超过上限时再整体重画成降采样版本。
fn render_multi(model: &Model, now: i64, frame: usize) -> Value {
    let lines = model.agent_lines(now);
    // 只剩一只时回到最初的「AI 工作搭子」版式：大标题、状态、任务标题、实施状态，
    // 一次只讲一件事。错开布局是给两只以上用的——一只的时候它只会平白空掉一片。
    if lines.len() <= 1 {
        return render_solo(model, now, frame, &lines);
    }
    let v = render_multi_inner(model, now, frame, false, &lines);
    let over = v["elements"].as_array().map_or(0, Vec::len) > ELEMENT_BUDGET;
    if over {
        return render_multi_inner(model, now, frame, true, &lines);
    }
    v
}

/// 单帧元素上限。
///
/// 场景是在本机栅格化成 PNG 再推给设备的，设备端并不认元素数量——这个
/// 数字只为栅格化和 PNG 体积兜底。精细造型（星芽喵 / 码耳）现在直接输出
/// 一张设计稿图片（1 个元素），多 Agent 小图走点阵降采样，所以仍按原来的
/// 320 兜底；超出时整帧退回降采样，不会画崩。
const ELEMENT_BUDGET: usize = 320;

const CONTENT_TOP: i32 = 30;
const CONTENT_BOTTOM: i32 = 272;
/// 空闲 Agent 的行高：只留名字、状态和一只最小的宠物。
const IDLE_H: i32 = 52;

/// 右上角电量图标的尺寸：电池身体 32×16 + 右侧 3px 凸头，整体右缘贴 x=384。
const BATTERY_BODY_W: i32 = 32;
const BATTERY_BODY_H: i32 = 16;
const BATTERY_NUB_W: i32 = 3;
const BATTERY_NUB_H: i32 = 7;
/// 电池身体与凸头之间的空隙。
const BATTERY_NUB_GAP: i32 = 2;
/// 电池自身宽度（身体 + 空隙 + 凸头）。
const BATTERY_W: i32 = BATTERY_BODY_W + BATTERY_NUB_GAP + BATTERY_NUB_W;
/// 充电闪电：宽 9 × 高 13 的点阵，放在电池左侧，与电池间隔 3px、垂直居中。
const BOLT_W: i32 = 9;
const BOLT_H: i32 = 13;
const BOLT_GAP: i32 = 3;
/// 小闪电点阵（9×13），`#` 为墨点。逐像素定形，避免斜边被栅格化成台阶。
const BOLT_ROWS: [&str; BOLT_H as usize] = [
    "....##...",
    "...###...",
    "..###....",
    ".###.....",
    "####.....",
    "########.",
    "...####..",
    "...###...",
    "..###....",
    ".###.....",
    ".##......",
    "##.......",
    "#........",
];
/// 电量图标右缘（与顶栏文字栏右缘一致，留 16px 边距）。
const BATTERY_RIGHT: i32 = 384;

/// 右上角电量显示状态：(百分比, 是否在充电)。`None` = 还没读到电量。
pub type Battery = (u8, bool);

/// 电量区（含充电闪电）占用的总宽度，给同一行左边的胶囊让位。
fn battery_reserve(charging: bool) -> i32 {
    if charging {
        BATTERY_W + BOLT_GAP + BOLT_W
    } else {
        BATTERY_W
    }
}

/// 右上角电量：实心黑底白字 + 右侧小凸头（墨水屏版截图样式）。
/// 充电时在电池左侧画一个小闪电。永远贴最右；返回整个电量区（含闪电）
/// 最左缘 x，供同一行左边的胶囊让位。
fn battery_icon(e: &mut Vec<Value>, percent: u8, charging: bool) -> i32 {
    let p = percent.min(100);
    let bx = BATTERY_RIGHT - BATTERY_W;
    let by = 6;
    // 电池身体（实心黑）+ 右侧凸头。
    rect_r(e, bx, by, BATTERY_BODY_W, BATTERY_BODY_H, 4, Some(0));
    rect_r(
        e,
        bx + BATTERY_BODY_W + BATTERY_NUB_GAP,
        by + (BATTERY_BODY_H - BATTERY_NUB_H) / 2,
        BATTERY_NUB_W,
        BATTERY_NUB_H,
        1,
        Some(0),
    );
    // 数字反白居中：两位/三位数都在 32px 内放得下。
    e.push(json!({"type":"text","content":p.to_string(),"x":bx,"y":by + 12,"size":10,
                  "width_limit":BATTERY_BODY_W,"weight":"bold","color":255,"align":"center"}));
    if !charging {
        return bx;
    }
    let x = bx - BOLT_GAP - BOLT_W;
    let y = by + (BATTERY_BODY_H - BOLT_H) / 2;
    e.push(json!({"type":"bitmap","x":x,"y":y,"fill":0,"rows":BOLT_ROWS}));
    x
}

/// 顶栏：`ZECTRIX / AI DESKTOP PET` + 右上角电量。
/// 「实时」胶囊已取消；只有演示画面才画「演示」胶囊，且演示画面不画电池。
/// 单 Agent 与多 Agent 共用——这是最新样式，不跟着内容区回退。
fn top_bar(e: &mut Vec<Value>, model: &Model) {
    text(e, "ZECTRIX / AI DESKTOP PET", 16, 21, 11, 250);
    let demo = model.demo.is_some() || model.demo_badge;
    if demo {
        rect_r(e, 330, 5, 54, 21, 6, Some(0));
        // 文字像素中心对齐黑块中心（黑块 x=330..384，中心 357）。
        text_white(e, "演示", 344, 20, 13, 28);
    } else if let Some((p, charging)) = model.battery_state() {
        battery_icon(e, p, charging);
    }
    rect(e, 16, 27, 368, 0, None);
}

/// 底栏：左下角信息（前台 Agent / token）+ 右下角花絮。同样是最新样式。
fn bottom_bar(e: &mut Vec<Value>, model: &Model, lines: &[AgentLine], _now: i64) {
    rect(e, 16, 274, 368, 0, None);
    bottom_info(e, model, lines);
    if model.settings.fields.quip {
        let quip = if model.quip.is_empty() { "跟随中" } else { model.quip.as_str() };
        // 「看总结」只在任务真正完成之后激发：只要有任务还在跑（Working/Waiting），
        // 右下角就是花絮。不能把 last_terminal 里的历史总结翻出来点亮执行中的画面——
        // 上一轮遗留的完成记录不代表「这一轮可以看总结」。
        let any_active = lines.iter().any(|l| l.active);
        let can_summary = model.settings.fields.summary_hint
            && model.settings.summary_enabled
            && model.summary_page.is_none()
            && !any_active
            && lines.iter().any(|l| {
                l.status == Status::Done
                    && l.last_terminal.as_ref().is_some_and(|t| {
                        t.status() == Status::Done && !t.event.summary.is_empty()
                    })
            });
        let need_action = lines.iter().any(|l| l.status == Status::Waiting);
        text_right(
            e,
            if need_action { "设备仅作提示" } else if can_summary { "↓ 看总结" } else { quip },
            168, 292, 11, 216,
        );
    }
}

/// 单 Agent 的版式：回到最初「AI 工作搭子」那一屏。
///
/// 顶部与底栏仍用最新样式，中间这块照原样还原——大标题、状态、任务标题、
/// 一行进展、实施状态，右侧一只 4 倍点阵宠物。只剩一只 Agent 时，多 Agent 的
/// 错开布局只会把版面空掉一大片：一次只讲一件事才是这块屏该干的。
fn render_solo(model: &Model, now: i64, frame: usize, lines: &[AgentLine]) -> Value {
    let _ = now;
    let mut e = vec![];
    top_bar(&mut e, model);

    text(&mut e, "AI 工作搭子", 16, 59, 28, 340);

    let line = lines.first();
    let state = line.map(|l| l.status);
    let needs_action = state == Some(Status::Waiting);
    let working = state == Some(Status::Working);

    if let Some(line) = line {
        // 状态行：Agent 名字必须完整显示（不截断），状态词紧跟其后。
        // 名字长就把整行降字号（名字与状态同字号），一直降到放得下为止——
        // 之前只按名字宽度降、又按估窄的宽度定 name 的 width_limit，
        // raster 就把最后一个字裁掉了，屏幕上看是「WorkBuddy)」这种残字。
        let label = line.label_text(&model.settings);
        let gap = 18;
        // 右边界留给宠物：宠物从 x=264 起，文字最多铺到 246，留 18px 喘气。
        let avail = 230;
        let size = fit_status_size(&line.name, &label, avail, gap, 22, 9);
        let name_w = text_width(&line.name, size, true);
        text_bold(&mut e, &line.name, 16, 116, size, name_w + 12);
        let label_x = 16 + name_w + gap;
        text(&mut e, &label, label_x, 116, size, (16 + avail - label_x).max(24));

        let tasks = &line.tasks;
        if tasks.len() <= 1 {
            // ── 单任务详情：标题 + 进展 + 实施状态，中间区当主角 ──
            let task = tasks.first().or(line.last_terminal.as_ref());
            let title = task
                .map(|t| t.event.title.clone())
                .unwrap_or_else(|| line.title.clone());
            // 标题始终加粗；只显示一行，放不下用 ... 打断，不折行挤占下方布局。
            let title = one_line_title(&title, 18, true, 224);
            text_bold(&mut e, &title, 16, 146, 18, 224);

            // AskUserQuestion 的题干：说清确认什么，设备上不列选项（按不动）。
            let ask = task
                .filter(|t| t.status() == Status::Waiting)
                .map(|t| t.event.detail.clone())
                .filter(|d| {
                    !d.is_empty() && !d.starts_with("WorkBuddy 等待") && !d.starts_with("权限审批")
                });

            // 进展一行：完成态取总结首句，等待态取题干，工作态固定文案。
            let detail = match task {
                Some(t) if t.stale && !t.event.status.terminal() => {
                    "一段时间未收到更新".to_string()
                }
                Some(t) if t.event.detail.starts_with("权限审批") => t.event.detail.clone(),
                Some(t) if t.status() == Status::Waiting => ask
                    .clone()
                    .unwrap_or_else(|| "请回到电脑确认".to_string()),
                Some(t) if t.status() == Status::Done => {
                    let head = t
                        .event
                        .summary
                        .lines()
                        .next()
                        .map(str::trim)
                        .filter(|h| !h.is_empty())
                        .map(str::to_string);
                    head.or_else(|| {
                        let d = t.event.detail.trim();
                        if d.is_empty() { None } else { Some(d.to_string()) }
                    })
                    .unwrap_or_else(|| "本轮任务已结束".to_string())
                }
                Some(t) if t.status() == Status::Working => "持续跟踪任务执行".to_string(),
                Some(t) => t.event.detail.clone(),
                None => String::new(),
            };
            text(&mut e, &title_lines(&detail, 30, 1).join(""), 16, 213, 13, 220);
            if let Some(q) = &ask {
                let more = title_lines(q, 30, 2);
                if more.len() > 1 {
                    text(&mut e, &more[1], 16, 230, 13, 220);
                }
            }

            if needs_action {
                rect_r(&mut e, 16, 238, 122, 24, 7, Some(0));
                text_white(&mut e, "请回到电脑确认", 28, 255, 14, 106);
            }

            // 工作态把「此刻在干什么」顶上来；等待态让位给指引。
            // 最多两行，宽度收在宠物形象左侧，免得长命令被盖住。
            if !needs_action && working {
                let activity = task
                    .map(|t| t.event.detail.as_str())
                    .filter(|d| !d.is_empty())
                    .unwrap_or("处理中，暂无活动明细");
                let lines = title_lines(&format!("当前实施状态：{activity}"), 32, 2);
                for (i, line) in lines.iter().enumerate() {
                    text(&mut e, line, 16, 234 + i as i32 * 18, 13, 224);
                }
            }
        } else {
            // ── 同 Agent 多任务：逐行列出，每条带状态点与摘要 ──
            // 之前多 Agent 版式能显示全部任务，solo 版式却只画第一条——
            // 用户在同一 Agent 开两个会话时只看到一个，功能倒退了。这里补齐。
            let rows = tasks.len().min(4);
            // 行距要同时装下「标题 + 摘要行 + 和下一行标题的间隙」：
            // 两条任务各给两行摘要（行距 46），三条以上只留一行摘要（36/34）。
            // 之前三条任务按 34 + 两行摘要排，上一行的第二行命令会直接压进
            // 下一行标题里——实拍里「清理 Trae 残留文件」被上一行的命令尾巴穿透。
            let (row_h, sub_max) = if rows <= 2 {
                (46, 2)
            } else if rows == 3 {
                (36, 1)
            } else {
                (34, 1)
            };
            // 等确认的那条不再靠屏幕底部一个大黑块提示：任务一多就分不清在等
            // 哪一条，而且那个黑块（y 258~278）压到了底栏横线（274）和
            // 「已用 x tokens」上——实拍里直接穿模。改成把角标挂到它自己那一行，
            // 贴在题干右边，一眼知道是哪条要回电脑。
            const CHIP: &str = "请确认";
            let chip_w = text_width(CHIP, 11, true) + 16;
            let chip_x = 246 - chip_w;
            for (i, task) in tasks.iter().take(rows).enumerate() {
                let y = 146 + i as i32 * row_h;
                let waiting = task.status() == Status::Waiting;
                let status_mark = match task.status() {
                    Status::Working => "●",
                    Status::Waiting => "▲",
                    Status::Done => "✓",
                    Status::Error => "✗",
                    _ => "·",
                };
                text(&mut e, status_mark, 16, y, 14, 16);
                let title = one_line_title(&task.event.title, 16, true, 210);
                text_bold(&mut e, &title, 36, y, 16, 210);

                // 摘要：工作态取活动明细，完成态取总结首句，等待态取题干。
                let sub = if waiting {
                    let d = task.event.detail.trim();
                    if d.is_empty() { "请回到电脑确认" } else { d }
                } else if task.status() == Status::Done {
                    task.event
                        .summary
                        .lines()
                        .next()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("本轮任务已结束")
                } else {
                    task.event.detail.trim()
                };
                // 等待行只留一行题干，把右边让给角标；其它行维持原来的折行数。
                let smax = if waiting { 1 } else { sub_max };
                let sub_px = if waiting { (chip_x - 10 - 36).max(90) } else { 210 };
                let sub_units = if waiting {
                    (sub_px * 2 / 11).max(12) as usize
                } else {
                    28
                };
                let sub_lines = title_lines(sub, sub_units, smax);
                for (j, line) in sub_lines.iter().enumerate() {
                    text_dim(&mut e, line, 36, y + 17 + j as i32 * 13, 11, sub_px);
                }
                if waiting {
                    // 角标贴在这一行最后一行的右端，只占 15px 高，行距已经让开。
                    let last = y + 17 + (sub_lines.len().saturating_sub(1)) as i32 * 13;
                    rect_r(&mut e, chip_x, last - 10, chip_w, 15, 5, Some(0));
                    text_white(&mut e, CHIP, chip_x + 8, last + 1, 11, chip_w - 16);
                }
            }
        }
    } else {
        // 提示文案必须收在宠物左侧（宠物从 x=264 起、再留 18px 呼吸），
        // 之前这句话按 300px 一行铺到 x≈316，直接压进猫的脸和胸口。
        text(&mut e, "等待任务", 16, 116, 22, 224);
        text(&mut e, "在 WorkBuddy、豆包或 opencode", 16, 152, 13, 230);
        text(&mut e, "任一处起任务即可", 16, 170, 13, 230);
        text(
            &mut e,
            if model.settings.follow_enabled {
                "跟随已开启，有任务时自动上屏"
            } else {
                "请在网页开启跟随或接入 Agent"
            },
            16,
            213,
            13,
            220,
        );
    }

    // 右侧宠物：4 倍点阵（120×160），落在 v0.5 原来的位置。
    // 设计稿的猫左侧几乎是满幅（尾巴贴着画框左边），所以整体右移 10px，
    // 给左侧文字留出安全间距，右下角也正好留出 16px 白边。
    let skin = line
        .map(|l| sprite::Skin::parse(&l.skin).unwrap_or_default())
        .unwrap_or_else(|| sprite::Skin::parse(&model.settings.pet_skin).unwrap_or_default());
    let animate = state == Some(Status::Working) && model.settings.animation;
    let phase = if animate { frame % 6 } else { 0 };
    sprite::draw(&mut e, 264, 98, 4, skin, state, phase);

    bottom_bar(&mut e, model, lines, now);
    json!({"canvas":{"w":400,"h":300},"elements":e})
}

fn render_multi_inner(
    model: &Model,
    now: i64,
    frame: usize,
    compact_pets: bool,
    lines: &[AgentLine],
) -> Value {
    let mut e = vec![];
    top_bar(&mut e, model);

    let lines = lines;
    let n = lines.len().min(3);
    let idle_count = lines.iter().take(n).filter(|l| l.idle).count();
    let full_count = n - idle_count;
    let usable = CONTENT_BOTTOM - CONTENT_TOP;
    let full_h = if full_count > 0 {
        ((usable - IDLE_H * idle_count as i32) / full_count as i32).max(56)
    } else {
        IDLE_H
    };

    if lines.is_empty() {
        text(&mut e, "等待任务", 20, 140, 22, 260);
        text(&mut e, "在 WorkBuddy、豆包或 opencode 起任务", 20, 172, 12, 340);
    } else {
        let mut y = CONTENT_TOP;
        for (i, line) in lines.iter().take(n).enumerate() {
            let h = if line.idle { IDLE_H } else { full_h };
            agent_row(&mut e, model, line, i, y, h, frame, compact_pets);
            y += h;
            // 分隔线只画文字那一侧：画满会把两只宠物从中间切开。
            if i + 1 < n {
                rect(&mut e, 16, y - 1, 246, 0, None);
            }
        }
        if lines.len() > n {
            let rest: Vec<&str> = lines[n..].iter().map(|l| l.name.as_str()).collect();
            text(
                &mut e,
                &format!("另有 {} 个 Agent：{}", lines.len() - n, rest.join("、")),
                16,
                CONTENT_BOTTOM - 4,
                11,
                360,
            );
        } else if full_count == 0 {
            text(&mut e, "等待任务", 20, 190, 18, 360);
            text(&mut e, "在 WorkBuddy、豆包或 opencode 起任务", 20, 216, 12, 370);
        }
    }

    bottom_bar(&mut e, model, &lines, now);
    json!({"canvas":{"w":400,"h":300},"elements":e})
}

/// 一行 Agent：左边文字、右边宠物。
///
/// 第一行（前台）的宠物贴右边、按 3 倍点阵画；第二行整体左移 28 像素，
/// 两只之间就有了错位，不会在行边界上撞在一起，也省下一整条竖向空间。
fn agent_row(
    e: &mut Vec<Value>,
    model: &Model,
    line: &AgentLine,
    index: usize,
    y: i32,
    h: i32,
    frame: usize,
    compact_pets: bool,
) {
    let idle = line.idle;
    // 3 倍点阵 = 90×120，正好塞进 121 高的整行。
    // 单 Agent 独占一屏时能放到 4 倍点阵（120×160），不然中间会空一大片。
    // 三只 Agent 同时跑时每行只有 60 来像素：宠物必须缩到 1 倍（30×40），
    // 否则会像之前那样三只叠在一起、最后一只压到底栏。
    let pet_size = if idle {
        1
    } else if h >= 170 {
        4
    } else if h >= 116 {
        3
    } else if h >= 88 {
        2
    } else {
        1
    };
    let pet_w = sprite::SIZE_W * pet_size;
    let pet_h = sprite::SIZE_H * pet_size;
    let pet_x = if idle || pet_size == 1 {
        384 - pet_w
    } else if pet_size >= 4 {
        384 - pet_w
    } else if index == 0 {
        302
    } else {
        274
    };
    let pet_y = y + (h - pet_h) / 2;
    let text_w = pet_x - 16 - 12;
    // 独占一屏的行很高，文字贴在顶边会显得头重脚轻，整块往下挪到和宠物齐平。
    let top = if h >= 170 && !idle { y + (h - 104) / 2 } else { y };
    // 行高被三只 Agent 分掉时（h≈60），19 号标题会直接压到下一行甚至底栏：
    // 这一档整体降一号字号、标题只留一行，名字也往下收一点。
    let tight = !idle && h < 96;

    // 名字与状态同一行：名字完整显示不截断，放不下就把整行降字号。
    let label = line.label_text(&model.settings);
    let gap = if tight { 10 } else { 14 };
    let max_size = if tight { 14 } else { 16 };
    let mut size = max_size;
    while size > 9
        && text_width(&line.name, size, false) + gap + text_width(&label, size, false) > text_w - 6
    {
        size -= 1;
    }
    let name_w = text_width(&line.name, size, false);
    let needs_action = line.status == Status::Waiting;
    // 等待角标放哪：
    // 1) 单任务且行够高 → 行底「请在电脑上确认」右边那块空地；
    // 2) 同一 Agent 多任务 → 挂到等待那条任务自己的标题行上（下面画），
    //    名字这一行不再放黑块——实拍里黑块紧贴名字，把「WorkBuddy」的尾字母盖掉了；
    // 3) 只剩紧凑行（三只 Agent）且单任务 → 才退回名字后面。
    let badge_at_bottom = needs_action && line.tasks.len() == 1 && !tight && h >= 104;
    let badge_on_task = needs_action && line.tasks.len() > 1;
    let badge_after_name = needs_action && !badge_at_bottom && !badge_on_task;
    let status_x = (16 + name_w + gap).min(pet_x - 104);
    let status_y = top + if tight { 19 } else { 24 };
    // 名字的绘制宽度多给 16px 余量：实测「WorkBuddy」比估算宽 9px，
    // 只给 6px 会把最后一个字母裁掉。状态词 / 角标都从估算右缘之后起笔，
    // 宁可离远一点，也不能压字。
    let name_limit = name_w + 16;
    text(e, &line.name, 16, top + if tight { 18 } else { 24 }, size, name_limit);
    if !badge_at_bottom {
        // 角标挪走之后，名字这一行不再重复写「等你处理」——
        // 同一句话上下各来一次反而更乱，黑块已经足够显眼。
        if badge_after_name {
            // 从名字实际右缘外 4px 起笔，别再压上最后一个字母；
            // 长名字（DeepSeek Harness）也不能让角标顶到宠物身上。
            let cx = (16 + name_limit + 4).min(pet_x - 100);
            let (bw, bh, sz, tx) = if tight { (96, 18, 5, 11) } else { (104, 21, 6, 12) };
            let by = top + if tight { 8 } else { 10 };
            rect_r(e, cx - 6, by, bw, bh, sz, Some(0));
            text_white(e, &label, cx, by + bh - 6, tx, bw - 12);
        } else {
            text(
                e,
                &label,
                status_x,
                status_y,
                size,
                (16 + text_w - status_x).max(24),
            );
        }
    }

    if idle {
        // 空闲行不画任务，只留名字、状态和一只最小的宠物。
    } else if line.tasks.len() == 1 {
        // 单任务：标题是主角，下面跟执行命令内容。两行标题 + 两行 detail
        // 要一起塞进 121px 的双 Agent 行——之前标题占两行时 detail 被整行丢掉，
        // 用户就看到「正在执行命令」后面空着。这里把标题上移、行距收紧腾出空间。
        let title = line
            .tasks
            .first()
            .map(|t| t.event.title.clone())
            .unwrap_or_else(|| line.title.clone());
        let title_size = if tight { 15 } else { 19 };
        let title_y = top + if tight { 38 } else if h >= 170 { 58 } else { 42 };
        let title_step = if tight { 19 } else if h >= 170 { 25 } else { 22 };
        // 标题只占一行：放不下直接 ... 截断，绝不折行挤掉下方 detail。
        let title = one_line_title(&title, title_size, true, text_w);
        text_bold(e, &title, 16, title_y, title_size, text_w);
        // 执行内容（「正在执行命令 xxx」）：一行放不下就折成两行，显示更多信息。
        let detail = line
            .tasks
            .first()
            .map(|t| t.event.detail.trim())
            .filter(|d| !d.is_empty())
            .unwrap_or("");
        if !detail.is_empty() {
            let dy = title_y + title_step + 2;
            let du = (text_w * 2 / 12).max(8) as usize;
            let drows = title_lines(detail, du, if tight { 1 } else { 2 });
            for (i, d) in drows.iter().enumerate() {
                let yy = dy + i as i32 * 14;
                if yy + 12 < y + h - 1 {
                    text_dim(e, d, 16, yy, 12, text_w);
                }
            }
        }
        if needs_action && h >= 104 {
            text(e, "请在电脑上确认", 16, y + h - 14, 12, text_w);
            // 角标跟在指引后面那块空地上：黑底白字，和单 Agent 的「请回到电脑确认」同款。
            if badge_at_bottom {
                let tw = text_width("请在电脑上确认", 12, false);
                let bw = (text_width(&label, 12, false) + 18).max(64);
                let bx = 16 + tw + 10;
                let by = y + h - 28;
                rect_r(e, bx, by, bw, 20, 6, Some(0));
                text_white(e, &label, bx + 9, by + 14, 12, bw - 18);
            }
        }
    } else {
        if line.tasks.is_empty() {
            // 刚完成的行：任务名与用时还得留着，否则整条只剩一个「任务完成」，
            // 用户回头看一眼屏幕根本不知道做完了什么。
            if let Some(t) = &line.last_terminal {
                let tsize = if tight { 15 } else { 16 };
                let title = one_line_title(&t.event.title, tsize, true, text_w);
                let ty = top + if tight { 38 } else if h >= 170 { 56 } else { 44 };
                let step = if tight { 19 } else { 21 };
                text_bold(e, &title, 16, ty, tsize, text_w);
                let detail = t.event.detail.trim();
                if !detail.is_empty() {
                    let dy = ty + step + 2;
                    let du = (text_w * 2 / 12).max(8) as usize;
                    for (i, d) in title_lines(detail, du, if tight { 1 } else { 2 }).iter().enumerate() {
                        let yy = dy + i as i32 * 14;
                        if yy + 12 < y + h - 1 {
                            text_dim(e, d, 16, yy, 12, text_w);
                        }
                    }
                }
            }
        } else {
            // 同一 Agent 多任务：每条占两行——上行标题、下行执行命令内容。
            // 之前只画标题，命令细节全丢了；这里按行高算能放几条，宁可少列
            // 一条也要把每条的信息显示完整。后台未确认的依旧明说。
            let row_h = 34;
            let rows = (((h - if tight { 42 } else { 52 }) / row_h).clamp(1, 3)) as usize;
            let lead = top + if tight { 36 } else { 44 };
            // 等确认的那条在自己的标题行右端挂黑角标（和单 Agent 多任务同款）：
            // 一眼看出是哪条要回电脑，也不再去挤名字那一行。
            const CHIP: &str = "请确认";
            let chip_w = text_width(CHIP, 11, true) + 14;
            let chip_x = 16 + text_w - chip_w;
            for (i, task) in line.tasks.iter().take(rows).enumerate() {
                let y0 = lead + i as i32 * row_h;
                let waiting = task.status() == Status::Waiting;
                let mark = if task.event.detail.ends_with(UNCONFIRMED_SUFFIX) {
                    "（后台）"
                } else {
                    ""
                };
                // 前缀「· 」、后缀「（后台）」和角标都占宽度，标题预算先扣掉。
                let chip_room = if waiting { chip_w + 8 } else { 0 };
                let budget = text_w
                    - text_width("· ", 14, false)
                    - text_width(mark, 14, false)
                    - chip_room;
                let t = one_line_title(&task.event.title, 14, false, budget);
                text(e, &format!("· {t}{mark}"), 16, y0, 14, text_w);
                if waiting {
                    rect_r(e, chip_x, y0 - 11, chip_w, 15, 5, Some(0));
                    text_white(e, CHIP, chip_x + 7, y0 + 1, 11, chip_w - 14);
                }
                let sub = task.event.detail.trim();
                if !sub.is_empty() {
                    let du = (text_w * 2 / 11).max(8) as usize;
                    let d = title_lines(sub, du, 1).join("");
                    text_dim(e, &d, 16, y0 + 16, 11, text_w);
                }
            }
        }
    }

    // 宠物：这一帧放得下就用全分辨率，放不下统一降采样。
    // 空闲行的宠物只有 30×40，固定降采样——它本来就要 88 个元素，
    // 却小到看不出差别，不如把预算留给正在看的那只。
    let state = line.status;
    let animate = state == Status::Working && model.settings.animation;
    let phase = if animate { frame % 6 } else { 0 };
    let skin = sprite::Skin::parse(&line.skin).unwrap_or_default();
    let mut pet = Vec::new();
    if compact_pets || idle {
        sprite::draw_compact(&mut pet, pet_x, pet_y, pet_size, skin, Some(state), phase);
    } else {
        sprite::draw(&mut pet, pet_x, pet_y, pet_size, skin, Some(state), phase);
    }
    e.append(&mut pet);
}

/// 左下角：多任务时告诉你前台是谁，单任务时给这一轮的 token 消耗。
///
/// 「前台」取的是排序后的第一行——也就是屏幕最上面那只，和画面一致。
fn bottom_info(e: &mut Vec<Value>, model: &Model, lines: &[AgentLine]) {
    // 「多任务」按屏幕上有几张非空闲行来算：一只在跑、另一只刚做完挂着
    // 完成角标，也是两件事同时在屏上，这时用户更想知道哪只在最上面。
    // 只看屏上有几个 Agent，不看任务数：同一个 Agent 开两个会话仍是单 Agent，
    // 左下角该显示用量而不是「前台 · xxx」。只有两只 Agent 同屏才报前台。
    let showing = lines.iter().take(3).filter(|l| !l.idle).count();
    let front = lines.iter().find(|l| !l.idle).or_else(|| lines.first());
    let front_source = front.map(|l| l.source.as_str()).unwrap_or("");
    // opencode 与 DSH 都把「这一页上下文用了多少」明写在本地库 / 缓存里，
    // 前台是它们时左下角换成那个百分比——用户正看着这只，比「前台是谁」更有用，
    // 也和它们自己界面上显示的口径一致。
    let ctx = match front_source {
        "opencode" => opencode_ctx_label(model),
        "dsh" => dsh_ctx_label(model),
        _ => None,
    };
    // 目录里查不到窗口大小时至少把 token 数报出来，别退回「opencode · 本机」：
    // 那个数用户自己界面上有，桌搭也该给得出来。
    let ctx_or_tokens = || {
        ctx.clone().or_else(|| match front_source {
            "opencode" => model.opencode_ctx_used.map(format_tokens),
            "dsh" => model.dsh_ctx_used.map(format_tokens),
            _ => None,
        })
    };
    if showing >= 2 {
        if let Some(label) = ctx_or_tokens() {
            text(e, &label, 16, 292, 11, 170);
            return;
        }
        let name = lines.first().map(|l| l.name.as_str()).unwrap_or("—");
        text(e, &format!("前台 · {name}"), 16, 292, 11, 160);
        return;
    }
    if model.settings.fields.context {
        // 这两只只认自己的数：退到 `token_label` 会读成 WorkBuddy 的上下文，
        // 屏幕上就成了一串对不上的数。
        let label = match front_source {
            "opencode" | "dsh" => ctx_or_tokens(),
            _ => token_label(model),
        };
        if let Some(label) = label {
            text(e, &label, 16, 292, 11, 170);
            return;
        }
    }
    let name = lines.first().map(|l| l.name.as_str()).unwrap_or("WorkBuddy");
    text(e, &format!("{name} · 本机"), 16, 292, 11, 170);
}

/// `已用 119K tokens`：单任务时左下角换成消耗量。
///
/// 取的是当前会话已用的上下文 token——单任务时它约等于这一轮的实际消耗；
/// 没有会话数据（比如豆包那条）就返回 None，由调用方退回 Agent 名。
fn token_label(model: &Model) -> Option<String> {
    let used = match (model.ctx_used, model.ctx_size) {
        (Some(u), Some(s)) if s > 0 => u,
        _ => model.opencode_tokens?,
    };
    Some(format_tokens(used))
}

/// `119222` → `119K`，`3_000_000` → `3.0M`。左下角只有 170px，别写长数字。
fn format_tokens(used: u32) -> String {
    let short = if used >= 1_000_000 {
        format!("{:.1}M", used as f64 / 1_000_000.0)
    } else if used >= 1000 {
        format!("{}K", (used as f64 / 1000.0).round() as u32)
    } else {
        format!("{used}")
    };
    format!("已用 {short} tokens")
}

/// opencode 左下角：和它界面右侧一致的「92.2K (9%)」口径。
/// 分子是当前会话输入 token，分母是模型窗口大小，都不含 cache read。
fn opencode_ctx_label(model: &Model) -> Option<String> {
    ctx_label(model.opencode_ctx_used?, model.opencode_ctx_size?)
}

/// DSH 左下角：`contextPressure` 里的「这一页上下文 / 模型窗口」，
/// 和 DSH 自己界面上那个占比同一口径。
fn dsh_ctx_label(model: &Model) -> Option<String> {
    ctx_label(model.dsh_ctx_used?, model.dsh_ctx_size?)
}

/// `92222 / 1048576` → `已用 92.2K (9%)`。
fn ctx_label(used: u32, size: u32) -> Option<String> {
    if size == 0 {
        return None;
    }
    let short = if used >= 1_000_000 {
        format!("{:.1}M", used as f64 / 1_000_000.0)
    } else if used >= 1000 {
        format!("{:.1}K", used as f64 / 1000.0)
    } else {
        format!("{used}")
    };
    let pct = (used as f64 * 100.0 / size as f64).round() as u32;
    Some(format!("已用 {short} ({pct}%)"))
}

/// 总结一页放几行、每行几个汉字。
///
/// 15 号字在 360px 宽里约 23 个汉字；正文区从 y=104 到 y=246，行距 21，
/// 正好 7 行。算多一行会压到底部状态栏上，算少一行则要多翻一页。
const SUMMARY_LINE_CHARS: usize = 23;
const SUMMARY_LINES: usize = 7;
/// 翻页上限：再多就不是「总结」而是原文了，末尾直接截断。
const SUMMARY_MAX_PAGES: usize = 8;

/// 把总结文本折行、分页。返回每页的行，页与页之间不重叠。
///
/// 折行复用 `title_lines` 的宽度估算（汉字按 2、ASCII 按 0.6），和设备上的
/// 实际排版一致；段落之间不额外留空行——墨水屏上省下来的每一行都是内容。
pub fn summary_pages(text: &str) -> Vec<Vec<String>> {
    let mut lines: Vec<String> = Vec::new();
    for para in text.lines() {
        let p = para.trim();
        if p.is_empty() {
            continue;
        }
        lines.extend(title_lines(p, SUMMARY_LINE_CHARS * 2, usize::MAX));
    }
    if lines.is_empty() {
        return vec![Vec::new()];
    }
    let mut pages: Vec<Vec<String>> = lines
        .chunks(SUMMARY_LINES)
        .map(|c| c.to_vec())
        .collect();
    if pages.len() > SUMMARY_MAX_PAGES {
        pages.truncate(SUMMARY_MAX_PAGES);
        if let Some(last) = pages.last_mut().and_then(|p| p.last_mut()) {
            if !last.ends_with('…') {
                last.push('…');
            }
        }
    }
    pages
}

/// 完成页的「翻页看总结」：标题 + 正文 + 页码。
///
/// 一页只做三件事：这是哪个任务（标题）、AI 说了什么（正文）、现在在哪一页
/// （页脚）。不画宠物——正文需要整块宽度，形象在这里只会挤掉两行字。
pub fn summary(task: &Task, page: usize, battery: Option<Battery>) -> (Value, usize) {
    let pages = summary_pages(&task.event.summary);
    let total = pages.len();
    let idx = page.min(total.saturating_sub(1));
    let body = pages.get(idx).cloned().unwrap_or_default();
    let mut e = vec![];

    text(&mut e, "ZECTRIX / 任务总结", 16, 19, 12, 260);
    // 右上角：电池永远最右，已有的「总结」胶囊往左让位。
    let pill_right = match battery {
        Some((_, charging)) => BATTERY_RIGHT - battery_reserve(charging) - 6,
        None => 384,
    };
    rect_r(&mut e, pill_right - 58, 8, 58, 22, 7, Some(0));
    text_white(&mut e, "总结", pill_right - 58 + 15, 24, 14, 30);
    if let Some((p, charging)) = battery {
        battery_icon(&mut e, p, charging);
    }

    // 标题最多两行：再长就只剩不下正文，而总结页的重点是内容不是名字。
    let title = title_lines(&task.event.title, 24, 2);
    let title_rows = title.len() as i32;
    for (i, line) in title.iter().enumerate() {
        text(&mut e, line, 20, 52 + i as i32 * 20, 17, 340);
    }
    rect(&mut e, 16, 62 + title_rows * 20, 368, 0, None);

    // 标题占两行时正文从 104 起，占一行时多给一行空间。
    let top = if title_rows > 1 { 104 } else { 100 };
    let rows = if title_rows > 1 { SUMMARY_LINES } else { SUMMARY_LINES + 1 };
    for (i, line) in body.iter().take(rows).enumerate() {
        text(&mut e, line, 20, top + i as i32 * 21, 15, 360);
    }
    if body.is_empty() {
        text(&mut e, "这一轮没有可显示的文本", 20, top, 15, 360);
    }

    rect(&mut e, 16, 271, 368, 0, None);
    text(&mut e, &format!("第 {}/{} 页", idx + 1, total), 16, 285, 11, 120);
    text_right(&mut e, "↑↓ 翻页 · 确认返回", 170, 285, 11, 214);
    (json!({"canvas":{"w":400,"h":300},"elements":e}), total)
}

/// 语音投递确认页：识别文本 + 目标会话 + 还能等几秒。
///
/// 这一页要回答三个问题，所以版式按「结论 → 内容 → 操作」竖着排：
/// 投给谁（标题）、说了什么（正文）、现在能做什么（底部）。
pub fn voice(draft: &crate::voice::Draft, now: i64, battery: Option<Battery>) -> Value {
    let mut e = vec![];
    text(&mut e, "ZECTRIX / 语音投递", 16, 19, 12, 260);
    // 右上角：电池永远最右，已有的「语音」胶囊往左让位。
    let pill_right = match battery {
        Some((_, charging)) => BATTERY_RIGHT - battery_reserve(charging) - 6,
        None => 384,
    };
    rect_r(&mut e, pill_right - 58, 8, 58, 22, 7, Some(0));
    text_white(&mut e, "语音", pill_right - 58 + 15, 24, 14, 30);
    if let Some((p, charging)) = battery {
        battery_icon(&mut e, p, charging);
    }

    // 目标会话：没有会话时也要说清楚「会粘贴到哪儿」，不能让人以为丢失了。
    let target = match draft.target() {
        Some(t) => format!("→ {}", t.title),
        None => "→ 当前窗口".to_string(),
    };
    for (i, line) in title_lines(&target, 26, 1).iter().enumerate() {
        text(&mut e, line, 16, 59 + i as i32 * 30, 24, 340);
    }
    rect(&mut e, 16, 84, 368, 0, None);

    let body = if draft.text.trim().is_empty() {
        "（没听清，再说一次）".to_string()
    } else {
        draft.text.trim().to_string()
    };
    // 短句放大、长句缩小：一句话占半屏时 15 号字太小，一个字都看不清；
    // 而长句必须能整段塞进来，所以按行数反过来选字号。
    let mut lines = title_lines(&body, 48, 6);
    let (size, lh) = if lines.len() <= 2 {
        lines = title_lines(&body, 40, 5);
        (18, 25)
    } else {
        (15, 19)
    };
    for (i, line) in lines.iter().enumerate() {
        text(&mut e, line, 16, 106 + i as i32 * lh, size, 360);
    }
    // 小字跟在正文后面，别钉死在底部：只说一句话时中间留一大片空白很难看。
    let foot_y = (106 + lines.len() as i32 * lh + 6).min(228);
    // 第二行小字平时报「录了几秒、只粘贴不发送」；已粘贴后换成「还能改字」，
    // 投递失败后换成失败原因——让人知道该再按一次还是去电脑上看看窗口。
    let via_cli = draft
        .target()
        .is_some_and(|t| t.source == "opencode");
    let foot = draft.hint.clone().unwrap_or_else(|| {
        if draft.pasted {
            if via_cli {
                "已选定会话，再按一次发送".to_string()
            } else {
                "已粘贴，可在电脑上改字".to_string()
            }
        } else if via_cli {
            format!("{:.1} 秒录音 · 先选定会话，不发送", draft.seconds)
        } else {
            format!("{:.1} 秒录音 · 先粘贴，不发送", draft.seconds)
        }
    });
    text(&mut e, &foot, 16, foot_y, 11, 330);

    // 底部操作条：黑底白字，和主界面的「回电脑确认」一致，读一眼就知道下一步。
    rect_r(&mut e, 16, 240, 368, 30, 6, Some(0));
    // 已粘贴时只有一件事可做：发送。这时还提示「换会话」会把人引到错的方向
    //（文字已经在那个会话的输入框里了，换目标只会让它留在原地）。
    let pick = if via_cli { "选定" } else { "粘贴" };
    let hint = if draft.pasted {
        "确认键 发送这条消息".to_string()
    } else if draft.targets.len() > 1 {
        format!(
            "上下键 换会话（{}/{}） · 确认键 {pick}",
            draft.index + 1,
            draft.targets.len()
        )
    } else {
        format!("确认键 {pick}到会话")
    };
    text_white(&mut e, &hint, 26, 260, 13, 300);

    let left = (draft.expires_at - now).max(0);
    text(
        &mut e,
        &if draft.pasted {
            format!("{left} 秒内可发送")
        } else {
            format!("{left} 秒后丢弃")
        },
        16,
        290,
        11,
        200,
    );
    text_right(&mut e, "语音由本机转写", 200, 290, 11, 184);

    json!({"canvas":{"w":400,"h":300},"elements":e})
}
/// 语音流程中的过渡页（「识别中」「没听清」「投递失败」）。
///
/// 只放一句话 + 一行解释：这些状态都是一两秒就过去的，不需要更多信息，
/// 多写反而让人以为要等他操作。
pub fn voice_note(title: &str, detail: &str, dots: usize, battery: Option<Battery>) -> Value {
    let mut e = vec![];
    text(&mut e, "ZECTRIX / 语音投递", 16, 19, 12, 260);
    if let Some((p, charging)) = battery {
        battery_icon(&mut e, p, charging);
    }
    text(&mut e, title, 16, 104, 26, 368);
    for (i, line) in title_lines(detail, 46, 3).iter().enumerate() {
        text(&mut e, line, 16, 150 + i as i32 * 20, 15, 360);
    }
    // 三个点的进度节奏：不给具体百分比，因为转写耗时会随句子长短变。
    let waiting = "·".repeat(dots.min(3)) + &" ".repeat(3 - dots.min(3));
    text(&mut e, &waiting, 16, 240, 18, 200);
    text_right(&mut e, "语音由本机转写", 200, 290, 11, 184);
    json!({"canvas":{"w":400,"h":300},"elements":e})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn voice_pages_stay_inside_the_canvas() {
        let targets = vec![
            crate::voice::Target {
                session: "a".into(),
                title: "基础固件编译".into(),
                source: "workbuddy".into(),
            },
            crate::voice::Target {
                session: "b".into(),
                title: "写周报".into(),
                source: "opencode".into(),
            },
        ];
        let d = crate::voice::Draft::new(
            "把今天的会议纪要整理成三条要点，发到项目群里。".into(),
            3.2,
            targets,
            100,
        );
        let scenes = [
            voice(&d, 100, None),
            voice(&d, 130, Some((86, false))), // 过期后剩 0 秒，不能出现负数
            voice_note("正在识别…", "松手后在本机转写，音频不上传云端", 2, Some((86, false))),
            voice_note("转写失败", "很长的错误信息也要能折行放进版心，不能顶到边框外面去", 0, None),
        ];
        for v in scenes {
            let e = v["elements"].as_array().unwrap();
            assert!(e.len() <= ELEMENT_BUDGET);
            for el in e {
                assert!(el["x"].as_i64().unwrap() >= 0);
                assert!(el["y"].as_i64().unwrap() < 300);
            }
        }
    }

    #[test]
    fn opencode_voice_target_uses_cli_wording() {
        let targets = vec![crate::voice::Target {
            session: "ses_de4130a03ffeYiIdTa33NDpOXs".into(),
            title: "GitHub 迁移建议".into(),
            source: "opencode".into(),
        }];
        let mut d = crate::voice::Draft::new("把今天的会议纪要整理成三条要点".into(), 2.0, targets, 0);
        let s = voice(&d, 0, None).to_string();
        assert!(s.contains("选定"), "opencode 不该提示粘贴到输入框：{s}");
        assert!(!s.contains("粘贴到输入框"), "{s}");
        d.pasted = true;
        let s2 = voice(&d, 0, None).to_string();
        assert!(s2.contains("已选定会话，再按一次发送"), "{s2}");
    }

    #[test]
    fn voice_draft_cycles_between_sessions_only_when_there_are_two() {
        let t = |s: &str| crate::voice::Target {
            session: s.into(),
            title: s.into(),
            source: "workbuddy".into(),
        };
        let mut one = crate::voice::Draft::new("x".into(), 1.0, vec![t("a")], 0);
        one.cycle(1);
        one.cycle(-1);
        assert_eq!(one.index, 0, "只有一个目标时按键不该改变选择");

        let mut two = crate::voice::Draft::new("x".into(), 1.0, vec![t("a"), t("b")], 0);
        two.cycle(1);
        assert_eq!(two.target().unwrap().session, "b");
        two.cycle(1);
        assert_eq!(two.target().unwrap().session, "a", "到末尾要绕回第一个");
        two.cycle(-1);
        assert_eq!(two.target().unwrap().session, "b", "往前也要绕");
    }

    #[test]
    fn pasted_draft_stops_cycling_targets() {
        let t = |s: &str| crate::voice::Target {
            session: s.into(),
            title: s.into(),
            source: "workbuddy".into(),
        };
        let mut d = crate::voice::Draft::new("x".into(), 1.0, vec![t("a"), t("b")], 0);
        d.pasted = true;
        d.cycle(1);
        assert_eq!(
            d.target().unwrap().session,
            "a",
            "已经粘贴后不能再换目标——文字留在原会话的输入框里"
        );
    }

    #[test]
    fn summary_pages_wrap_and_respect_the_reading_area() {
        // 一段远超一页的文本：要分成多页、每页不超行数、每行不超宽。
        let text = "第一段结论。\n".to_string() + &"很长的说明文字，用来填满好几页。".repeat(40);
        let pages = summary_pages(&text);
        assert!(pages.len() > 1, "长文本必须分页");
        assert!(pages.len() <= SUMMARY_MAX_PAGES);
        for page in &pages {
            assert!(!page.is_empty());
            assert!(page.len() <= SUMMARY_LINES + 1);
            for line in page {
                let w: f32 = line
                    .chars()
                    .map(|c| if c.is_ascii() { 0.6 } else { 2.0 })
                    .sum();
                assert!(w <= (SUMMARY_LINE_CHARS * 2) as f32 + 0.1, "行超宽：{line}");
            }
        }
        // 短文本只有一页，空文本也返回一页（渲染端据此显示占位文案）。
        assert_eq!(summary_pages("就一句话").len(), 1);
        assert_eq!(summary_pages("").len(), 1);
    }

    #[test]
    fn summary_scene_stays_inside_the_canvas() {
        let task = Task {
            event: crate::model::Event {
                task_id: "t".into(),
                thread_id: None,
                seq: 1,
                status: Status::Done,
                title: "把项目文档补齐并发布".into(),
                detail: String::new(),
                agent: "WorkBuddy".into(),
                summary: "结论：三处文档已更新。\n".to_string() + &"细节。".repeat(200),
            },
            source: "workbuddy".into(),
            updated_at: 1_700_000_000,
            stale: false,
        };
        let (scene, total) = summary(&task, 0, None);
        assert!(total > 1);
        let e = scene["elements"].as_array().unwrap();
        assert!(e.len() <= 80);
        for el in e {
            assert!(el["x"].as_i64().unwrap() >= 0);
            assert!(el["y"].as_i64().unwrap() < 300);
        }
    }

    #[test]
    fn same_screen_shows_all_tasks_without_pagination() {
        for count in [1usize, 2, 3] {
            let mut m = Model::default();
            for i in 0..count {
                m.apply(
                    crate::model::Event {
                        task_id: format!("task-{i}"),
                        thread_id: Some(format!("chat-{i}")),
                        seq: 1,
                        status: Status::Working,
                        title: format!("任务名称{i}"),
                        detail: "正在执行命令".into(),
                        agent: "WorkBuddy".into(),
                        summary: String::new(),
                    },
                    "workbuddy",
                    1,
                )
                .unwrap();
            }
            m.quip = "测试花絮".into();
            let v = draw(&m, 2, 0);
            let s = v.to_string();
            // 不再分页：所有任务同屏出现，没有 "x/y" 页码。
            for i in 0..count {
                assert!(s.contains(&format!("任务名称{i}")), "任务 {i} 必须同屏可见；scene={s}");
            }
            assert!(!s.contains(" 1/2"), "不允许轮播页码");
            assert!(!v.to_string().contains('%'), "活动描述与百分比都不上屏");
            let e = v["elements"].as_array().unwrap();
            assert!(e.len() <= ELEMENT_BUDGET, "同屏元素超预算，实际 {}", e.len());
            // 心跳不改动画面（无轮播、无活动行）。
            let baseline = draw(&m, 2, 0);
            let mut hb = m.tasks[0].event.clone();
            hb.seq = 2;
            m.apply(hb, "workbuddy", 61).unwrap();
            m.quip = "测试花絮".into();
            assert_eq!(baseline, draw(&m, 61, 0), "心跳不应刷新画面");
        }
    }
    #[test]
    fn detail_changes_do_not_force_a_redraw() {
        let mut m = Model::default();
        m.apply(
            crate::model::Event {
                task_id: "task-1".into(),
                thread_id: None,
                seq: 1,
                status: Status::Working,
                title: "接入宠物".into(),
                detail: "正在执行命令".into(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            "workbuddy",
            1,
        )
        .unwrap();
        let s = draw(&m, 2, 0).to_string();
        // 单 Agent 走详情版式：标题要在。实施状态由详情版式自己决定。
        assert!(s.contains("接入宠物"), "任务标题仍要看得见");
    }
    #[test]
    fn bottom_bar_shows_credits_and_quip() {
        let mut m = Model::default();
        m.apply(
            crate::model::Event {
                task_id: "task-1".into(),
                thread_id: None,
                seq: 1,
                status: Status::Working,
                title: "接入宠物".into(),
                detail: String::new(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            "workbuddy",
            1,
        )
        .unwrap();
        // 没有上下文数据时保持原标签；花絮短语随 apply 已换好、且来自短语池。
        let s = draw(&m, 2, 0).to_string();
        assert!(s.contains("WorkBuddy · 本机"), "无上下文数据回退到 Agent 名");
        assert!(!s.contains("上下选任务"), "按键提示已下线");
        assert!(
            crate::model::quip_pool().contains(&m.quip.as_str()),
            "花絮必须来自短语池"
        );

        // 有上下文数据时左下角换成 token 消耗，右下角显示花絮。
        m.ctx_used = Some(119222);
        m.ctx_size = Some(300000);
        let s = draw(&m, 2, 0).to_string();
        assert!(
            s.contains("已用 119K tokens"),
            "左下角应显示上下文占用：{s}"
        );
        assert!(s.contains(&m.quip), "右下角应显示花絮短语");
    }

    /// 「看总结」只在任务完成之后激发。执行中哪怕上一轮遗留了带总结的
    /// 完成记录（last_terminal），右下角也必须是花絮，不能提前亮起入口。
    #[test]
    fn running_task_shows_quip_not_summary_hint() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(crate::model::Event {
            task_id: "done-1".into(), thread_id: Some("chat-done".into()), seq: 1,
            status: Status::Done, title: "微信阅读".into(), detail: String::new(),
            agent: "WorkBuddy".into(), summary: "这次读完了三章，记了五条笔记".into(),
        }, "workbuddy", now).unwrap();
        // 最新任务还在跑：这一轮没结束，历史总结不能当「这一轮能看」。
        m.apply(crate::model::Event {
            task_id: "work-1".into(), thread_id: Some("chat-work".into()), seq: 2,
            status: Status::Working, title: "整理会议纪要".into(), detail: "正在读取".into(),
            agent: "WorkBuddy".into(), summary: String::new(),
        }, "workbuddy", now + 1).unwrap();
        m.quip = "正在整理花絮".into();
        let s = draw(&m, now + 1, 0).to_string();
        assert!(!s.contains("↓ 看总结"), "执行中不该出现看总结：{s}");
        assert!(s.contains("正在整理花絮"), "执行中右下角应是花絮：{s}");
    }

    /// 任务真的完成了（没有别的在跑），才给「↓ 看总结」入口。
    #[test]
    fn done_task_shows_summary_hint() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(crate::model::Event {
            task_id: "done-1".into(), thread_id: Some("chat-done".into()), seq: 1,
            status: Status::Done, title: "微信阅读".into(), detail: String::new(),
            agent: "WorkBuddy".into(), summary: "这次读完了三章，记了五条笔记".into(),
        }, "workbuddy", now).unwrap();
        let s = draw(&m, now + 1, 0).to_string();
        assert!(s.contains("↓ 看总结"), "完成态且带总结应显示入口：{s}");
    }

    /// opencode 完成页的总结入口和 WorkBuddy 同一套逻辑。
    #[test]
    fn opencode_done_task_shows_summary_hint() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(crate::model::Event {
            task_id: "oc-done".into(), thread_id: Some("ses_done".into()), seq: 1,
            status: Status::Done, title: "GitHub 迁移建议".into(), detail: "共用时2分".into(),
            agent: "opencode".into(), summary: "结论：仓库已改名，旧目录已清理。".into(),
        }, "opencode", now).unwrap();
        let s = draw(&m, now + 1, 0).to_string();
        assert!(s.contains("↓ 看总结"), "opencode 完成态也应给总结入口：{s}");
        assert!(s.contains("GitHub 迁移建议"), "标题仍要在：{s}");
    }

    /// 同 Agent 两个活跃任务，solo 版式也要两条都显示。
    #[test]
    fn solo_shows_all_tasks_of_one_agent() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        for (id, title) in [("t1", "整理会议纪要"), ("t2", "写本周周报")] {
            m.apply(crate::model::Event {
                task_id: id.into(), thread_id: Some(format!("{id}-chat")), seq: 1,
                status: Status::Working, title: title.into(), detail: "正在读取文件".into(),
                agent: "WorkBuddy".into(), summary: String::new(),
            }, "workbuddy", now).unwrap();
        }
        m.ctx_used = Some(42000);
        m.ctx_size = Some(300000);
        let s = draw(&m, now, 0).to_string();
        assert!(s.contains("整理会议纪要"), "第一条任务要在：{s}");
        assert!(s.contains("写本周周报"), "第二条任务也要在：{s}");
        assert!(s.contains("已用 42K tokens"), "单 Agent 左下角给 token，不是前台：{s}");
        assert!(!s.contains("前台 ·"), "单 Agent 不该显示前台 Agent");
    }

    #[test]
    fn token_label_shows_usage_for_single_task() {
        let mut m = Model {
            ctx_used: Some(119222),
            ctx_size: Some(300000),
            ..Model::default()
        };
        assert_eq!(token_label(&m).as_deref(), Some("已用 119K tokens"));
        m.ctx_used = Some(880);
        assert_eq!(token_label(&m).as_deref(), Some("已用 880 tokens"));
        m.ctx_size = None;
        assert_eq!(token_label(&m), None, "没有窗口大小就不编造数字");
        m.opencode_tokens = Some(3_012_400);
        assert_eq!(token_label(&m).as_deref(), Some("已用 3.0M tokens"));
    }

    /// opencode 左下角用的是它界面那个 Context / %used，不是五项累计总量。
    #[test]
    fn opencode_ctx_label_matches_tui_number() {
        let m = Model {
            opencode_ctx_used: Some(92_222),
            opencode_ctx_size: Some(1_048_576),
            opencode_tokens: Some(2_900_000),
            ..Model::default()
        };
        assert_eq!(opencode_ctx_label(&m).as_deref(), Some("已用 92.2K (9%)"));
        let m = Model {
            opencode_ctx_used: Some(1_200),
            opencode_ctx_size: Some(8_000),
            ..Model::default()
        };
        assert_eq!(opencode_ctx_label(&m).as_deref(), Some("已用 1.2K (15%)"));
        let m = Model {
            opencode_ctx_used: Some(100),
            ..Model::default()
        };
        assert_eq!(opencode_ctx_label(&m), None, "没有窗口大小就不编造百分比");
    }

    /// 目录里查不到窗口大小时，至少要报 token 数，不能退回「opencode · 本机」。
    #[test]
    fn opencode_without_window_still_shows_token_count() {
        let mut m = Model {
            opencode_ctx_used: Some(632_600),
            opencode_ctx_size: None,
            ..Model::default()
        };
        m.apply(crate::model::Event {
            task_id: "oc-1".into(), thread_id: None, seq: 1,
            status: Status::Working, title: "嘉立创EDA扩展API绘制PCB".into(),
            detail: String::new(), agent: "opencode".into(), summary: String::new(),
        }, "opencode", 1).unwrap();
        let scene = draw(&m, 2, 0).to_string();
        assert!(scene.contains("已用 633K tokens"), "应退化成 token 数：{scene}");
        assert!(!scene.contains("opencode · 本机"), "不该退回 Agent 名：{scene}");
    }

    /// 多任务时左下角显示前台 Agent，单任务时换成 token。
    #[test]
    fn bottom_left_switches_between_foreground_and_tokens() {
        let mut m = Model::default();
        m.ctx_used = Some(42000);
        m.ctx_size = Some(300000);
        m.apply(crate::model::Event {
            task_id: "t1".into(), thread_id: Some("c1".into()), seq: 1,
            status: Status::Working, title: "只有一个任务".into(),
            detail: String::new(), agent: "WorkBuddy".into(), summary: String::new(),
        }, "workbuddy", 1).unwrap();
        let one = draw(&m, 2, 0).to_string();
        assert!(one.contains("已用 42K tokens"), "单任务应显示 token：{one}");
        assert!(!one.contains("前台 ·"), "单任务不该显示前台");

        m.apply(crate::model::Event {
            task_id: "t2".into(), thread_id: Some("c2".into()), seq: 1,
            status: Status::Working, title: "第二个任务".into(),
            detail: String::new(), agent: "豆包工作".into(), summary: String::new(),
        }, "doubao", 2).unwrap();
        let many = draw(&m, 3, 0).to_string();
        assert!(many.contains("前台 · 豆包工作"), "多任务应显示排最上面的 Agent：{many}");
        assert!(!many.contains("tokens"), "多任务不该再显示 token");
    }

    /// 没有别的在跑时，跑完的那一行仍要留任务名和本次用时——
    /// 否则回头看屏幕不知道刚才做完了什么，总结入口也没地方挂。
    #[test]
    fn finished_doubao_row_keeps_title_and_elapsed_when_idle() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(
            crate::model::Event {
                task_id: "db-finished".into(),
                thread_id: Some("豆包会话".into()),
                seq: 2,
                status: Status::Done,
                title: "整理本周待办".into(),
                detail: "共用时1分".into(),
                agent: "豆包工作".into(),
                summary: String::new(),
            },
            "doubao",
            now,
        )
        .unwrap();
        let s = draw(&m, now, 0).to_string();
        assert!(s.contains("整理本周待办"), "完成行要留任务名：{s}");
        assert!(s.contains("共用时1分"), "完成行要留本次用时：{s}");
    }

    /// 单 Agent 工作态：状态行要带名字（「WorkBuddy 正在工作」），
    /// 标题加粗且只显示一行，超长直接 ... 截断、不折行挤占布局。
    #[test]
    fn solo_status_has_name_and_title_is_single_line() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(crate::model::Event {
            task_id: "long-title".into(),
            thread_id: Some("long-title-chat".into()), seq: 1,
            status: Status::Working,
            title: "这是一个非常非常长长长长长长长长长长长长长长长长长长长长长长长长长的任务标题".into(),
            detail: "正在执行命令".into(), agent: "WorkBuddy".into(), summary: String::new(),
        }, "workbuddy", now).unwrap();
        let v = draw(&m, now, 0);
        let s = v.to_string();
        // 名字与状态都在屏上，且是同一行（y=116）。
        assert!(s.contains("WorkBuddy"), "状态行要有 Agent 名字：{s}");
        assert!(s.contains("正在工作"), "状态词要在：{s}");
        let elems = v["elements"].as_array().unwrap();
        let name_el = elems.iter().find(|el| el["content"].as_str() == Some("WorkBuddy"));
        let status_el = elems.iter().find(|el| el["content"].as_str() == Some("正在工作"));
        assert!(name_el.is_some() && status_el.is_some(), "名字与状态应分成两段绘制");
        assert_eq!(name_el.unwrap()["y"], status_el.unwrap()["y"], "名字与状态同一行");
        // 标题单行 + ... 截断：只出现一个标题元素，且带省略号。
        let title_els: Vec<_> = elems.iter().filter(|el| {
            el["content"].as_str().is_some_and(|c| c.contains("这是一个非常"))
        }).collect();
        assert_eq!(title_els.len(), 1, "标题只能有一个元素（单行）：{s}");
        assert!(title_els[0]["content"].as_str().unwrap().ends_with("..."), "超长标题要 ... 截断");
        assert_eq!(title_els[0]["weight"], "bold", "单 Agent 标题要加粗");
    }

    /// Agent 名字必须完整显示，不能被截断成「DeepSeek Har…」。
    /// 名字长就用小一号字，但内容必须一字不少；这是「完整 Agent 信息」的底线。
    #[test]
    fn agent_name_never_truncated_regardless_of_length() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        let long_name = "DeepSeek Harness";
        // 把 workbuddy 的显示名改成长名字，验证 solo 与多 Agent 两条路径。
        m.settings.agents.entry("workbuddy".into()).or_default().name = long_name.into();
        m.apply(crate::model::Event {
            task_id: "long-name".into(), thread_id: Some("long-name-chat".into()), seq: 1,
            status: Status::Working, title: "整理知识库".into(),
            detail: "正在读取文件".into(), agent: "WorkBuddy".into(), summary: String::new(),
        }, "workbuddy", now).unwrap();
        // 单 Agent（solo）
        let v = draw(&m, now, 0);
        let name_els: Vec<_> = v["elements"].as_array().unwrap().iter()
            .filter(|el| el["content"].as_str() == Some(long_name)).collect();
        assert_eq!(name_els.len(), 1, "solo 要完整画出长名字：{}", v.to_string());
        assert!(name_els[0]["size"].as_i64().unwrap() < 22, "长名字应降字号以放下");

        // 多 Agent：再加一只，仍要完整显示。
        m.apply(crate::model::Event {
            task_id: "db".into(), thread_id: Some("db-chat".into()), seq: 1,
            status: Status::Working, title: "整理阅读笔记".into(),
            detail: "正在读取".into(), agent: "豆包工作".into(), summary: String::new(),
        }, "doubao", now).unwrap();
        let v2 = draw(&m, now, 0);
        let name_els2: Vec<_> = v2["elements"].as_array().unwrap().iter()
            .filter(|el| el["content"].as_str() == Some(long_name)).collect();
        assert_eq!(name_els2.len(), 1, "多 Agent 也要完整画出长名字：{}", v2.to_string());
    }

    #[test]
    fn waiting_shows_call_to_action() {
        let mut m = Model::default();
        m.apply(
            crate::model::Event {
                task_id: "task-1".into(),
                thread_id: None,
                seq: 1,
                status: Status::Waiting,
                title: "接入宠物".into(),
                detail: "采用哪种推送策略？".into(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            "workbuddy",
            1,
        )
        .unwrap();
        let v = draw(&m, 2, 0).to_string();
        assert!(v.contains("等你处理"), "状态角标要在");
        assert!(v.contains("请回到电脑确认"), "要有回电脑的指引");
        assert!(v.contains("设备仅作提示"), "底部提示改为仅提示");
    }
    /// 只剩一只 Agent 时要回到「AI 工作搭子」那一屏：大标题、状态、任务标题、
    /// 实施状态，而不是多 Agent 的错开布局——一只的时候它只会空掉一大片。
    #[test]
    fn solo_agent_returns_to_original_layout() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(
            crate::model::Event {
                task_id: "wb-solo".into(),
                thread_id: Some("wb-solo-chat".into()),
                seq: 1,
                status: Status::Working,
                title: "整理这周的会议纪要".into(),
                detail: "正在读取 12 个文件".into(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            "workbuddy",
            now,
        )
        .unwrap();
        // 给一段上下文用量，否则左下角退回「WorkBuddy · 本机」而不是 token。
        m.ctx_used = Some(182_000);
        m.ctx_size = Some(300_000);
        // 豆包没任务、时间戳太旧，按闲置隐藏规则退场，画面只剩一只。
        let v = draw(&m, now, 0);
        let s = v.to_string();
        assert!(s.contains("AI 工作搭子"), "单 Agent 应还原大标题版式：{s}");
        assert!(s.contains("整理这周的会议纪要"), "任务标题要上屏");
        assert!(s.contains("持续跟踪任务执行"), "进展一行要上屏");
        assert!(s.contains("当前实施状态：正在读取 12 个文件"), "实施状态要上屏：{s}");
        assert!(s.contains("ZECTRIX / AI DESKTOP PET"), "顶栏保持最新样式");
        assert!(!s.contains("前台 ·"), "单任务左下角给 token，不是前台 Agent");
        assert!(s.contains("已用"), "单任务左下角要给 token 消耗：{s}");
    }

    /// 等待处理时，solo 版式也要把「请回到电脑确认」摆出来。
    #[test]
    fn solo_waiting_shows_confirmation_badge() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(
            crate::model::Event {
                task_id: "wb-ask".into(),
                thread_id: Some("wb-ask-chat".into()),
                seq: 1,
                status: Status::Waiting,
                title: "接口该返回哪些字段".into(),
                detail: "你希望用哪个方案".into(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            "workbuddy",
            now,
        )
        .unwrap();
        let s = draw(&m, now, 0).to_string();
        assert!(s.contains("请回到电脑确认"), "要留一句回电脑的指引：{s}");
        assert!(s.contains("你希望用哪个方案"), "题干要上屏，说清确认什么");
    }

    /// 双 Agent 时「等你处理」角标要落在行底「请在电脑上确认」右边那块空地上。
    /// 之前它紧贴名字，黑底把「WorkBuddy」的尾字母和下面标题一起盖掉了。
    #[test]
    fn multi_waiting_badge_sits_next_to_the_hint() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(
            crate::model::Event {
                task_id: "oc-1".into(),
                thread_id: Some("oc-1".into()),
                seq: 1,
                status: Status::Working,
                title: "算算帐记账APP项目".into(),
                detail: "正在执行命令 rg".into(),
                agent: "opencode".into(),
                summary: String::new(),
            },
            "opencode",
            now,
        )
        .unwrap();
        m.apply(
            crate::model::Event {
                task_id: "wb-1".into(),
                thread_id: Some("wb-1".into()),
                seq: 1,
                status: Status::Waiting,
                title: "清理 Trae 残留文件".into(),
                detail: "这次要清理哪些内容？".into(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            "workbuddy",
            now - 1,
        )
        .unwrap();
        let v = draw(&m, now, 0);
        let els = v["elements"].as_array().unwrap();
        let find = |needle: &str| {
            els.iter()
                .find(|e| e["content"].as_str() == Some(needle))
                .cloned()
                .unwrap_or_else(|| panic!("缺少「{needle}」：{v}"))
        };
        let chip = find("等你处理");
        let hint = find("请在电脑上确认");
        let name = find("WorkBuddy");
        let (cx, cy) = (chip["x"].as_i64().unwrap(), chip["y"].as_i64().unwrap());
        let (hx, hy) = (hint["x"].as_i64().unwrap(), hint["y"].as_i64().unwrap());
        let ny = name["y"].as_i64().unwrap();
        assert!((cy - hy).abs() <= 6, "角标应与指引同一行：角标 y={cy}，指引 y={hy}");
        assert!(cx > hx + 60, "角标应在指引右侧：角标 x={cx}，指引 x={hx}");
        assert!(cy > ny + 60, "角标不能贴在名字那一行：角标 y={cy}，名字 y={ny}");
    }

    /// 顶栏右上角：实时胶囊已取消，有电量时画电池（实心黑底白字 + 右侧凸头），
    /// 没电量时留空；演示画面只留「演示」胶囊、不画电池。
    #[test]
    fn top_bar_shows_battery_and_drops_live_badge() {
        let mut m = Model::default();
        m.apply(
            crate::model::Event {
                task_id: "t".into(),
                thread_id: None,
                seq: 1,
                status: Status::Working,
                title: "算算帐记账APP项目".into(),
                detail: "正在执行命令 rg".into(),
                agent: "opencode".into(),
                summary: String::new(),
            },
            "opencode",
            1,
        )
        .unwrap();
        // 没有电量读数：不画电池，也不再出现「实时」。
        let s = draw(&m, 2, 0).to_string();
        assert!(!s.contains("实时"), "实时胶囊已取消：{s}");
        assert!(!s.contains("\"content\":\"86\""), "没有读数时不该画电池：{s}");

        m.device_battery = Some(86);
        let v = draw(&m, 2, 0);
        let els = v["elements"].as_array().unwrap();
        let num = els
            .iter()
            .find(|e| e["content"].as_str() == Some("86"))
            .cloned()
            .unwrap_or_else(|| panic!("要有电量数字：{v}"));
        assert_eq!(num["color"].as_i64(), Some(255), "数字要反白：{v}");
        assert_eq!(num["align"].as_str(), Some("center"), "数字在电池里居中：{v}");
        // 电池身体贴最右：右缘 384，且没有被画布裁掉。图标比上一版小一圈（32×16）。
        let body = els
            .iter()
            .find(|e| e["type"] == "rect" && e["h"].as_i64() == Some(16) && e["w"].as_i64() == Some(32))
            .cloned()
            .unwrap_or_else(|| panic!("缺少电池身体：{v}"));
        let bx = body["x"].as_i64().unwrap() as i32;
        let bw = body["w"].as_i64().unwrap() as i32;
        assert_eq!(bx + bw, 379, "电池身体右缘应为 379（凸头占 381~384）：{v}");
        let nub = els
            .iter()
            .find(|e| e["type"] == "rect" && e["w"].as_i64() == Some(3) && e["h"].as_i64() == Some(7))
            .cloned()
            .unwrap_or_else(|| panic!("缺少电池凸头：{v}"));
        assert_eq!(nub["x"].as_i64().unwrap() + 3, 384, "凸头贴到最右 384：{v}");
        assert_eq!(num["size"].as_i64(), Some(10), "缩小后数字字号跟着降：{v}");
        // 没充电：不画闪电。
        assert!(
            !els.iter().any(|e| e["type"] == "bitmap"),
            "未充电时不该出现闪电：{v}"
        );

        // 充电中：电池左侧多一个小闪电，整体仍不越过右缘 384。
        m.device_charging = true;
        let cv = draw(&m, 2, 0);
        let bolt = cv["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["type"] == "bitmap")
            .cloned()
            .unwrap_or_else(|| panic!("充电时要有闪电：{cv}"));
        let bolt_x = bolt["x"].as_i64().unwrap() as i32;
        let bolt_y = bolt["y"].as_i64().unwrap() as i32;
        let rows = bolt["rows"].as_array().unwrap();
        assert_eq!(rows.len(), BOLT_H as usize, "闪电点阵高度应为 {BOLT_H}：{cv}");
        assert_eq!(bolt_x, bx - BOLT_GAP - BOLT_W, "闪电紧贴电池左侧留 {BOLT_GAP}px 间隙：{cv}");
        assert_eq!(bolt_y, 6 + (BATTERY_BODY_H - BOLT_H) / 2, "闪电与电池垂直居中：{cv}");
        for r in rows {
            assert!(r.as_str().unwrap().chars().count() <= BOLT_W as usize, "闪电点阵宽度不能超过 {BOLT_W}：{cv}");
        }
        // 点阵里确实有墨点，不是一张空图。
        assert!(rows.iter().any(|r| r.as_str().unwrap().contains('#')));

        // 演示画面：只留「演示」，不画电池。
        m.demo = Some(Status::Working);
        let ds = draw(&m, 2, 0).to_string();
        assert!(ds.contains("演示"), "演示画面要保留演示胶囊：{ds}");
        assert!(!ds.contains("\"content\":\"86\""), "演示画面不画电池：{ds}");
    }

    /// 任务总结页 / 语音投递页右上角原本就有胶囊：电池来了要往左让位，
    /// 电池永远最右，两块不能叠在一起。
    #[test]
    fn existing_pills_make_room_for_battery() {
        let task = Task {
            event: crate::model::Event {
                task_id: "t".into(),
                thread_id: None,
                seq: 1,
                status: Status::Done,
                title: "把项目文档补齐并发布".into(),
                detail: String::new(),
                agent: "WorkBuddy".into(),
                summary: "结论：三处文档已更新。".into(),
            },
            source: "workbuddy".into(),
            updated_at: 1_700_000_000,
            stale: false,
        };
        let targets = vec![crate::voice::Target {
            session: "a".into(),
            title: "基础固件编译".into(),
            source: "workbuddy".into(),
        }];
        let d = crate::voice::Draft::new("把会议纪要整理成三条要点".into(), 3.2, targets, 100);
        let scenes = [
            summary(&task, 0, Some((86, false))).0,
            summary(&task, 0, Some((86, true))).0,
            summary(&task, 0, None).0,
            voice(&d, 100, Some((86, false))),
            voice(&d, 100, Some((86, true))),
            voice(&d, 100, None),
            voice_note("正在识别…", "松手后在本机转写", 2, Some((86, false))),
            voice_note("正在识别…", "松手后在本机转写", 2, Some((86, true))),
        ];
        for v in scenes {
            let els = v["elements"].as_array().unwrap();
            // 所有右上角黑块都必须在画布内，且不能压到 x=384 之外。
            let mut pill_right = None;
            let mut battery_left = None;
            for e in els {
                if e["type"] == "bitmap" {
                    // 充电闪电也算电量区的一部分：胶囊必须让到闪电左边。
                    let x = e["x"].as_i64().unwrap();
                    battery_left = Some(battery_left.map_or(x, |b: i64| b.min(x)));
                    continue;
                }
                if e["type"] != "rect" {
                    continue;
                }
                let (x, y, w, h) = (
                    e["x"].as_i64().unwrap(),
                    e["y"].as_i64().unwrap(),
                    e["w"].as_i64().unwrap(),
                    e["h"].as_i64().unwrap(),
                );
                if y > 12 {
                    continue;
                }
                assert!(x + w <= 384, "右上角元素出界：{v}");
                if h == 16 && w == 32 {
                    battery_left = Some(x);
                } else if h >= 21 && w >= 50 {
                    pill_right = Some(x + w);
                }
            }
            if let Some(bl) = battery_left {
                if let Some(pr) = pill_right {
                    assert!(pr <= bl, "胶囊要给电池（含闪电）让位，不能叠在一起：{v}");
                }
            }
        }
        // 没有电池时胶囊仍贴最右。
        let v = summary(&task, 0, None).0;
        let pill = v["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["type"] == "rect" && e["w"].as_i64() == Some(58))
            .cloned()
            .unwrap();
        assert_eq!(pill["x"].as_i64().unwrap() + 58, 384, "无电池时胶囊贴最右：{v}");
    }

    /// 多 Agent 行里同一 Agent 有多条任务时，「等你处理」不能再以黑块贴在
    /// 名字后面（实拍把 WorkBuddy 的尾字母盖掉了）；改成名字后写普通状态词，
    /// 角标挂到等待那条任务自己的标题行上。
    #[test]
    fn multi_agent_multi_task_waiting_chip_goes_on_task_line() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.apply(
            crate::model::Event {
                task_id: "wb-1".into(),
                thread_id: Some("wb-1".into()),
                seq: 1,
                status: Status::Waiting,
                title: "AI桌搭".into(),
                detail: "墨水屏只有黑白，电池图标按哪种画？".into(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            "workbuddy",
            now,
        )
        .unwrap();
        m.apply(
            crate::model::Event {
                task_id: "wb-2".into(),
                thread_id: Some("wb-2".into()),
                seq: 1,
                status: Status::Working,
                title: "算算帐App开发".into(),
                detail: "正在处理任务".into(),
                agent: "WorkBuddy".into(),
                summary: String::new(),
            },
            "workbuddy",
            now - 10,
        )
        .unwrap();
        m.apply(
            crate::model::Event {
                task_id: "oc-1".into(),
                thread_id: Some("oc-1".into()),
                seq: 1,
                status: Status::Working,
                title: "task-round45 模拟".into(),
                detail: "正在写文件".into(),
                agent: "opencode".into(),
                summary: String::new(),
            },
            "opencode",
            now - 20,
        )
        .unwrap();
        let v = draw(&m, now, 0);
        let els = v["elements"].as_array().unwrap();
        let name = els
            .iter()
            .find(|e| e["content"].as_str() == Some("WorkBuddy"))
            .cloned()
            .unwrap_or_else(|| panic!("缺少名字：{v}"));
        let nx = name["x"].as_i64().unwrap();
        let ny = name["y"].as_i64().unwrap();
        // 名字的绘制宽度要给足（实测 WorkBuddy 比估算宽 9px），不能被裁掉。
        let limit = name["width_limit"].as_i64().unwrap();
        assert!(
            limit >= i64::from(text_width("WorkBuddy", 16, false)) + 12,
            "名字宽度要给足：{v}"
        );
        // 名字那一行附近不能有任何实心黑块压着。
        for e in els {
            if e["type"] != "rect" || e["h"].as_i64().unwrap_or(0) == 0 {
                continue;
            }
            let (x, y, w, h) = (
                e["x"].as_i64().unwrap(),
                e["y"].as_i64().unwrap(),
                e["w"].as_i64().unwrap(),
                e["h"].as_i64().unwrap(),
            );
            let overlap_y = y < ny + 2 && y + h > ny - 14;
            let overlap_x = x < nx + limit && x + w > nx;
            assert!(!(overlap_y && overlap_x), "黑块压到名字了：rect=({x},{y},{w},{h}) 名字=({nx},{ny})：{v}");
        }
        // 角标挂在等待那条任务的标题行（在名字行下面），而不是贴在名字后面。
        let chip = els
            .iter()
            .find(|e| e["content"].as_str() == Some("请确认"))
            .cloned()
            .unwrap_or_else(|| panic!("等待任务要有「请确认」角标：{v}"));
        assert!(chip["y"].as_i64().unwrap() > ny + 20, "角标应在任务行上、不在名字行：{v}");
        // 状态词仍以普通文字写出来。
        let label = els
            .iter()
            .find(|e| e["content"].as_str() == Some("等你处理"))
            .cloned()
            .unwrap_or_else(|| panic!("名字后要写状态词：{v}"));
        assert_eq!(label["color"].as_i64(), None, "状态词是普通黑字，不是黑底角标：{v}");
    }

    /// 同一 Agent 多任务、其中一条在等确认：角标要挂在**它自己那一行**。
    /// 之前是屏幕底部一个大黑块（y 258~278），既分不清在等哪条，又压到了
    /// 底栏横线（274）和「已用 x tokens」上——实拍里直接穿模。
    #[test]
    fn solo_multi_task_waiting_chip_sits_on_its_own_row() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        m.opencode_ctx_used = Some(1_800_000);
        m.opencode_ctx_size = Some(4_194_304);
        m.apply(
            crate::model::Event {
                task_id: "oc-1".into(),
                thread_id: Some("oc-1".into()),
                seq: 1,
                status: Status::Waiting,
                title: "算算帐记账APP项目".into(),
                detail: "dock 栏最终放在哪里？".into(),
                agent: "opencode".into(),
                summary: String::new(),
            },
            "opencode",
            now,
        )
        .unwrap();
        m.apply(
            crate::model::Event {
                task_id: "oc-2".into(),
                thread_id: Some("oc-2".into()),
                seq: 1,
                status: Status::Working,
                title: "墨水屏项目转接板".into(),
                detail: "正在执行命令 rg".into(),
                agent: "opencode".into(),
                summary: String::new(),
            },
            "opencode",
            now - 10,
        )
        .unwrap();
        let v = draw(&m, now, 0);
        let els = v["elements"].as_array().unwrap();
        let find = |n: &str| {
            els.iter()
                .find(|e| e["content"].as_str() == Some(n))
                .cloned()
                .unwrap_or_else(|| panic!("缺少「{n}」：{v}"))
        };
        let title = find("算算帐记账APP项目");
        let chip = find("请确认");
        let ty = title["y"].as_i64().unwrap();
        let (cx, cy) = (chip["x"].as_i64().unwrap(), chip["y"].as_i64().unwrap());
        assert!(
            cy > ty && cy <= ty + 24,
            "角标应贴在等待那条任务的摘要行：标题 y={ty}，角标 y={cy}"
        );
        assert!(cx > 180, "角标靠右摆，别压题干：角标 x={cx}");
        // 屏上任何黑块都不能跨到底栏横线（274）以下，否则就是穿模。
        for e in els {
            if e["type"] == "rect" && e["h"].as_i64().unwrap_or(0) > 0 {
                let y = e["y"].as_i64().unwrap();
                let h = e["h"].as_i64().unwrap();
                assert!(y + h <= 270, "黑块压到底栏：y={y} h={h}（{v}）");
            }
        }
        assert!(v.to_string().contains("已用"), "底栏用量不能被挤掉：{v}");
    }

    #[test]
    fn two_agents_same_screen_stays_within_element_budget() {        let mut m = Model::default();
        m.apply(crate::model::Event {
            task_id: "wb-1".into(), thread_id: Some("wb-chat".into()), seq: 1,
            status: Status::Working, title: "整理知识库索引".into(),
            detail: String::new(), agent: "WorkBuddy".into(), summary: String::new(),
        }, "workbuddy", 1).unwrap();
        m.apply(crate::model::Event {
            task_id: "db-1".into(), thread_id: Some("db-chat".into()), seq: 1,
            status: Status::Working, title: "整理阅读笔记".into(),
            detail: String::new(), agent: "豆包工作".into(), summary: String::new(),
        }, "doubao", 1).unwrap();
        for frame in 0..6 {
            let v = draw(&m, 2, frame);
            let s = v.to_string();
            assert!(s.contains("WorkBuddy") && s.contains("豆包工作"), "两只 Agent 都在跑就要同屏");
            let e = v["elements"].as_array().unwrap();
            assert!(e.len() <= ELEMENT_BUDGET, "双 Agent 元素超限：{}", e.len());
            for el in e {
                assert!(el["x"].as_i64().unwrap() >= 0);
                assert!(el["y"].as_i64().unwrap() < 300);
            }
        }
        // 前台排序：WorkBuddy 在跑、豆包完成 → WorkBuddy 的卡片在上。
        let lines = m.agent_lines(2);
        assert_eq!(lines[0].source, "workbuddy", "有任务在跑的 Agent 要排上面");
    }

    /// 双 Agent 时标题占两行也不能把执行命令内容挤掉；长命令要折成两行。
    /// 用户遇到的现象：WorkBuddy 单显时有「正在执行命令 xx」，同屏时只剩
    /// 「正在执行命令」空壳——根因是标题两行后 detail 起点越过行底被整行跳过。
    #[test]
    fn dual_agent_long_title_keeps_two_line_detail() {
        let mut m = Model::default();
        let now = 1_700_000_000;
        // 标题足够长，确保折成两行。
        m.apply(crate::model::Event {
            task_id: "wb-long".into(), thread_id: Some("wb-long-chat".into()), seq: 1,
            status: Status::Working,
            title: "整理知识库索引并生成一份完整的归档报告".into(),
            detail: "正在执行命令 Remove-Item C:\\Users\\CXF\\AppData\\Local\\Temp\\build\\cache".into(),
            agent: "WorkBuddy".into(), summary: String::new(),
        }, "workbuddy", now).unwrap();
        m.apply(crate::model::Event {
            task_id: "db-long".into(), thread_id: Some("db-long-chat".into()), seq: 1,
            status: Status::Working, title: "整理阅读笔记".into(),
            detail: "正在读取文档".into(), agent: "豆包工作".into(), summary: String::new(),
        }, "doubao", now).unwrap();
        let v = draw(&m, now, 0);
        let s = v.to_string();
        assert!(s.contains("WorkBuddy") && s.contains("豆包工作"), "两只同屏");
        // detail 的关键片段必须上屏，不能只剩空壳。
        assert!(s.contains("正在执行命令"), "detail 要在：{s}");
        assert!(s.contains("Remove-Item"), "长命令内容不能被整行丢弃：{s}");
        // 元素仍在预算内。
        assert!(v["elements"].as_array().unwrap().len() <= ELEMENT_BUDGET);
    }

    /// 一只在跑、另一只已经结束：结束的那只不占行，只留在跑的。
    #[test]
    fn finished_agent_hides_when_another_is_working() {
        let mut m = Model::default();
        m.apply(crate::model::Event {
            task_id: "wb-1".into(), thread_id: Some("wb-chat".into()), seq: 1,
            status: Status::Working, title: "整理知识库索引".into(),
            detail: String::new(), agent: "WorkBuddy".into(), summary: String::new(),
        }, "workbuddy", 1).unwrap();
        m.apply(crate::model::Event {
            task_id: "db-1".into(), thread_id: Some("db-chat".into()), seq: 1,
            status: Status::Done, title: "整理本周待办".into(),
            detail: "共用时1分".into(), agent: "豆包工作".into(), summary: String::new(),
        }, "doubao", 1).unwrap();
        let lines = m.agent_lines(2);
        assert_eq!(lines.len(), 1, "另一只结束后不该再占行：{lines:?}");
        assert_eq!(lines[0].source, "workbuddy");
        let s = draw(&m, 2, 0).to_string();
        assert!(s.contains("整理知识库索引"), "在跑的任务要在");
        assert!(!s.contains("整理本周待办"), "完成的豆包行不该上屏：{s}");
        assert!(!s.contains("共用时1分"), "完成行的用时不该跟着上屏：{s}");
    }

    #[test]
    fn layouts_obey_hub_limits() {
        let mut m = Model::default();
        for s in [
            Status::Working,
            Status::Waiting,
            Status::Done,
            Status::Error,
            Status::Stopped,
            Status::Unknown,
        ] {
            m.demo = Some(s);
            for frame in 0..6 {
                let v = draw(&m, 100, frame);
                let e = v["elements"].as_array().unwrap();
                assert!(e.len() <= ELEMENT_BUDGET);
                for v in e {
                    assert!(v["x"].as_i64().unwrap() >= 0);
                    assert!(v["y"].as_i64().unwrap() < 300);
                }
            }
        }
    }
}





