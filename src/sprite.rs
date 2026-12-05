//! 像素宠物：六只机器猫（WorkBuddy）、小豆（豆包）、小码（opencode）、鲸鱼娘（DSH）。
//!
//! 画在一张 30×40 的灰度点阵上，再按色块合并成矩形交给 `layout`。
//! 之所以不用圆角矩形直接画：墨水屏上像素风的识别度靠硬边和有限色阶，
//! 抗锯齿的圆角会让它看起来像 UI 图形而不是角色。
//!
//! 六只猫共用骨架（头、面罩、腿脚）与状态表达（表情、头顶符号），
//! 只换帽子/服装/道具/配色——这样每套造型的六种状态都自动成立，
//! 也不会因为换装把「同一只猫」画散。

use crate::model::Status;
use serde_json::{json, Value};

/// 可选造型。id 会写进 state.json，改名要同时做旧值迁移。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Skin {
    /// WorkBuddy 默认：星芽喵 —— 星星耳、头顶小芽、大眼睛与圆手。
    #[default]
    Sprout,
    /// 8-bit 全栈冒险家：针织尖帽、绿光剑、圆盾、斗篷。
    Pixel,
    /// 连帽衫里的理财脑：兜帽、算盘、账本。
    Abacus,
    /// 黑金机能风：大耳机、亮色滚边、金条与公文包。
    Fortune,
    /// 白色宇航服：头盔、背包、猫爪旗。
    Astro,
    /// 银头黄帽的摄影猫：毛线帽、条纹衫、背带裤、旁轴相机。
    Lens,
    /// 深棕头、端咖啡的咖啡师：针织帽、绿围巾、马甲与手冲杯。
    Latte,
    /// 豆包专属：齐肩棕发、小芽发夹、黑外套与绿领带的拟人助手。
    Doubao,
    /// opencode 专属：显示器脑袋的终端码灵，屏幕里跑着 `>` 与光标。
    Opencode,
    /// opencode 第二套：耳机机器人 —— 圆头屏幕脸 + 圆手，靠手势表达状态。
    OpencodeBot,
    /// DSH 专属：蓝发女仆造型的鲸鱼娘。
    Whale,
    /// DSH 第二套：照 dsh-TUI 的像素 logo 画的横向小鲸鱼。
    PixelWhale,
}

impl Skin {
    pub const ALL: [Skin; 12] = [
        Skin::Sprout,
        Skin::Pixel,
        Skin::Abacus,
        Skin::Fortune,
        Skin::Astro,
        Skin::Lens,
        Skin::Latte,
        Skin::Doubao,
        Skin::Opencode,
        Skin::OpencodeBot,
        Skin::Whale,
        Skin::PixelWhale,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Skin::Sprout => "sprout",
            Skin::Pixel => "pixel",
            Skin::Abacus => "abacus",
            Skin::Fortune => "fortune",
            Skin::Astro => "astro",
            Skin::Lens => "lens",
            Skin::Latte => "latte",
            Skin::Doubao => "doubao",
            Skin::Opencode => "opencode",
            Skin::OpencodeBot => "opencode-bot",
            Skin::Whale => "whale",
            Skin::PixelWhale => "pixel-whale",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Skin::Sprout => "星芽喵",
            Skin::Pixel => "像素喵",
            Skin::Abacus => "金算喵",
            Skin::Fortune => "暴富喵",
            Skin::Astro => "星际喵",
            Skin::Lens => "镜头喵",
            Skin::Latte => "拿铁喵",
            Skin::Doubao => "小豆",
            Skin::Opencode => "小码",
            Skin::OpencodeBot => "码耳",
            Skin::Whale => "鲸鱼娘",
            Skin::PixelWhale => "像素鲸",
        }
    }

    pub fn desc(self) -> &'static str {
        match self {
            Skin::Sprout => "星星耳 · 头顶小芽 · 大眼睛与圆手",
            Skin::Pixel => "针织尖帽 · 光剑与圆盾 · 8-bit 冒险家",
            Skin::Abacus => "连帽衫 · 算盘与账本 · 数字敏感型",
            Skin::Fortune => "黑金机能外套 · 大耳机 · 金条与公文包",
            Skin::Astro => "白色宇航服 · 头盔与背包 · 猫爪旗",
            Skin::Lens => "黄色毛线帽 · 条纹衫与背带裤 · 旁轴相机",
            Skin::Latte => "针织帽 · 绿围巾与马甲 · 一杯手冲",
            Skin::Doubao => "",
            Skin::Opencode => "",
            Skin::OpencodeBot => "耳机屏幕脸 · 圆手比划 · opencode 第二套",
            Skin::Whale => "鲸鱼娘 · 蓝发女仆 · 白围裙与鲸尾",
            Skin::PixelWhale => "DSH-TUI 像素鲸 · 横向矮胖 · 白肚皮",
        }
    }

    /// 这套造型属于哪个 Agent：`workbuddy` / `doubao` / `opencode` / `dsh`。
    ///
    /// 一只 Agent 一套形象，新接进来的 Agent 必须有自己的新造型：
    /// 六只猫是 WorkBuddy 的图鉴，小豆是豆包的拟人形象，小码是 opencode 的
    /// 终端码灵，小鲸鱼是 DSH 的。混着用会读成「认错了人」。
    pub fn owner(self) -> &'static str {
        match self {
            Skin::Doubao => "doubao",
            Skin::Opencode | Skin::OpencodeBot => "opencode",
            Skin::Whale | Skin::PixelWhale => "dsh",
            _ => "workbuddy",
        }
    }

    /// 某个 Agent 可选的造型。每只 Agent 只有自己那一套/那一组；
    /// 未知 Agent（以后可能加的）不做限制，免得新来源一上来就没有造型可用。
    pub fn for_agent(source: &str) -> Vec<Skin> {
        match source {
            "doubao" | "workbuddy" | "opencode" | "dsh" => {
                Self::ALL.into_iter().filter(|s| s.fits(source)).collect()
            }
            _ => Self::ALL.to_vec(),
        }
    }

    /// 这套造型能不能给这个 Agent 用。
    pub fn fits(self, source: &str) -> bool {
        match source {
            "doubao" => self == Skin::Doubao,
            "opencode" => matches!(self, Skin::Opencode | Skin::OpencodeBot),
            "dsh" => matches!(self, Skin::Whale | Skin::PixelWhale),
            "workbuddy" => matches!(
                self,
                Skin::Sprout
                    | Skin::Pixel
                    | Skin::Abacus
                    | Skin::Fortune
                    | Skin::Astro
                    | Skin::Lens
                    | Skin::Latte
            ),
            _ => true,
        }
    }

    /// 大小写不敏感，同时接受中文名，方便直接照着图鉴的名字敲。
    pub fn parse(value: &str) -> Option<Self> {
        let v = value.trim();
        Self::ALL
            .into_iter()
            .find(|s| s.id().eq_ignore_ascii_case(v) || s.name() == v)
    }
}

const W: i32 = 30;
const H: i32 = 40;

const BLACK: u8 = 0;
const DEEP: u8 = 55;
/// 帽子的灰阶比斗篷再深一档：两者同为织物，但在灰度上必须能分开。
const HAT: u8 = 85;
const CLOTH: u8 = 105;
const METAL: u8 = 152;
const LIGHT: u8 = 208;
const WHITE: u8 = 255;

struct Grid {
    cells: Vec<Option<u8>>,
}

impl Grid {
    fn new() -> Self {
        Self {
            cells: vec![None; (W * H) as usize],
        }
    }

    fn set(&mut self, x: i32, y: i32, c: u8) {
        if x < 0 || y < 0 || x >= W || y >= H {
            return;
        }
        self.cells[(y * W + x) as usize] = Some(c);
    }

    /// 把一块区域擦回透明。画镂空形状（呆毛环内部）时用来盖掉底层椭圆。
    fn erase(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        for y in y0.max(0)..=y1.min(H - 1) {
            for x in x0.max(0)..=x1.min(W - 1) {
                self.cells[(y * W + x) as usize] = None;
            }
        }
    }

    fn get(&self, x: i32, y: i32) -> Option<u8> {
        if x < 0 || y < 0 || x >= W || y >= H {
            None
        } else {
            self.cells[(y * W + x) as usize]
        }
    }

    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u8) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.set(x, y, c);
            }
        }
    }

    /// 圆角矩形；圆角用整数距离判定，边缘保持硬像素。
    fn rrect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, r: i32, c: u8) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = if x < x0 + r {
                    x0 + r - x
                } else if x > x1 - r {
                    x - (x1 - r)
                } else {
                    0
                };
                let dy = if y < y0 + r {
                    y0 + r - y
                } else if y > y1 - r {
                    y - (y1 - r)
                } else {
                    0
                };
                if dx * dx + dy * dy <= r * r + r {
                    self.set(x, y, c);
                }
            }
        }
    }

    fn ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, c: u8) {
        for y in cy - ry..=cy + ry {
            for x in cx - rx..=cx + rx {
                let dx = (x - cx) as f32 / rx as f32;
                let dy = (y - cy) as f32 / ry as f32;
                if dx * dx + dy * dy <= 1.04 {
                    self.set(x, y, c);
                }
            }
        }
    }

    fn circle(&mut self, cx: i32, cy: i32, r: i32, c: u8) {
        for y in cy - r..=cy + r {
            for x in cx - r..=cx + r {
                let (dx, dy) = (x - cx, y - cy);
                if dx * dx + dy * dy <= r * r + r {
                    self.set(x, y, c);
                }
            }
        }
    }

    /// 多边形填充（扫描线）。
    fn poly(&mut self, pts: &[(i32, i32)], c: u8) {
        if pts.len() < 3 {
            return;
        }
        let miny = pts.iter().map(|p| p.1).min().unwrap();
        let maxy = pts.iter().map(|p| p.1).max().unwrap();
        for y in miny..=maxy {
            let mut xs: Vec<f32> = vec![];
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                if (y0 <= y && y < y1) || (y1 <= y && y < y0) {
                    let t = (y - y0) as f32 / (y1 - y0) as f32;
                    xs.push(x0 as f32 + t * (x1 - x0) as f32);
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for pair in xs.chunks(2) {
                if pair.len() == 2 {
                    let a = pair[0].round() as i32;
                    let b = pair[1].round() as i32;
                    for x in a..=b {
                        self.set(x, y, c);
                    }
                }
            }
        }
    }

    /// 同色贪婪合并成矩形。元素数受 Hub v1 的 200 上限约束，合并越彻底越安全。
    fn emit(&self, e: &mut Vec<Value>, ox: i32, oy: i32, p: i32) {
        let mut used = vec![false; (W * H) as usize];
        for y in 0..H {
            for x in 0..W {
                let idx = (y * W + x) as usize;
                if used[idx] || self.cells[idx].is_none() {
                    continue;
                }
                let c = self.cells[idx].unwrap();
                let mut ww = 1;
                while x + ww < W {
                    let j = (y * W + x + ww) as usize;
                    if used[j] || self.cells[j] != Some(c) {
                        break;
                    }
                    ww += 1;
                }
                let mut hh = 1;
                'grow: while y + hh < H {
                    for k in 0..ww {
                        let j = ((y + hh) * W + x + k) as usize;
                        if used[j] || self.cells[j] != Some(c) {
                            break 'grow;
                        }
                    }
                    hh += 1;
                }
                for dy in 0..hh {
                    for dx in 0..ww {
                        used[((y + dy) * W + x + dx) as usize] = true;
                    }
                }
                e.push(json!({
                    "type":"rect",
                    "x": ox + x * p,
                    "y": oy + y * p,
                    "w": ww * p,
                    "h": hh * p,
                    "fill": c
                }));
            }
        }
    }
}

// ── 精细网格 ────────────────────────────────────────────────────────────
// 30×40 的点阵放到 4 倍（120×160 屏幕像素）时，边缘只能落在 4px 的格子上，
// 圆眼、高光、腮红全被吃成方块。精细网格把同一只猫画在 120×160 上，
// 边缘按像素判定，才有地方放下设计稿里的那些细节。
// 只在 p≥4 的大图使用；多 Agent 的小图仍走 draw_compact 的降采样路径。
const FW: i32 = 120;
const FH: i32 = 160;

struct FineGrid {
    cells: Vec<Option<u8>>,
}

impl FineGrid {
    fn new() -> Self {
        Self { cells: vec![None; (FW * FH) as usize] }
    }

    fn set(&mut self, x: i32, y: i32, c: u8) {
        if x < 0 || y < 0 || x >= FW || y >= FH { return; }
        self.cells[(y * FW + x) as usize] = Some(c);
    }

    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: u8) {
        for y in y0..=y1 {
            for x in x0..=x1 { self.set(x, y, c); }
        }
    }

    fn rrect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, r: i32, c: u8) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = if x < x0 + r { x0 + r - x } else if x > x1 - r { x - (x1 - r) } else { 0 };
                let dy = if y < y0 + r { y0 + r - y } else if y > y1 - r { y - (y1 - r) } else { 0 };
                if dx * dx + dy * dy <= r * r + r { self.set(x, y, c); }
            }
        }
    }

    fn ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, c: u8) {
        for y in cy - ry..=cy + ry {
            for x in cx - rx..=cx + rx {
                let dx = (x - cx) as f32 / rx as f32;
                let dy = (y - cy) as f32 / ry as f32;
                if dx * dx + dy * dy <= 1.02 { self.set(x, y, c); }
            }
        }
    }

    fn circle(&mut self, cx: i32, cy: i32, r: i32, c: u8) {
        self.ellipse(cx, cy, r, r, c);
    }

    fn poly(&mut self, pts: &[(i32, i32)], c: u8) {
        if pts.len() < 3 { return; }
        let miny = pts.iter().map(|p| p.1).min().unwrap();
        let maxy = pts.iter().map(|p| p.1).max().unwrap();
        for y in miny..=maxy {
            let mut xs: Vec<f32> = vec![];
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                if (y0 <= y && y < y1) || (y1 <= y && y < y0) {
                    let t = (y - y0) as f32 / (y1 - y0) as f32;
                    xs.push(x0 as f32 + t * (x1 - x0) as f32);
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for pair in xs.chunks(2) {
                if pair.len() == 2 {
                    for x in pair[0].round() as i32..=pair[1].round() as i32 {
                        self.set(x, y, c);
                    }
                }
            }
        }
    }

    /// 同色贪婪合并成矩形，输出时按 p/4 换算到屏幕像素。
    /// 走 PNG 通道，不受早期 Hub 结构化推送的 200 元素上限约束。
    fn emit(&self, e: &mut Vec<Value>, ox: i32, oy: i32, p: i32) {
        let unit = p as f32 / 4.0;
        let sx = |v: i32| -> i32 { (v as f32 * unit).round() as i32 };
        let mut used = vec![false; (FW * FH) as usize];
        for y in 0..FH {
            for x in 0..FW {
                let idx = (y * FW + x) as usize;
                if used[idx] || self.cells[idx].is_none() { continue; }
                let c = self.cells[idx].unwrap();
                let mut ww = 1;
                while x + ww < FW && self.cells[(y * FW + x + ww) as usize] == Some(c) && !used[(y * FW + x + ww) as usize] {
                    ww += 1;
                }
                let mut hh = 1;
                'grow: while y + hh < FH {
                    for k in 0..ww {
                        let j = ((y + hh) * FW + x + k) as usize;
                        if used[j] || self.cells[j] != Some(c) { break 'grow; }
                    }
                    hh += 1;
                }
                for dy in 0..hh {
                    for dx in 0..ww { used[((y + dy) * FW + x + dx) as usize] = true; }
                }
                let px = ox + sx(x);
                let py = oy + sx(y);
                let pw = sx(x + ww) - sx(x);
                let ph = sx(y + hh) - sx(y);
                if pw <= 0 || ph <= 0 { continue; }
                e.push(json!({"type":"rect","x":px,"y":py,"w":pw,"h":ph,"fill":c}));
            }
        }
    }
}

/// 腿脚：四套共用，颜色随服装走。
fn legs(g: &mut Grid, cloth: u8) {
    g.rect(12, 33, 14, 37, cloth);
    g.rect(16, 33, 18, 37, cloth);
    g.rect(11, 37, 14, 38, BLACK);
    g.rect(16, 37, 19, 38, BLACK);
}

/// 猫耳：先落色，之后被头/兜帽盖住，只留尖端。
fn ears(g: &mut Grid, outer: u8, inner: u8) {
    g.poly(&[(2, 13), (5, 1), (10, 13)], outer);
    g.poly(&[(18, 13), (23, 1), (26, 13)], outer);
    g.poly(&[(3, 12), (5, 4), (7, 12)], inner);
    g.poly(&[(21, 12), (23, 4), (25, 12)], inner);
}

/// 黑色面罩：四套共用的「机器猫」底子，表情都画在它上面。
fn visor(g: &mut Grid) {
    g.rrect(7, 13, 21, 22, 4, BLACK);
}

/// 身体与头部：同一套造型的所有状态共用，是「同一只猫」的基准。
fn body(g: &mut Grid, skin: Skin, state: Status) {
    match skin {
        Skin::Sprout => body_sprout(g),
        Skin::Pixel => body_pixel(g, state),
        Skin::Abacus => body_abacus(g),
        Skin::Fortune => body_fortune(g),
        Skin::Astro => body_astro(g),
        Skin::Lens => body_lens(g),
        Skin::Latte => body_latte(g),
        Skin::Doubao => body_doubao(g),
        Skin::Opencode => body_opencode(g),
        Skin::OpencodeBot => body_opencode_bot(g),
        Skin::Whale => body_whale(g),
        Skin::PixelWhale => body_pixel_whale(g),
    }
}

/// 像素喵：斗篷 + 针织尖帽 + 耳机，是最初那版形象。
fn body_pixel(g: &mut Grid, state: Status) {
    // 斗篷：轮廓比躯干宽、颜色比金属深一档，否则整只猫会糊成一团。
    g.poly(&[(7, 22), (23, 22), (22, 35), (8, 35)], CLOTH);
    g.poly(&[(11, 23), (19, 23), (18, 34), (12, 34)], DEEP);

    // 躯干：肩上一道亮边，代替描边勾勒轮廓。
    g.rrect(10, 22, 20, 33, 2, METAL);
    g.rect(10, 22, 20, 22, LIGHT);

    // 腰带与扣。
    g.rect(10, 28, 20, 29, DEEP);
    g.rect(14, 28, 16, 29, LIGHT);

    legs(g, DEEP);
    ears(g, METAL, CLOTH);
    g.ellipse(14, 16, 10, 8, METAL);

    // 耳机挂在两侧，像耳罩。
    for cx in [3, 25] {
        g.circle(cx, 19, 2, DEEP);
        g.circle(cx, 19, 1, METAL);
    }

    visor(g);

    // 针织尖帽：只盖头顶中央，帽身收成尖、向一侧耷拉，末梢绒球。
    g.rrect(10, 5, 19, 7, 1, HAT);
    g.poly(&[(10, 6), (19, 5), (12, 0)], HAT);
    g.rect(10, 0, 12, 1, HAT);
    g.circle(9, 1, 1, LIGHT);
    // 帽檐上两道竖向织纹，比等距打点更像针织。
    g.rect(12, 5, 12, 7, DEEP);
    g.rect(17, 5, 17, 7, DEEP);

    let _ = state;
}

/// 金算喵：深色兜帽把头包住，连帽衫 + 抽绳 + 口袋，剪影是圆的。
fn body_abacus(g: &mut Grid) {
    // 连帽衫：比斗篷方正，下摆敞平。
    g.rrect(8, 22, 22, 35, 3, CLOTH);
    g.rect(8, 22, 22, 22, LIGHT);
    // 兜帽外圈（深色大圆），之后用头盖住下半部，形成帽口。
    g.ellipse(14, 13, 11, 10, DEEP);
    ears(g, DEEP, CLOTH);
    g.ellipse(14, 16, 9, 7, METAL);
    // 帽檐压住额头，兜帽才不像光头。
    g.rect(7, 9, 21, 10, DEEP);
    g.rect(8, 10, 20, 10, CLOTH);
    visor(g);
    // 抽绳两根 + 胸袋。
    g.rect(11, 23, 11, 29, LIGHT);
    g.rect(18, 23, 18, 29, LIGHT);
    g.rect(12, 29, 18, 32, DEEP);
    g.rect(12, 29, 18, 29, LIGHT);
    legs(g, DEEP);
}

/// 暴富喵：近黑的机能外套，靠白色滚边和大耳机把轮廓提出来。
fn body_fortune(g: &mut Grid) {
    g.poly(&[(6, 22), (24, 22), (23, 35), (7, 35)], BLACK);
    g.rrect(10, 23, 20, 33, 2, DEEP);
    // 亮色横领 + 一条浅灰领带：黑外套上唯一的浅色块，识别度全靠它。
    // 早先用两片多边形画 V 领，按行合并后要十几块矩形；换成横条 + 领带
    // 只占 3 块，给六状态的表情与头顶符号留够元素预算。
    g.rect(10, 22, 20, 23, LIGHT);
    g.rect(14, 24, 16, 27, METAL);
    g.set(15, 28, METAL);
    g.rect(14, 30, 16, 30, WHITE);
    legs(g, BLACK);

    ears(g, DEEP, LIGHT);
    // 头用单层深灰 + 顶部一道金属亮边。双层椭圆（亮外圈套暗内圈）
    // 会把每一行的同色像素切成两三段，光头部就吃掉近 20 个元素。
    g.ellipse(14, 16, 10, 8, DEEP);
    g.rect(8, 10, 20, 10, METAL);
    // 大耳机：纯浅灰圆盘比像素喵大一圈，省掉内圈以免把圆盘切碎。
    for cx in [3, 25] {
        g.circle(cx, 18, 3, LIGHT);
    }
    visor(g);
    // 额前扫描条：横线眼之外，再做一道金色眉线。
    g.rect(8, 11, 20, 11, LIGHT);
}

/// 星际喵：白底上画白色宇航服，必须先铺深色描边，否则整个人会消失。
fn body_astro(g: &mut Grid) {
    // 背包从左侧露出一块。
    g.rrect(4, 23, 9, 33, 2, METAL);
    g.rect(4, 25, 9, 25, DEEP);
    // 宇航服主体。
    g.rrect(9, 22, 21, 34, 3, LIGHT);
    g.rect(15, 23, 15, 33, DEEP);
    g.rect(9, 27, 11, 28, DEEP);
    g.rect(18, 27, 21, 28, DEEP);
    // 胸前控制板 + 三颗指示灯。
    g.rect(11, 24, 14, 29, DEEP);
    for y in [25, 27] {
        g.set(12, y, WHITE);
        g.set(13, y, WHITE);
    }
    legs(g, LIGHT);

    // 头盔：深色外圈当描边，内圈浅灰当壳体。
    g.ellipse(14, 15, 11, 10, DEEP);
    g.ellipse(14, 15, 10, 9, LIGHT);
    // 猫耳穿出头盔，做成浅灰小三角。
    g.poly(&[(5, 8), (6, 3), (9, 7)], LIGHT);
    g.poly(&[(19, 7), (22, 3), (23, 8)], LIGHT);
    g.rect(10, 24, 20, 25, DEEP);
    visor(g);
    // 玻璃反光：一道短斜线，别盖住眼睛。
    g.set(8, 14, METAL);
    g.set(9, 14, METAL);
    g.set(9, 15, METAL);
    g.set(10, 15, METAL);
}

/// 镜头喵：银壳头 + 黄毛线帽 + 条纹衫背带裤。
///
/// 30×40 里塞不下原设的所有细节，只留三个识别点：圆顶毛线帽、横条纹衫、
/// 举在手里的旁轴相机。帽子特意比头窄一圈（戴上去才不显得像头盔），
/// 也不加帽子上的徽章——两像素的浅点在放大后会被读成第二张脸。
fn body_lens(g: &mut Grid) {
    // 条纹衫：浅底上压两道深纹，留够浅色才不像补丁。
    g.rect(10, 22, 20, 27, LIGHT);
    for y in [24, 26] {
        g.rect(10, y, 20, y, HAT);
    }
    // 背带裤从腰往下，深色打底。
    g.poly(&[(9, 28), (21, 28), (20, 35), (10, 35)], DEEP);
    // 背带两根：1 像素宽，比裤子浅一档才看得出是带子。
    g.rect(11, 22, 11, 27, CLOTH);
    g.rect(19, 22, 19, 27, CLOTH);
    g.set(11, 27, METAL);
    g.set(19, 27, METAL);
    // 斜挎小包吊在腰侧。
    g.rrect(19, 30, 22, 33, 1, CLOTH);
    g.rect(19, 31, 22, 31, DEEP);
    legs(g, DEEP);

    // 头：银灰外壳，顶上一道亮边当高光。
    g.ellipse(14, 16, 10, 8, METAL);
    g.rect(9, 10, 19, 10, LIGHT);
    // 两侧耳机，比像素喵小一圈并贴着头部，离远了会像飘着的零件。
    for cx in [4, 24] {
        g.circle(cx, 18, 2, DEEP);
        g.circle(cx, 18, 1, METAL);
    }
    visor(g);
    // 毛线帽：圆顶 + 帽檐，比头窄一圈。
    g.ellipse(14, 7, 9, 5, HAT);
    g.rect(6, 9, 22, 9, CLOTH);
}

/// 拿铁喵：通体深棕的咖啡师。
///
/// 绿围巾在灰阶上没有颜色可用，只能靠「脖子一圈 + 垂下的一条」认形状。
/// 杯子是这只猫的识别点，杯身必须留白，否则和深色马甲糊在一起。
fn body_latte(g: &mut Grid) {
    // 马甲：中灰一片，敞开露白衬衫。
    g.rect(10, 22, 20, 34, CLOTH);
    g.poly(&[(12, 22), (16, 22), (15, 27), (13, 27)], LIGHT);
    g.rect(14, 27, 15, 32, LIGHT);
    // 围巾：脖子围一圈，再垂一条到胸前。
    g.rect(10, 21, 20, 22, HAT);
    g.rect(11, 23, 12, 28, HAT);
    // 马甲纽扣。
    g.set(13, 30, METAL);
    legs(g, DEEP);

    // 头：深棕，比马甲再深一档，两者才分得开。
    g.ellipse(14, 16, 10, 8, DEEP);
    g.rect(9, 10, 19, 10, CLOTH);
    visor(g);
    // 针织帽：圆顶 + 亮帽檐收口。帽身用深棕而不是纯黑——
    // 纯黑会和下面的黑面罩连成一块，整颗头变成一顶「黑锅」。
    g.ellipse(14, 7, 9, 5, DEEP);
    g.rect(6, 9, 22, 9, METAL);
    g.rect(7, 3, 21, 3, BLACK);
}

/// 豆包：齐肩棕发 + 头顶小芽发夹 + 黑色连帽外套 + 绿领带 + 百褶裙。
///
/// 参考形象是拟人化的「AI 效率助手」，不是机器猫，所以这套要另起一张脸
/// （见 `face_doubao`）。30×40 装不下五官，识别度全压在剪影上：
/// 齐肩波波头、头顶那点小芽、黑外套里露出的白衬衫领口与领带。
fn body_doubao(g: &mut Grid) {
    // 头发：整块深棕先落，脸和衣服再压上去——这样两侧才留得下鬓发，
    // 而不是让脸直接顶着头发的外轮廓。底线比两侧收一格，发尾才不方。
    g.ellipse(14, 10, 9, 9, HAT);
    g.rect(5, 10, 23, 20, HAT);
    g.rect(6, 21, 22, 21, HAT);

    // 呆毛：头顶一根细发，chibi 的关键小动作。
    g.set(12, 0, HAT);
    g.set(13, 1, HAT);

    // 脸：浅色圆盘压在头发上，四周自然留出鬓发。
    g.ellipse(14, 15, 6, 6, LIGHT);

    // 齐刘海：参考图就是整片齐刘海，留碎发会读成"帽子檐"，也把脸拉长。
    g.rect(8, 9, 20, 11, HAT);

    // 小芽发夹：5×4 的完整芽形——两片叶在上、中间汇合、一根茎垂下。
    // 两片叶等高并列会被读成两颗方块，错开一格又会啃掉头发轮廓，
    // 所以整株画在头发内侧，靠"叶→汇合→茎"的层递读形状。
    g.set(8, 5, LIGHT);
    g.set(10, 5, LIGHT);
    g.rect(7, 6, 8, 6, LIGHT);
    g.rect(10, 6, 11, 6, LIGHT);
    g.rect(8, 7, 10, 7, LIGHT);
    g.set(9, 8, LIGHT);

    // 连帽外套：黑色大廓形。肩比头发窄得多——chibi 的关键就是「大头窄身」，
    // 肩宽接近头宽会立刻变成成年人比例。
    g.rrect(8, 22, 20, 30, 3, BLACK);
    // 帽兜堆在颈后：深灰一道，把头发和外套分开。
    g.rect(10, 22, 18, 22, DEEP);

    // 白衬衫 V 领：整只角色唯一的高亮块，用来断开深发与黑外套。
    g.poly(&[(12, 23), (17, 23), (16, 26), (13, 26)], WHITE);
    // 领带：中调，压在 V 领里——灰阶下这是唯一能读出「绿」的地方。
    g.rect(14, 23, 15, 25, CLOTH);


    // 百褶裙：A 字下摆比外套宽，用亮线勾出褶。褶线只画三道——
    // 四道时同屏两只就顶到 200 元素上限了。
    g.poly(&[(9, 30), (19, 30), (22, 35), (7, 35)], DEEP);
    for x in [10, 14, 18] {
        g.rect(x, 31, x, 33, METAL);
    }

    // 腿与球鞋：肤色短腿 + 黑白球鞋，脚之间留缝，否则两只鞋会连成一条。
    g.rect(11, 35, 12, 37, LIGHT);
    g.rect(17, 35, 18, 37, LIGHT);
    g.rect(9, 38, 13, 38, BLACK);
    g.rect(16, 38, 20, 38, BLACK);
    g.rect(9, 39, 13, 39, WHITE);
    g.rect(16, 39, 20, 39, WHITE);
}

/// opencode：照着应用图标做的码灵。
///
/// 轮廓就是它的官方标识——一块黑色圆角方块，内嵌一圈白色方框，框里是深色屏幕，
/// 胸口再缩印一枚同样的白框。不加耳朵、天线、手持道具：图标本身已经够简洁，
/// 加装饰就会读成「第七只猫」，反而不像 opencode。
/// 六只猫是浅色身体，它是一整块黑，三只同屏时轮廓一眼就能分开。
///
/// 白框走两像素、胸标走两像素、机械臂走三行：一条线的版本在 1 倍点阵（三只同屏）
/// 下只剩一根头发丝，整只看着空。粗细是这只角色唯一的「体格」表达，只能加不能减。
fn body_opencode(g: &mut Grid) {
    // 腿脚先落：五格宽短腿 + 两行黑脚垫，脚比机身宽出一格，站得住。
    g.rect(9, 31, 13, 36, DEEP);
    g.rect(17, 31, 21, 36, DEEP);
    g.rect(8, 37, 14, 38, BLACK);
    g.rect(16, 37, 22, 38, BLACK);

    // 机身：比头窄一档的方壳，灰一档，免得和头连成一整块黑。
    g.rrect(9, 24, 21, 32, 2, DEEP);
    // 胸口这枚白框是图标的缩印：两像素粗的方框、四边等宽、中心一颗指示灯
    // （灯由 face_opencode 按状态点亮，这里先落个底）。
    g.rect(12, 25, 18, 26, WHITE);
    g.rect(12, 29, 18, 30, WHITE);
    g.rect(12, 25, 13, 30, WHITE);
    g.rect(17, 25, 18, 30, WHITE);
    g.set(15, 27, WHITE);

    // 头：黑色圆角方块（图标的底），两像素白框，框内是屏幕。
    // 屏幕仍是 x8..22 / y7..18，加粗只吃外侧的黑边，画面不变。
    g.rrect(3, 2, 27, 22, 4, BLACK);
    g.rrect(6, 5, 24, 20, 3, WHITE);
    g.rect(8, 7, 22, 18, BLACK);
}

/// DSH：鲸鱼娘。
///
/// 已有三只角色都是「站着的人形 / 机形」，这只刻意反过来画：一条圆滚滚的鲸鱼
/// 用尾鳍站住。识别点只留三个——尾鳍当脚、浅色白肚皮、头顶那道水柱；
/// 30 像素宽里再加背鳍、胸鳍纹路、水花，只会糊成一丛海草。
///
/// 轮廓用「深灰外圈 + 中灰本体」两层椭圆画（和星际喵的头盔同一个手法）：
/// 中灰本体在白底上本来就偏淡，少了深色外圈，同屏缩到 1 倍点阵就散架。
/// 白肚皮压在头部以下，既交代了鲸鱼的分色，也给嘴巴留出一块压得住黑线的底。
/// 鲸鱼娘的身体：蓝发女仆装，照参考立绘重画。
///
/// 30×40 灰度点阵画不出立绘的渐变，但能抓住辨识点：蓬松蓝长发垂到腰侧、
/// 白色荷叶女仆头箍、发侧蝴蝶结、A 字裙 + 大白围裙、裙后露出的分叉鲸尾。
/// 关键：**所有静态头饰都在 body 里先画**（face 之后画会盖住眼睛），
/// face 只负责表情，arms 只负责会动的袖子/鳍/水柱。
fn body_whale(g: &mut Grid) {
    // 鲸尾：裙后向两侧伸出的两片叶尖，先画让裙摆压住根部。
    g.poly(&[(8, 33), (2, 30), (1, 35), (7, 36)], DEEP);
    g.poly(&[(22, 33), (28, 30), (29, 35), (23, 36)], DEEP);

    // 长发：一个整体椭圆 + 两侧发束。颜色层次压到两层（DEEP 外框 + METAL 面），
    // 层次再多元素就顶破 150 预算——这块只求"长发垂到腰"的轮廓。
    g.ellipse(15, 12, 10, 10, DEEP);
    g.ellipse(15, 12, 9, 9, METAL);
    g.poly(&[(6, 12), (9, 12), (8, 28), (4, 30), (3, 26)], METAL);
    g.poly(&[(24, 12), (21, 12), (22, 28), (26, 30), (27, 26)], METAL);

    // 呆毛环：最后画，擦掉底层椭圆填进来的内部，留一个 5×5 的空环。
    g.rect(12, 0, 16, 0, DEEP);
    g.rect(12, 1, 12, 4, DEEP);
    g.rect(16, 1, 16, 4, DEEP);
    g.rect(12, 4, 16, 4, DEEP);
    g.erase(13, 1, 15, 3);
    g.rect(14, 5, 15, 5, DEEP);

    // 脸：浅色圆盘。
    g.ellipse(15, 17, 7, 7, LIGHT);

    // 女仆头箍：细白边 + 两片荷叶，不做宽条。
    g.rect(8, 8, 22, 8, WHITE);
    g.set(9, 7, WHITE);
    g.set(21, 7, WHITE);
    // 发侧蝴蝶结：简化成十字，中心深、两翼浅。
    g.rect(22, 9, 26, 9, METAL);
    g.rect(24, 8, 24, 11, METAL);
    g.rect(24, 9, 25, 10, DEEP);

    // A 字裙 + 白围裙。
    g.poly(&[(10, 25), (20, 25), (23, 36), (7, 36)], DEEP);
    g.poly(&[(12, 27), (18, 27), (19, 33), (11, 33)], WHITE);
    // 围裙上的小鲸鱼：一小横条 + 上翘尾。
    g.rect(13, 30, 15, 30, DEEP);
    g.set(16, 29, DEEP);

    // 深蓝皮鞋。
    g.rect(11, 37, 13, 38, BLACK);
    g.rect(17, 37, 19, 38, BLACK);
}

/// 鲸鱼娘的脸：浅色皮肤上的深蓝大眼睛，六种状态各一套表情。
/// 眼睛起点取偶数列（10/17），以脸中线（x=14）对称。
fn face_whale(g: &mut Grid, state: Status, phase: usize) {
    // 齐刘海：压在额头，下缘停在 y=12，不挡眼睛。
    g.rect(9, 10, 21, 12, METAL);
    g.set(15, 13, METAL);

    let lx = 10;
    let rx = 17;
    let top = 15;
    match state {
        Status::Working => {
            if phase == 5 {
                g.rect(lx, top + 1, lx + 3, top + 1, BLACK);
                g.rect(rx, top + 1, rx + 3, top + 1, BLACK);
            } else {
                for ex in [lx, rx] {
                    g.rect(ex, top, ex + 3, top + 3, BLACK);
                    g.rect(ex, top + 1, ex + 2, top + 3, DEEP);
                    g.rect(ex + 2, top, ex + 3, top + 1, WHITE);
                }
            }
            g.rect(14, 21, 16, 21, BLACK);
        }
        Status::Waiting => {
            for ex in [lx, rx] {
                g.rect(ex, top, ex + 3, top + 3, BLACK);
                g.rect(ex, top + 1, ex + 2, top + 3, DEEP);
                g.rect(ex + 2, top, ex + 3, top + 1, WHITE);
            }
            g.set(14, 22, BLACK);
            g.rect(15, 21, 16, 21, BLACK);
            g.set(17, 22, BLACK);
        }
        Status::Done => {
            for cx in [lx + 1, rx + 1] {
                g.set(cx, top, BLACK);
                g.rect(cx - 1, top + 1, cx + 1, top + 1, BLACK);
                g.set(cx, top + 2, BLACK);
                g.set(cx, top + 1, WHITE);
            }
            g.rect(13, 21, 17, 22, BLACK);
            g.set(14, 21, WHITE);
        }
        Status::Error => {
            for ex in [lx, rx] {
                g.set(ex, top, BLACK);
                g.set(ex + 3, top, BLACK);
                g.set(ex + 1, top + 1, BLACK);
                g.set(ex + 2, top + 2, BLACK);
                g.set(ex, top + 3, BLACK);
                g.set(ex + 3, top + 3, BLACK);
            }
            g.rect(14, 22, 16, 22, BLACK);
        }
        Status::Stopped | Status::Interrupted => {
            g.rect(lx, top + 1, lx + 3, top + 1, BLACK);
            g.rect(rx, top + 1, rx + 3, top + 1, BLACK);
            g.rect(14, 21, 16, 21, BLACK);
        }
        Status::Unknown => {
            g.rect(lx, top + 2, lx + 3, top + 3, BLACK);
            g.rect(rx, top + 2, rx + 3, top + 3, BLACK);
        }
    }
}

/// 会动的部分：摆动的胸鳍。状态符在 badge 里，水柱不画——
/// 参考立绘里没有水柱，硬加一个只会让呆毛环旁边多出杂点。
fn arms_whale(g: &mut Grid, state: Status, phase: usize, lift: i32) {
    let fin = match state {
        Status::Working => [0, 1, 0, -1, 0, 1][phase % 6],
        Status::Done => 2,
        _ => 0,
    };
    g.poly(&[(4, 14 + fin), (1, 17 + fin), (8, 16 + fin)], DEEP);
    g.poly(&[(26, 14 + fin), (29, 17 + fin), (22, 16 + fin)], DEEP);

    // 袖口：白荷叶边随拍轻摆（细节少，只画一条白线）。
    let y = (28 + lift / 2).clamp(24, 31);
    g.rect(7, y, 10, y, WHITE);
    g.rect(20, y, 23, y, WHITE);
}

/// dsh-TUI 官方像素鲸：精确复刻仓库 plugin-icon.svg。
///
/// 之前几版凭印象画，越画越像方砖——这次直接把官方 SVG 的 8×8 像素块
/// 用射线法光栅化后按 1.3 倍映射到 30×40 点阵：横向鲸身、深蓝描边、
/// 亮蓝身体、白肚横条、右端分叉双柱尾、左上三颗气泡，一眼能认出是那头鲸。
/// 灰阶映射：描边 BLACK、身体 CLOTH、浅蓝/气泡 LIGHT、肚皮 WHITE。
fn body_pixel_whale(g: &mut Grid) {
    // 41 rects
    // BLACK (20)
    g.rect(24, 13, 25, 15, BLACK);
    g.rect(28, 13, 28, 15, BLACK);
    g.rect(6, 16, 15, 16, BLACK);
    g.rect(23, 16, 23, 18, BLACK);
    g.rect(25, 16, 27, 18, BLACK);
    g.rect(3, 17, 6, 18, BLACK);
    g.rect(15, 17, 19, 18, BLACK);
    g.rect(3, 19, 3, 19, BLACK);
    g.rect(19, 19, 22, 19, BLACK);
    g.rect(2, 20, 2, 25, BLACK);
    g.rect(28, 21, 28, 23, BLACK);
    g.rect(25, 24, 25, 27, BLACK);
    g.rect(16, 25, 16, 27, BLACK);
    g.rect(3, 26, 5, 27, BLACK);
    g.rect(3, 28, 7, 28, BLACK);
    g.rect(16, 28, 19, 28, BLACK);
    g.rect(23, 28, 23, 28, BLACK);
    g.rect(6, 29, 15, 29, BLACK);
    g.rect(20, 29, 23, 29, BLACK);
    g.rect(8, 30, 15, 30, BLACK);
    // CLOTH (13)
    g.rect(24, 16, 24, 18, CLOTH);
    g.rect(28, 16, 28, 18, CLOTH);
    g.rect(7, 17, 14, 18, CLOTH);
    g.rect(4, 19, 18, 19, CLOTH);
    g.rect(23, 19, 28, 19, CLOTH);
    g.rect(3, 20, 28, 20, CLOTH);
    g.rect(3, 21, 6, 23, CLOTH);
    g.rect(8, 21, 27, 23, CLOTH);
    g.rect(3, 24, 14, 24, CLOTH);
    g.rect(16, 24, 24, 24, CLOTH);
    g.rect(3, 25, 3, 25, CLOTH);
    g.rect(17, 25, 24, 27, CLOTH);
    g.rect(20, 28, 22, 28, CLOTH);
    // LIGHT (6)
    g.rect(2, 13, 2, 14, LIGHT);
    g.rect(0, 15, 1, 15, LIGHT);
    g.rect(4, 16, 5, 16, LIGHT);
    g.rect(4, 25, 6, 25, LIGHT);
    g.rect(6, 26, 9, 27, LIGHT);
    g.rect(8, 28, 15, 28, LIGHT);
    // WHITE (2)
    g.rect(7, 25, 14, 25, WHITE);
    g.rect(10, 26, 15, 27, WHITE);
}

/// 像素鲸的表情：官方是深蓝竖条眼（x=7,y=21..23 与 x=15,y=24）。
/// 各状态只改眼睛和嘴角，身体轮廓保持官方造型不变。
fn face_pixel_whale(g: &mut Grid, state: Status, phase: usize) {
    // 先用身体色盖住 body 里预留的眼位，再按状态画。
    g.rect(7, 21, 7, 23, CLOTH);
    g.rect(15, 24, 15, 24, CLOTH);
    match state {
        Status::Working => {
            if phase == 5 {
                g.rect(6, 22, 8, 22, BLACK);   // 眨眼
            } else {
                g.rect(7, 21, 7, 23, BLACK);   // 官方原样：竖条眼
                g.rect(15, 24, 15, 24, BLACK);
            }
            g.set(19, 29, BLACK);              // 嘴角
        }
        Status::Waiting => {
            g.rect(7, 21, 7, 23, BLACK);
            g.rect(15, 24, 15, 24, BLACK);
            g.rect(19, 28, 20, 28, BLACK);     // 噘嘴
            g.set(20, 29, BLACK);
        }
        Status::Done => {
            g.rect(6, 22, 8, 22, BLACK);       // 眯眼笑
            g.rect(14, 24, 16, 24, BLACK);
            g.rect(18, 28, 20, 28, BLACK);
        }
        Status::Error => {
            g.set(6, 21, BLACK); g.set(8, 21, BLACK);
            g.set(7, 22, BLACK); g.set(7, 23, BLACK);
            g.rect(14, 24, 16, 24, BLACK);
            g.rect(18, 28, 20, 28, BLACK);
        }
        Status::Stopped | Status::Interrupted => {
            g.rect(6, 22, 8, 22, BLACK);       // 闭眼
            g.rect(14, 24, 16, 24, BLACK);
            g.rect(19, 28, 19, 29, BLACK);
        }
        Status::Unknown => {
            g.rect(7, 22, 7, 23, BLACK);
            g.rect(15, 24, 15, 24, BLACK);
        }
    }
}

/// 气泡轻微闪动：三颗喷水泡随拍错开亮度，做出"吐泡泡"的动感。
fn arms_pixel_whale(g: &mut Grid, state: Status, phase: usize) {
    if state == Status::Working {
        let p = phase % 3;
        if p == 0 { g.set(2, 13, LIGHT); }
        if p == 1 { g.set(0, 15, WHITE); }
        if p == 2 { g.set(4, 16, LIGHT); }
    }
}

/// 豆包这张脸：浅色皮肤上的深色大眼睛。
///
/// 与机器猫正好相反——那边是黑面罩上的白瞳孔，这边是白皮肤上的黑瞳孔。
/// 共用 `face()` 会画成一只戴黑面罩的猫，所以这套必须单独一套表情。
fn face_doubao(g: &mut Grid, state: Status, phase: usize) {
    // 3 像素宽、起点在偶数列：既能让左右眼以脸中线（x=14）对称，
    // 降采样成 15×20 时也正好各占一格——起点在奇数列的那只眼会被 2×2
    // 拆成两半，各被多数色吃掉，同屏缩小时就只剩一只眼。
    let lx = 10;
    let rx = 16;
    let top = 14;
    match state {
        Status::Working => {
            if phase == 5 {
                // 眨眼：一条横线。整块消失会让这一拍看着像「闭眼睡着」。
                g.rect(lx, top + 1, lx + 2, top + 1, BLACK);
                g.rect(rx, top + 1, rx + 2, top + 1, BLACK);
            } else {
                // 圆眼 + 右上角一点高光。3×3 的纯黑块在 90×120 下是两颗铆钉，
                // 抠掉一格皮肤色才有「眼睛在看」的感觉。
                for ex in [lx, rx] {
                    g.rect(ex, top, ex + 2, top + 2, BLACK);
                    g.set(ex + 2, top, LIGHT);
                }
            }
            g.rect(13, 18, 15, 18, DEEP);
        }
        Status::Waiting => {
            // `||` 竖线眼：眯起来盯着你，比一只大一只小更像「等你回话」。
            // 竖线只有 1 像素宽，同屏降采样时会淡掉，但那是空闲行——真在等
            // 你的时候它必然是全分辨率的主行。
            g.rect(lx + 1, top, lx + 1, top + 2, BLACK);
            g.rect(rx + 1, top, rx + 1, top + 2, BLACK);
            g.rect(13, 18, 15, 18, DEEP);
        }
        Status::Done => {
            // `++` 星星眼：横竖各一笔，比 `^^` 更像「开心到冒光」。
            // 每只眼 5 个黑点，2×2 降采样时仍能占住多数，不会变成白脸。
            for ex in [lx, rx] {
                g.rect(ex, top + 1, ex + 2, top + 1, BLACK);
                g.rect(ex + 1, top, ex + 1, top + 2, BLACK);
            }
            // 张嘴笑：嘴角上挑。
            g.rect(13, 18, 15, 18, DEEP);
            g.set(12, 17, DEEP);
            g.set(16, 17, DEEP);
        }
        Status::Error => {
            // × 眼。
            for ex in [lx, rx] {
                g.set(ex, top, BLACK);
                g.set(ex + 2, top, BLACK);
                g.set(ex + 1, top + 1, BLACK);
                g.set(ex, top + 2, BLACK);
                g.set(ex + 2, top + 2, BLACK);
            }
            g.rect(13, 18, 15, 18, DEEP);
        }
        Status::Stopped | Status::Interrupted => {
            // 闭眼一条横线；打断与停止共用疲惫表情。
            g.rect(lx, top + 1, lx + 2, top + 1, BLACK);
            g.rect(rx, top + 1, rx + 2, top + 1, BLACK);
            g.rect(13, 18, 15, 18, DEEP);
        }
        Status::Unknown => {
            // 半睁：只画下面两格，像在辨认。
            g.rect(lx, top + 1, lx + 2, top + 2, BLACK);
            g.rect(rx, top + 1, rx + 2, top + 2, BLACK);
        }
    }
}

/// opencode 的脸不在皮肤上，而在图标中间那块屏幕里：所有表情都画在黑屏上。
///
/// 提示符 `>` 与光标是它的「眼睛」——工作时光标会闪、底部代码行会往下刷，
/// 等待时是问号加一条闪动的输入杠，完成是一个勾加一颗星，出错是 × 加一滴汗。
/// 屏幕下沿留一行空黑，符号不贴边，缩到 1 倍点阵时也不会被框线吃掉。
/// 胸口那颗像素是它的指示灯：干活时闪、完成常亮、出错熄灭。
fn face_opencode(g: &mut Grid, state: Status, phase: usize) {
    // 屏幕范围 x8..22 / y7..18：符号落在中间，四周留一圈黑框。
    match state {
        Status::Working => {
            // 提示符 `>`：五行阶梯描边，尖在右侧。横排三笔在 4 倍点阵下会被读成
            // 三个点（试过），阶梯才看得出是斜的。整体比屏幕中线右移一格，
            // 不然整块内容压在左边、右边空一大片。
            g.rect(11, 9, 12, 9, WHITE);
            g.rect(12, 10, 13, 10, WHITE);
            g.set(14, 11, WHITE);
            g.rect(12, 12, 13, 12, WHITE);
            g.rect(11, 13, 12, 13, WHITE);
            // 光标紧跟其后：3×3 实心块，第 6 拍塌成下划线（像真的在敲键盘）。
            if phase == 5 {
                g.rect(16, 12, 18, 12, WHITE);
            } else {
                g.rect(16, 10, 18, 12, WHITE);
            }
            // 底部两行代码，随拍轻轻错位——终端在往下刷，不是死机。
            let shift = (phase % 3) as i32;
            g.rect(11, 15, 16 + shift, 15, LIGHT);
            g.rect(11, 17, 13 + shift, 17, LIGHT);
        }
        Status::Waiting => {
            // 问号：一条悬着没答的输入，顶横两行粗，压在屏幕中上。
            g.rect(12, 8, 17, 9, WHITE);
            g.rect(17, 10, 18, 11, WHITE);
            g.rect(16, 12, 17, 13, WHITE);
            g.rect(15, 15, 16, 16, WHITE);
            // 底下那条输入横杠一闪一闪：它在等你按回车。
            if phase % 2 == 0 {
                g.rect(12, 17, 18, 18, LIGHT);
            } else {
                g.rect(13, 17, 17, 18, LIGHT);
            }
        }
        Status::Done => {
            // 勾：两像素厚的两段，单像素细线在三只同屏时会被降采样吃掉。
            for i in 0..=2 {
                g.set(11 + i, 13 + i, WHITE);
                g.set(12 + i, 13 + i, WHITE);
            }
            for i in 0..=4 {
                g.set(14 + i, 15 - i, WHITE);
                g.set(14 + i, 16 - i, WHITE);
            }
            // 完成的星光：右上角一颗十字星，第 3 拍缩成两点，像闪了一下。
            if phase == 2 {
                g.set(20, 8, WHITE);
                g.set(21, 10, WHITE);
            } else {
                g.set(19, 9, WHITE);
                g.set(20, 8, WHITE);
                g.set(20, 9, WHITE);
                g.set(21, 9, WHITE);
                g.set(20, 10, WHITE);
            }
            // 底栏一条浅灰收边，勾才不悬在半空。
            g.rect(10, 17, 20, 17, METAL);
        }
        Status::Error => {
            // ×：两条完整对角线（0..7 让两段在屏幕中心交叉），每条两像素宽。
            // 只画到一半会变成一个「V」，那是「等待」不是「出错」。
            for i in 0..=7 {
                g.set(11 + i, 8 + i, WHITE);
                g.set(12 + i, 8 + i, WHITE);
                g.set(19 - i, 8 + i, WHITE);
                g.set(18 - i, 8 + i, WHITE);
            }
            // 汗滴：右侧垂下一颗，屏幕的「热」是这点灰。
            g.rect(21, 14, 21, 15, METAL);
            g.set(21, 16, METAL);
        }
        Status::Stopped | Status::Interrupted => {
            // 熄屏成一条两像素粗的横线，右上角补一个 z：屏幕本来就是一块屏，睡着就该是黑的。
            g.rect(11, 14, 19, 15, WHITE);
            g.rect(19, 8, 21, 8, METAL);
            g.set(21, 9, METAL);
            g.rect(19, 10, 21, 10, METAL);
        }
        Status::Unknown => {
            // 三个方点：还没读到它。
            for x in [11, 14, 17] {
                g.rect(x, 12, x + 1, 13, METAL);
            }
        }
    }

    // 胸口指示灯：干活时按拍闪，等待时呼吸，完成常亮，出错熄灭。
    // 只画一颗：两颗竖排放大后像一对眼睛，反而读不出「灯」。
    let lamp = match state {
        Status::Working => {
            if phase % 2 == 0 {
                WHITE
            } else {
                METAL
            }
        }
        Status::Waiting => {
            if phase % 2 == 0 {
                WHITE
            } else {
                DEEP
            }
        }
        Status::Done => WHITE,
        Status::Error => BLACK,
        Status::Stopped | Status::Interrupted => METAL,
        Status::Unknown => DEEP,
    };
    g.set(15, 27, lamp);
}
/// 表情：眼睛是主要区分手段。
fn face(g: &mut Grid, state: Status, phase: usize) {
    let lx = 10;
    let rx = 17;
    let top = 15;
    match state {
        Status::Working => {
            // 竖条发光眼，每 6 拍眨一次。
            let h = if phase == 5 { 2 } else { 5 };
            g.rect(lx, top, lx + 1, top + h - 1, WHITE);
            g.rect(rx, top, rx + 1, top + h - 1, WHITE);
        }
        Status::Waiting => {
            // 一只眼眯起，另一只睁大：像在等答复。
            g.rect(lx, top, lx + 1, top + 4, WHITE);
            g.rect(rx, top + 2, rx + 1, top + 4, WHITE);
            g.rect(rx, top, rx + 1, top, WHITE);
        }
        Status::Done => {
            // 闪光眼：3×3 的十字星，像素游戏里表达「高兴」的通用符号。
            // 试过 ^ ^ 与微笑弧，在 2 像素笔画下分别被读成皱眉和口罩。
            for cx in [lx + 1, rx + 1] {
                g.set(cx, top + 1, WHITE);
                g.rect(cx - 1, top + 2, cx + 1, top + 2, WHITE);
                g.set(cx, top + 3, WHITE);
            }
        }
        Status::Error => {
            // × 眼。
            for i in 0..4 {
                g.set(lx + i, top + i, WHITE);
                g.set(lx + 3 - i, top + i, WHITE);
                g.set(rx + i, top + i, WHITE);
                g.set(rx + 3 - i, top + i, WHITE);
            }
        }
        Status::Stopped | Status::Interrupted => {
            // 闭眼：一条横线。打断与停止共用疲惫表情。
            g.rect(lx, top + 3, lx + 3, top + 3, WHITE);
            g.rect(rx, top + 3, rx + 3, top + 3, WHITE);
        }
        Status::Unknown => {
            // 半睁，瞳孔偏上，像在辨认。
            g.rect(lx, top + 2, lx + 1, top + 4, WHITE);
            g.rect(rx, top + 2, rx + 1, top + 4, WHITE);
        }
    }
}

/// 完成时道具尖端的星光：庆祝感靠这一下，不靠多余的手臂。
fn sparkle(g: &mut Grid, sx: i32, sy: i32) {
    g.set(sx, sy - 1, DEEP);
    g.set(sx, sy + 1, DEEP);
    g.set(sx - 1, sy, DEEP);
    g.set(sx + 1, sy, DEEP);
}

/// 手臂与道具。道具一直握着，靠高度与倾斜表达状态——比凭空长出
/// 两条举起的胳膊更像「同一只猫」，也不会挡住耳机。
fn arms(g: &mut Grid, skin: Skin, state: Status, phase: usize) {
    // 完成时把道具举高（胜利姿势），等待时垂下，其余保持工作姿势。
    let base = match state {
        Status::Done => -4,
        Status::Waiting => 3,
        _ => 0,
    };
    // 工作时手臂/道具小幅上下摆——像在专心操作工具。
    // 6 个相位组成「抬起→放下→歇一下」的小节奏，不再是钉死的姿势。
    let anim = if state == Status::Working {
        [0, -2, 1, 0, -1, 2][phase % 6]
    } else {
        0
    };
    let lift = base + anim;
    match skin {
        Skin::Sprout => arms_sprout(g, state, lift),
        Skin::Pixel => arms_pixel(g, state, lift),
        Skin::Abacus => arms_abacus(g, lift),
        Skin::Fortune => arms_fortune(g, lift),
        Skin::Astro => arms_astro(g, state, lift),
        Skin::Lens => arms_lens(g, state, lift),
        Skin::Latte => arms_latte(g, state, lift),
        Skin::Doubao => arms_doubao(g, lift),
        Skin::Opencode => arms_opencode(g, lift),
        Skin::OpencodeBot => arms_opencode_bot(g, state, lift),
        Skin::Whale => arms_whale(g, state, phase, lift),
        Skin::PixelWhale => arms_pixel_whale(g, state, phase),
    }
}

/// 豆包：双手插在外套口袋里，没有手持道具。
///
/// 这一点刻意跟其他六套不同——参考形象就是插兜站姿，硬塞一本册子进手
/// 反而会在 30 像素宽的画面上把外套轮廓切碎。状态靠表情和头顶符号表达。
fn arms_doubao(g: &mut Grid, lift: i32) {
    // 双手插兜：一道横线随身体微微起伏。从 body 里挪到这里，
    // 才能跟着 lift 动——画在 body 里是钉死的。
    g.rect(11, 28 + lift, 16, 28 + lift, DEEP);
}

/// opencode：机身两侧伸出的短机械臂。
///
/// 图标本身没有手，所以不拿道具、不做手势，只画一截三行高的方臂随状态上下——
/// 动作交给屏幕里的提示符，轮廓保持方块的极简。臂宽 3、厚 3 是这只角色的
/// 「关节」表达：一行高的臂在三只同屏时就是一粒灰点。
fn arms_opencode(g: &mut Grid, lift: i32) {
    let y = 26 + lift.clamp(-4, 3) / 2;
    g.rect(6, y, 8, y + 2, DEEP);
    g.rect(22, y, 24, y + 2, DEEP);
    g.rect(6, y + 3, 7, y + 3, METAL);
    g.rect(23, y + 3, 24, y + 3, METAL);
}

/// 像素喵：光剑 + 圆盾。剑一直握着，抬起就是胜利。
fn arms_pixel(g: &mut Grid, state: Status, lift: i32) {
    let (y0, y1) = (13 + lift, 25 + lift);

    // 握剑的胳膊先落色，剑压在它上面，才像「握着」而不是「插在旁边」。
    g.rect(4, y1 + 2, 7, y1 + 3, METAL);

    g.rect(1, y0, 2, y1, LIGHT);
    g.rect(1, y0, 1, y1, WHITE);
    g.set(2, y0 - 1, LIGHT);
    g.rect(0, y1 + 1, 4, y1 + 2, DEEP);
    g.rect(1, y1 + 3, 2, y1 + 5, METAL);
    g.rect(1, y1 + 3, 1, y1 + 4, DEEP);
    // 剑柄上的手。
    g.rect(3, y1 + 3, 4, y1 + 5, METAL);

    // 盾：右手侧的小圆盾。外圈深、内圈中、十字用亮灰，否则整块糊成齿轮。
    g.circle(26, 28, 3, DEEP);
    g.circle(26, 28, 2, CLOTH);
    g.rect(26, 26, 26, 30, LIGHT);
    g.rect(24, 28, 28, 28, LIGHT);

    if state == Status::Done {
        sparkle(g, 2, y0 - 2);
    }
}

/// 金算喵：左手算盘、右手账本。算盘的横杆与算珠是它的识别点。
fn arms_abacus(g: &mut Grid, lift: i32) {
    g.rect(4, 26 + lift, 8, 27 + lift, CLOTH);
    // 算盘框：深色外框 + 浅色内板，中间一道横梁。
    g.rrect(0, 20 + lift, 7, 29 + lift, 1, DEEP);
    g.rect(1, 21 + lift, 6, 28 + lift, LIGHT);
    g.rect(1, 24 + lift, 6, 25 + lift, DEEP);
    // 三列算珠：上二下一，每颗 1 像素，2 像素以上会连成一片。
    for x in [2, 4, 6] {
        g.set(x, 22 + lift, DEEP);
        g.set(x, 27 + lift, DEEP);
    }
    g.rect(1, 30 + lift, 6, 30 + lift, DEEP);
    g.rect(7, 28 + lift, 8, 30 + lift, METAL);

    // 账本：书脊在右，三行横线，别画成一整块深色。
    g.rect(24, 25, 29, 33, LIGHT);
    g.rect(28, 25, 29, 33, DEEP);
    for y in [27, 29, 31] {
        g.rect(25, y, 27, y, DEEP);
    }
    g.rect(22, 28, 24, 30, METAL);
    if lift < 0 {
        sparkle(g, 3, 18 + lift);
    }
}

/// 暴富喵：左手托金条、右手拎公文包。金条用梯形，别当方块画。
fn arms_fortune(g: &mut Grid, lift: i32) {
    // 金条压低一点：贴着耳机画会和浅灰大圆盘连成一片，读不出是金条。
    g.rect(4, 30 + lift, 8, 31 + lift, DEEP);
    g.poly(
        &[
            (0, 27 + lift),
            (7, 27 + lift),
            (6, 31 + lift),
            (1, 31 + lift),
        ],
        LIGHT,
    );
    g.rect(1, 27 + lift, 6, 27 + lift, WHITE);
    g.rect(3, 29 + lift, 4, 29 + lift, HAT);
    g.rect(7, 30 + lift, 9, 32 + lift, METAL);

    // 公文包：提手 + 翻盖 + 搭扣。
    g.rect(25, 24, 28, 25, LIGHT);
    g.rect(24, 26, 29, 33, DEEP);
    g.rect(24, 26, 29, 27, LIGHT);
    g.rect(26, 28, 27, 29, LIGHT);
    g.rect(22, 29, 24, 31, CLOTH);
    if lift < 0 {
        sparkle(g, 3, 21 + lift);
    }
}

/// 星际喵：右手举猫爪旗，旗杆是一根贯穿全身的长直线。
fn arms_astro(g: &mut Grid, state: Status, lift: i32) {
    // 左手手套贴在身体左侧。
    g.rrect(3, 27, 7, 32, 1, LIGHT);
    g.rect(3, 27, 7, 27, DEEP);

    // 旗杆从 y=14 起：右上角 y<10 是状态符号区（问号/爱心/感叹号/Z），
    // 长杆一路顶到头顶会把感叹号读成杆上的装饰。
    let top = 14 + lift;
    g.rect(26, top, 26, 34, DEEP);
    g.rect(25, top, 25, 34, LIGHT);
    // 旗面：向右侧展开的三角旗，比矩形更像被风吹着。
    g.poly(
        &[
            (26, top + 1),
            (29, top + 3),
            (26, top + 6),
        ],
        CLOTH,
    );
    // 猫爪印：一颗掌 + 三颗趾，得用白色才压得住中灰旗面。
    g.set(27, top + 4, WHITE);
    g.set(27, top + 2, WHITE);
    g.set(28, top + 2, WHITE);
    g.set(28, top + 3, WHITE);
    g.rect(23, 30, 26, 32, METAL);
    if state == Status::Done {
        // 星光贴在旗面左侧，别飘到右上角和爱心/感叹号抢位置。
        sparkle(g, 23, top + 2);
    }
}

/// 镜头喵：左手举着旁轴相机，右手垂在身侧。
///
/// 相机控制在 7×7：再大就会和脸并排，看起来像扛着摄像机；机身先落色、
/// 手臂压在上面，才像握着而不是搁在旁边。
fn arms_lens(g: &mut Grid, state: Status, lift: i32) {
    let top = 15 + lift;
    // 举相机的前臂。
    g.rect(3, top + 6, 8, top + 8, LIGHT);
    // 机身 + 腰间饰皮 + 一颗快门。
    g.rrect(1, top, 7, top + 6, 1, DEEP);
    g.rect(1, top + 3, 7, top + 3, CLOTH);
    g.set(6, top - 1, METAL);
    // 镜头：外圈浅、内圈黑、一点高光。
    g.circle(4, top + 3, 2, METAL);
    g.set(4, top + 3, BLACK);
    g.set(3, top + 2, WHITE);

    // 右手垂着，握拳。
    g.rect(21, 24, 23, 29, LIGHT);
    g.rect(21, 30, 23, 30, DEEP);

    if state == Status::Done {
        sparkle(g, 3, top - 3);
    }
}

/// 拿铁喵：右手端一杯手冲。
///
/// 杯身留白、液面压深，这两层色差是灰阶下唯一能说明「这是杯子」的东西；
/// 热气画成折线，直线会被当成杯柄。
fn arms_latte(g: &mut Grid, state: Status, lift: i32) {
    let top = 20 + lift;
    // 碟：一条深色横线，别画成方块。
    g.rect(20, top + 6, 28, top + 7, DEEP);
    // 杯身必须描边：白底画在白背景上等于没画（第一版就栽在这）。
    g.rrect(20, top, 28, top + 6, 1, DEEP);
    g.rrect(21, top + 1, 27, top + 5, 0, LIGHT);
    g.rect(21, top + 1, 27, top + 2, CLOTH);
    // 把手：一段方括号。
    g.rect(28, top + 2, 29, top + 4, DEEP);
    // 热气：两段折线。
    g.set(23, top - 2, METAL);
    g.set(24, top - 3, METAL);
    g.set(24, top - 4, METAL);

    // 左手从肩膀垂下，起笔要压住身体边缘，否则像贴在旁边的零件。
    g.rect(7, 23, 9, 29, CLOTH);
    g.rect(7, 30, 9, 30, DEEP);

    if state == Status::Done {
        sparkle(g, 24, top - 6);
    }
}

/// 头顶装饰：状态符。
fn badge(g: &mut Grid, state: Status, phase: usize) {
    match state {
        Status::Working => {
            // 三颗上浮的像素点，像正在输出的片段。
            let lift = [0, 1, 2][phase % 3];
            g.set(24, 4 - lift, DEEP);
            g.set(27, 2 - lift, METAL);
            g.set(23, 1, CLOTH);
        }
        Status::Waiting => {
            // 问号。
            let x = 25;
            let y = 2;
            g.rect(x, y, x + 3, y, DEEP);
            g.set(x + 4, y + 1, DEEP);
            g.set(x + 4, y + 2, DEEP);
            g.set(x + 3, y + 3, DEEP);
            g.set(x + 2, y + 4, DEEP);
            g.set(x + 2, y + 6, DEEP);
        }
        Status::Done => {
            // 爱心：放在帽尖右侧，紧贴头顶，别飘到画面角落去。
            let x = 22;
            let y = 1;
            g.rect(x, y + 1, x + 1, y + 1, DEEP);
            g.rect(x + 3, y + 1, x + 4, y + 1, DEEP);
            g.rect(x, y + 2, x + 4, y + 3, DEEP);
            g.rect(x + 1, y + 4, x + 3, y + 4, DEEP);
            g.set(x + 2, y + 5, DEEP);
        }
        Status::Error => {
            // 感叹号。
            let x = 26;
            g.rect(x, 1, x + 1, 6, DEEP);
            g.rect(x, 8, x + 1, 9, DEEP);
        }
        Status::Stopped => {
            // z z：一大一小错开，3 像素宽的 Z 在墨水屏上会糊成一个点。
            for (dx, dy, w) in [(21, 2, 4), (26, 6, 3)] {
                g.rect(dx, dy, dx + w - 1, dy, CLOTH);
                for i in 1..w - 1 {
                    g.set(dx + w - 1 - i, dy + i, CLOTH);
                }
                g.rect(dx, dy + w - 1, dx + w - 1, dy + w - 1, CLOTH);
            }
        }
        Status::Interrupted => {
            // 一道闪电：表示"被打断"而不是"自然睡去"。
            for (y, x0, x1) in [(1, 26, 28), (3, 25, 27), (5, 24, 26), (7, 25, 27), (9, 24, 26)] {
                g.rect(x0, y, x1, y, DEEP);
            }
        }
        Status::Unknown => {
            // 省略号：三个点必须用中灰，浅灰在小尺寸上会直接消失。
            g.set(23, 4, CLOTH);
            g.set(25, 4, CLOTH);
            g.set(27, 4, CLOTH);
        }
    }
}

/// 按「身体 → 脸 → 手臂 → 状态符」的次序把一只宠物画进点阵。
///
/// 豆包是拟人形象，脸画在浅色皮肤上；六只猫脸画在黑面罩上；
/// opencode 的脸在图标屏幕里；小鲸鱼的脸在中灰身体 + 白肚皮上。
/// 这个分叉必须在这里收口，否则几套脸会互相覆盖。
/// opencode 不画头顶状态符：它的头就是整块黑图标，符号压上去只会糊成一片，
/// 状态由屏幕里的 `>`、问号、勾来表达。
fn paint(g: &mut Grid, skin: Skin, state: Status, phase: usize) {
    body(g, skin, state);
    match skin {
        Skin::Doubao => face_doubao(g, state, phase),
        Skin::Sprout => face_sprout(g, state, phase),
        Skin::Opencode => face_opencode(g, state, phase),
        Skin::OpencodeBot => face_opencode_bot(g, state, phase),
        Skin::Whale => face_whale(g, state, phase),
        Skin::PixelWhale => face_pixel_whale(g, state, phase),
        _ => face(g, state, phase),
    }
    arms(g, skin, state, phase);
    if skin != Skin::Opencode {
        badge(g, state, phase);
    }
}

/// 设计稿原图（从 `pet-design/*-ink.png` 抠出、二值化、白底居中到 120×160）。
///
/// 这两张是专门为墨水屏画的纯线条稿：93% 是留白、只有细线是黑，
/// 1-bit 显示时不需要抖动也不会糊——这正是「用设计稿本身」的意义。
/// 代码重画的点阵无论多细，灰阶填充在 1-bit 下都会变成网点，比不上原稿。
///
/// 设计稿只有「微笑托腮」一个姿态；其余五种状态都在原图上只改眼睛和嘴
/// 补画出来，身体、耳朵、手、尾巴保持设计稿原样，所以画风统一。
fn design_image(skin: Skin, state: Status) -> Option<&'static str> {
    let key = match state {
        Status::Working => "working",
        Status::Waiting => "waiting",
        Status::Done => "done",
        Status::Error => "error",
        Status::Stopped | Status::Interrupted => "stopped",
        Status::Unknown => "unknown",
    };
    match skin {
        Skin::Sprout => Some(match key {
            "waiting" => include_str!("../assets/sprout-waiting.b64"),
            "done" => include_str!("../assets/sprout-done.b64"),
            "error" => include_str!("../assets/sprout-error.b64"),
            "stopped" => include_str!("../assets/sprout-stopped.b64"),
            "unknown" => include_str!("../assets/sprout-unknown.b64"),
            _ => include_str!("../assets/sprout-working.b64"),
        }),
        Skin::OpencodeBot => Some(match key {
            "waiting" => include_str!("../assets/opencode-bot-waiting.b64"),
            "done" => include_str!("../assets/opencode-bot-done.b64"),
            "error" => include_str!("../assets/opencode-bot-error.b64"),
            "stopped" => include_str!("../assets/opencode-bot-stopped.b64"),
            "unknown" => include_str!("../assets/opencode-bot-unknown.b64"),
            _ => include_str!("../assets/opencode-bot-working.b64"),
        }),
        _ => None,
    }
}

/// 精细造型用 120×160 网格重画。目前只有两张新设计稿走了这条路：
/// 星芽喵（WorkBuddy 默认）和码耳（opencode 第二套）。其余造型沿用 30×40。
fn paint_fine(g: &mut FineGrid, skin: Skin, state: Status, phase: usize) -> bool {
    // 敲打动画：精细网格是 4 倍分辨率，位移也放大到 4px 一档。
    let lift = if state == Status::Working { [0, 2, 4, 2, 0, 2][phase % 6] } else { 0 };
    match skin {
        Skin::Sprout => {
            body_sprout_fine(g);
            face_sprout_fine(g, state, phase);
            arms_sprout_fine(g, state, lift);
        }
        Skin::OpencodeBot => {
            body_opencode_bot_fine(g);
            face_opencode_bot_fine(g, state, phase);
            arms_opencode_bot_fine(g, state, lift);
        }
        _ => return false,
    }
    true
}

/// 把当前造型与状态的宠物画进场景元素。
///
/// p≥4 的大图里，两张精细造型直接用设计稿原图（纯线条，1-bit 无损）；
/// 设计稿只有工作姿态，所以状态差异靠头顶符号表达。其余造型和小尺寸
/// 仍走 30×40 点阵。
pub fn draw(
    e: &mut Vec<Value>,
    ox: i32,
    oy: i32,
    p: i32,
    skin: Skin,
    state: Option<Status>,
    phase: usize,
) {
    let state = state.unwrap_or(Status::Unknown);
    if p >= 4 {
        if let Some(b64) = design_image(skin, state) {
            // 设计稿原图：sharp 模式做最近邻缩放 + 硬阈值，不插值不抖动，
            // 线条保持锐利。尺寸与点阵一致（30×40 的 p 倍），位置不变。
            // 表情已经画在图里，不再叠加头顶符号。
            e.push(json!({
                "type": "image",
                "src": format!("data:image/png;base64,{}", b64.trim()),
                "x": ox,
                "y": oy,
                "w": W * p,
                "h": H * p,
                "sharp": true
            }));
            return;
        }
        let mut fg = FineGrid::new();
        if paint_fine(&mut fg, skin, state, phase) {
            fg.emit(e, ox, oy, p);
            return;
        }
    }
    let mut g = Grid::new();
    paint(&mut g, skin, state, phase);
    g.emit(e, ox, oy, p);
}

/// 同屏精简版：把 30×40 点阵按 2×2 合并成一格，细节块随之减半，
/// 两只宠物加起来仍稳在 Hub 的 200 元素上限内。缩小显示时这些细节
/// 本来也看不出来，合并后反而更干净。
pub fn draw_compact(
    e: &mut Vec<Value>,
    ox: i32,
    oy: i32,
    p: i32,
    skin: Skin,
    state: Option<Status>,
    phase: usize,
) {
    let state = state.unwrap_or(Status::Unknown);
    let mut g = Grid::new();
    paint(&mut g, skin, state, phase);
    let bob = if state == Status::Working {
        [0, -1, 0, -1, 0, -1][phase % 6]
    } else {
        0
    };
    // 每 2×2 取出现次数最多的颜色；并列时取更深者，保证轮廓不丢。
    //
    // 小格图必须用自己的 sw×sh 索引，不能复用 Grid——Grid 固定按 30×40
    // 存，写进去用 y*30+x、读出来用 y*15+x 会整体错位，像素被拉成横条。
    let sw = W / 2;
    let sh = H / 2;
    let mut small: Vec<Option<u8>> = vec![None; (sw * sh) as usize];
    for sy in 0..sh {
        for sx in 0..sw {
            let mut counts = std::collections::BTreeMap::<u8, usize>::new();
            for dy in 0..2 {
                for dx in 0..2 {
                    if let Some(c) = g.get(sx * 2 + dx, sy * 2 + dy) {
                        *counts.entry(c).or_insert(0) += 1;
                    }
                }
            }
            small[(sy * sw + sx) as usize] = counts
                .into_iter()
                .max_by_key(|(c, n)| (*n, u8::MAX - *c))
                .map(|(c, _)| c);
        }
    }
    // 同色贪婪合并，减少元素数。
    let mut used = vec![false; (sw * sh) as usize];
    for y in 0..sh {
        for x in 0..sw {
            let idx = (y * sw + x) as usize;
            let Some(c) = small[idx] else { continue };
            if used[idx] {
                continue;
            }
            let mut ww = 1;
            while x + ww < sw && small[(y * sw + x + ww) as usize] == Some(c) {
                ww += 1;
            }
            let mut hh = 1;
            'grow: while y + hh < sh {
                for k in 0..ww {
                    if small[((y + hh) * sw + x + k) as usize] != Some(c) {
                        break 'grow;
                    }
                }
                hh += 1;
            }
            for dy in 0..hh {
                for dx in 0..ww {
                    used[((y + dy) * sw + x + dx) as usize] = true;
                }
            }
            e.push(json!({
                "type":"rect",
                "x": ox + x * p * 2,
                "y": oy + y * p * 2 + bob * p * 2,
                "w": ww * p * 2,
                "h": hh * p * 2,
                "fill": c
            }));
        }
    }
}

/// 宠物在画布上的尺寸，供布局计算留白。
pub const SIZE_W: i32 = W;
pub const SIZE_H: i32 = H;


/// 星芽喵：WorkBuddy 的默认形象。
/// 设计稿强调「大头 + 大眼 + 圆手」，所以这里不用黑面罩那套骨架：
/// 脸直接画在浅色毛上，星耳和头顶小芽是仅有的两个记忆点，
/// 其余全部让位给表情和手势——30×40 上多画一件配饰就会糊成一团。
fn body_sprout(g: &mut Grid) {
    // 尾巴先落色，位置在身体后面；只画一层，双层在 30×40 上会多出两个元素。
    g.ellipse(26, 31, 3, 4, DEEP);

    // 身体：外圈深色勾轮廓，内圈浅毛，肚皮留白。
    g.ellipse(15, 30, 8, 7, DEEP);
    g.ellipse(15, 30, 7, 6, WHITE);
    g.rrect(11, 29, 19, 35, 2, LIGHT);

    // 脚掌：只用两坨深色，别学机器猫那种分趾（会显得硬）。
    g.rrect(10, 35, 14, 38, 1, DEEP);
    g.rrect(16, 35, 20, 38, 1, DEEP);

    // 头：几乎占满上半张画面，是这只角色的识别点。
    g.ellipse(15, 15, 12, 11, DEEP);
    g.ellipse(15, 15, 11, 10, WHITE);

    // 星形耳尖：三角耳 + 十字星光，两个耳朵不对称一点更活泼。
    g.poly(&[(3, 10), (2, 2), (10, 9)], DEEP);
    g.poly(&[(20, 9), (28, 2), (27, 10)], DEEP);

    // 耳内浅色，白脸上才看得出是猫耳而不是魔鬼角。
    g.poly(&[(4, 9), (3, 5), (8, 8)], LIGHT);
    g.poly(&[(22, 8), (27, 5), (26, 9)], LIGHT);
    // 头顶小芽：一片叶子 + 一根短茎，别画成两道眉毛。
    g.rect(14, 3, 15, 6, DEEP);
    g.rect(15, 2, 18, 4, CLOTH);

}

/// 星芽喵的脸：大圆眼 + 高光，状态变化集中在眼睑、瞳孔和嘴。
fn face_sprout(g: &mut Grid, state: Status, phase: usize) {
    let eyes = [10, 19];
    let blink = phase == 5;
    for cx in eyes {
        match state {
            Status::Done => {
                // 眯眼笑：两笔上弯的月牙，别画成一整条横线。
                g.set(cx - 1, 16, DEEP);
                g.rect(cx, 15, cx + 1, 15, DEEP);
                g.set(cx + 2, 16, DEEP);
            }
            Status::Waiting | Status::Stopped | Status::Unknown => {
                // 半睁：上眼睑压下来，留一条亮缝。
                g.rect(cx - 2, 15, cx + 2, 15, DEEP);
                g.rect(cx - 1, 17, cx + 1, 18, BLACK);
            }
            Status::Error => {
                // 错愕：瞳孔缩小并上移，眼角压一道。
                g.rrect(cx - 3, 13, cx + 3, 20, 2, DEEP);
                g.rrect(cx - 2, 14, cx + 2, 19, 1, WHITE);
                g.rect(cx - 1, 15, cx, 18, BLACK);
            }
            _ => {
                // 工作：竖瞳 + 一点高光，每 6 拍眨一次。
                g.rrect(cx - 3, 13, cx + 3, 20, 2, DEEP);
                g.rrect(cx - 2, 14, cx + 2, 19, 1, WHITE);
                if blink {
                    g.rect(cx - 2, 16, cx + 2, 16, DEEP);
                } else {
                    g.rect(cx - 1, 15, cx, 18, BLACK);
                }
            }
        }
    }
    // 小 w 嘴：三点就够，Done 时张成笑口。
    match state {
        Status::Done => {
            g.rect(13, 22, 17, 22, DEEP);
            g.rect(14, 23, 16, 23, WHITE);
        }
        Status::Error => {
            g.rect(14, 23, 16, 23, DEEP);
        }
        _ => {
            g.set(14, 22, DEEP);
            g.set(16, 22, DEEP);
        }
    }
}

/// 星芽喵的手：两只圆手与身体之间留一格空隙，缩到设备尺寸才不会连成一块。
/// 状态靠手的位置说话：托腮、敲打、拍手、抱头。
fn arms_sprout(g: &mut Grid, state: Status, lift: i32) {
    let hand = |g: &mut Grid, x: i32, y: i32| g.circle(x, y, 2, CLOTH);
    match state {
        Status::Working => {
            // 左手托腮，右手在身侧敲打（lift 由调用方按动画相位给）。
            g.rect(6, 19, 8, 27, LIGHT);
            hand(g, 7, 18);
            g.rect(21, 27 + lift, 23, 31 + lift, LIGHT);
            hand(g, 22, 31 + lift);
        }
        Status::Waiting => {
            g.rect(6, 27, 8, 32, LIGHT);
            hand(g, 7, 33);
            g.rect(21, 27, 23, 32, LIGHT);
            hand(g, 22, 33);
        }
        Status::Done => {
            // 拍手：两只手举到胸前靠拢。
            g.rect(7, 21, 9, 28, LIGHT);
            g.rect(20, 21, 22, 28, LIGHT);
            hand(g, 12, 22);
            hand(g, 17, 22);
            sparkle(g, 26, 12);
        }
        Status::Error => {
            hand(g, 8, 9);
            hand(g, 21, 9);
        }
        _ => {
            hand(g, 7, 31);
            hand(g, 22, 31);
        }
    }
}

// ── 精细画法（120×160，p≥4 的大图专用）────────────────────────────────
// 配色沿用点阵的七档灰阶：云端图片通道最终是 1-bit，多用一档灰阶就会被
// 抖动成一片斑点，反而糊。圆润靠几何，不靠加色。

/// 星芽喵精细版：照设计稿画——大头、圆脸、星星耳、头顶小芽、圆手。
/// 坐标是 30×40 的 4 倍，写起来仍按「逻辑格×4」读，便于和粗版对照。
fn body_sprout_fine(g: &mut FineGrid) {
    // 尾巴：蓬松的一坨，压在身体后面。
    g.ellipse(102, 122, 13, 16, DEEP);
    g.ellipse(102, 122, 10, 13, CLOTH);

    // 身体：深色描边 + 白毛 + 浅灰肚皮，三层都是圆角。
    g.ellipse(60, 120, 33, 29, DEEP);
    g.ellipse(60, 120, 30, 26, WHITE);
    g.ellipse(60, 126, 21, 17, LIGHT);

    // 脚掌：两只圆脚，脚底深色。
    g.ellipse(43, 145, 10, 7, DEEP);
    g.ellipse(43, 143, 8, 5, LIGHT);
    g.ellipse(77, 145, 10, 7, DEEP);
    g.ellipse(77, 143, 8, 5, LIGHT);

    // 头：几乎占满上半张，深描边 + 白脸。
    g.ellipse(60, 62, 47, 44, DEEP);
    g.ellipse(60, 62, 44, 41, WHITE);

    // 脸颊绒毛：两侧各一小撮，用浅灰做出设计稿的蓬松感。
    g.ellipse(23, 68, 6, 9, LIGHT);
    g.ellipse(97, 68, 6, 9, LIGHT);

    // 星星耳：三角耳尖 + 十字星光，两只不对称。
    g.poly(&[(20, 40), (7, 8), (45, 36)], DEEP);
    g.poly(&[(6, 20), (7, 4), (8, 20)], DEEP);
    g.poly(&[(2, 12), (12, 12)], DEEP);
    g.poly(&[(7, 7), (7, 17)], DEEP);
    g.poly(&[(75, 36), (113, 8), (100, 40)], DEEP);
    g.poly(&[(112, 20), (113, 4), (114, 20)], DEEP);
    g.poly(&[(108, 12), (118, 12)], DEEP);
    g.poly(&[(113, 7), (113, 17)], DEEP);
    // 耳内浅色。
    g.poly(&[(23, 37), (12, 17), (39, 35)], LIGHT);
    g.poly(&[(81, 35), (108, 17), (97, 37)], LIGHT);

    // 头顶小芽：一根短茎顶一片斜叶，画大一点才不会和星耳尖混在一起。
    g.rect(58, 8, 62, 18, DEEP);
    g.poly(&[(59, 16), (86, 2), (80, 22)], DEEP);
    g.poly(&[(64, 15), (80, 7), (76, 19)], CLOTH);
}

/// 星芽喵的脸：大圆眼 + 虹膜 + 高光，状态变化集中在眼睛和嘴。
fn face_sprout_fine(g: &mut FineGrid, state: Status, phase: usize) {
    let eyes = [40, 80];
    let blink = phase == 5;
    for cx in eyes {
        match state {
            Status::Done => {
                // 眯眼笑：两道上弯月牙，末端各挑一点。
                g.poly(&[(cx - 10, 66), (cx - 6, 60), (cx, 58), (cx + 6, 60), (cx + 10, 66),
                         (cx + 6, 64), (cx, 62), (cx - 6, 64)], DEEP);
            }
            Status::Waiting | Status::Stopped | Status::Unknown => {
                // 半睁：上眼睑压下来，留一条亮缝。
                g.ellipse(cx, 64, 13, 12, DEEP);
                g.ellipse(cx, 64, 11, 10, WHITE);
                g.rect(cx - 11, 58, cx + 11, 62, DEEP);
                g.ellipse(cx, 70, 6, 4, BLACK);
            }
            Status::Error => {
                // 错愕：眼睛瞪大、瞳孔缩小上移。
                g.ellipse(cx, 64, 15, 16, DEEP);
                g.ellipse(cx, 64, 12, 13, WHITE);
                g.ellipse(cx, 64, 6, 7, DEEP);
                g.ellipse(cx - 4, 59, 2, 2, WHITE);
            }
            _ => {
                // 工作：大眼 + 深虹膜 + 两点高光，每 6 拍眨一次。
                if blink {
                    g.rect(cx - 12, 63, cx + 12, 66, DEEP);
                } else {
                    g.ellipse(cx, 64, 14, 15, DEEP);
                    g.ellipse(cx, 64, 11, 12, WHITE);
                    g.ellipse(cx, 66, 8, 9, DEEP);
                    g.ellipse(cx, 67, 5, 6, BLACK);
                    g.ellipse(cx - 4, 61, 3, 3, WHITE);
                    g.set(cx + 3, 71, WHITE);
                }
            }
        }
    }
    // 腮红：眼下一对中灰椭圆，LIGHT 在白脸上会直接消失。
    g.ellipse(29, 88, 9, 5, METAL);
    g.ellipse(91, 88, 9, 5, METAL);

    // 小 w 嘴：三点一弯，Done 时张成笑口。
    match state {
        Status::Done => {
            g.poly(&[(50, 88), (60, 96), (70, 88), (68, 100), (52, 100)], DEEP);
            g.poly(&[(54, 96), (60, 99), (66, 96)], WHITE);
        }
        Status::Error => g.ellipse(60, 94, 4, 5, DEEP),
        _ => {
            g.set(52, 90, DEEP);
            g.set(56, 93, DEEP);
            g.set(60, 91, DEEP);
            g.set(64, 93, DEEP);
            g.set(68, 90, DEEP);
        }
    }
}

/// 星芽喵的手：托腮、敲打、拍手、抱头，圆手靠椭圆而非方块。
fn arms_sprout_fine(g: &mut FineGrid, state: Status, lift: i32) {
    let hand = |g: &mut FineGrid, x: i32, y: i32| {
        g.ellipse(x, y, 9, 9, CLOTH);
        g.ellipse(x, y - 2, 6, 5, LIGHT);
    };
    match state {
        Status::Working => {
            g.rect(24, 76, 32, 104, LIGHT);
            hand(g, 28, 74);
            g.rect(88, 108 + lift, 96, 128 + lift, LIGHT);
            hand(g, 92, 128 + lift);
        }
        Status::Waiting => {
            g.rect(24, 108, 32, 132, LIGHT);
            hand(g, 28, 134);
            g.rect(88, 108, 96, 132, LIGHT);
            hand(g, 92, 134);
        }
        Status::Done => {
            g.rect(28, 84, 36, 112, LIGHT);
            g.rect(84, 84, 92, 112, LIGHT);
            hand(g, 50, 92);
            hand(g, 70, 92);
            // 拍手的星光。
            g.poly(&[(108, 44), (110, 52), (118, 54), (110, 56), (108, 64), (106, 56), (98, 54), (106, 52)], DEEP);
        }
        Status::Error => {
            hand(g, 32, 36);
            hand(g, 88, 36);
        }
        _ => {
            hand(g, 28, 126);
            hand(g, 92, 126);
        }
    }
}

/// 码耳：opencode 的第二套形象，圆头耳机 + 屏幕脸 + 圆手。
/// 和「小码」的方块显示器脑袋区分开：这只更圆、更软，表情全在屏幕上，
/// 手是两只真正的圆手，用来做挥手、思考、点赞这些动作。
fn body_opencode_bot(g: &mut Grid) {
    // 天线：头顶一颗小球，是这只角色的第二个记忆点（第一个是耳机）。
    g.rect(14, 0, 15, 4, DEEP);
    g.circle(14, 0, 1, DEEP);

    // 身体比头小一圈，重心下沉。
    g.ellipse(15, 31, 7, 6, DEEP);
    g.ellipse(15, 31, 6, 5, LIGHT);
    g.rect(12, 34, 18, 35, METAL);
    g.rect(11, 36, 14, 38, DEEP);
    g.rect(16, 36, 19, 38, DEEP);

    // 大圆头。
    g.ellipse(15, 14, 11, 10, DEEP);
    g.ellipse(15, 14, 10, 9, LIGHT);

    // 两侧耳罩：深色外框 + 中灰内衬，别用纯黑一坨。
    g.rrect(1, 10, 5, 20, 2, DEEP);
    g.rrect(25, 10, 29, 20, 2, DEEP);
    g.rect(2, 12, 4, 18, METAL);
    g.rect(26, 12, 28, 18, METAL);

    // 屏幕脸：深色底，表情用亮灰画上去。
    g.rrect(7, 9, 23, 20, 3, DEEP);
    g.rrect(8, 10, 22, 19, 2, CLOTH);
}

/// 码耳的脸：屏幕里画终端符号，状态一眼能读。
fn face_opencode_bot(g: &mut Grid, state: Status, phase: usize) {
    let dim = if phase == 5 { LIGHT } else { WHITE };
    match state {
        Status::Working => {
            // `>` 提示符 + 光标：五点撑开，三点在设备尺寸上会糊成一小撮白点。
            g.set(10, 12, dim);
            g.set(11, 13, dim);
            g.set(12, 14, dim);
            g.set(11, 15, dim);
            g.set(10, 16, dim);
            g.rect(15, 14, 17, 14, dim);
        }
        Status::Waiting => {
            g.set(12, 14, dim);
            g.set(15, 14, dim);
            g.set(18, 14, dim);
        }
        Status::Done => {
            // 对勾：右短左长，别画成叉。
            g.set(12, 15, dim);
            g.set(13, 16, dim);
            g.rect(14, 14, 18, 14, dim);
        }
        Status::Error => {
            g.rect(14, 12, 15, 16, dim);
            g.set(14, 18, dim);
        }
        _ => {
            g.rect(12, 14, 18, 14, dim);
        }
    }
}

/// 码耳精细版：圆头 + 耳罩 + 屏幕脸，描边和外套都用圆角。
fn body_opencode_bot_fine(g: &mut FineGrid) {
    // 天线：短杆 + 顶端小球。
    g.rect(58, 2, 62, 16, DEEP);
    g.circle(60, 3, 6, DEEP);
    g.circle(59, 2, 2, LIGHT);

    // 身体：比头小一圈，重心下沉。
    g.ellipse(60, 124, 29, 25, DEEP);
    g.ellipse(60, 124, 26, 22, LIGHT);
    g.rect(48, 136, 72, 142, METAL);
    // 脚。
    g.ellipse(44, 146, 10, 7, DEEP);
    g.ellipse(76, 146, 10, 7, DEEP);

    // 大圆头。
    g.ellipse(60, 58, 45, 41, DEEP);
    g.ellipse(60, 58, 42, 38, LIGHT);

    // 两侧耳罩：深色外框 + 中灰内衬，边缘圆滑。
    g.rrect(4, 40, 22, 84, 9, DEEP);
    g.rrect(98, 40, 116, 84, 9, DEEP);
    g.rrect(8, 46, 18, 78, 6, METAL);
    g.rrect(102, 46, 112, 78, 6, METAL);

    // 屏幕脸：深色底 + 圆角内屏。
    g.rrect(28, 36, 92, 84, 12, DEEP);
    g.rrect(32, 40, 88, 80, 9, CLOTH);
}

/// 码耳的脸：屏幕里画终端符号，状态一眼能读，圆角屏幕里符号更清楚。
fn face_opencode_bot_fine(g: &mut FineGrid, state: Status, phase: usize) {
    let dim = if phase == 5 { LIGHT } else { WHITE };
    match state {
        Status::Working => {
            // `>` 提示符 + 光标。
            g.poly(&[(40, 52), (48, 60), (40, 68), (44, 68), (52, 60), (44, 52)], dim);
            g.rect(60, 60, 72, 64, dim);
        }
        Status::Waiting => {
            // 三个点：省略号。
            g.circle(46, 60, 3, dim);
            g.circle(60, 60, 3, dim);
            g.circle(74, 60, 3, dim);
        }
        Status::Done => {
            // 对勾：右短左长。
            g.poly(&[(42, 62), (50, 70), (78, 46), (78, 54), (50, 78), (42, 70)], dim);
        }
        Status::Error => {
            g.rect(57, 48, 63, 68, dim);
            g.circle(60, 76, 3, dim);
        }
        _ => g.rect(42, 58, 78, 62, dim),
    }
}

/// 码耳的手：圆手 + 短臂。
fn arms_opencode_bot_fine(g: &mut FineGrid, state: Status, lift: i32) {
    let hand = |g: &mut FineGrid, x: i32, y: i32| {
        g.ellipse(x, y, 9, 9, DEEP);
        g.ellipse(x, y - 2, 6, 5, METAL);
    };
    match state {
        Status::Working => {
            g.rect(24, 108 + lift, 32, 128 + lift, LIGHT);
            hand(g, 28, 128 + lift);
            // 右手扶在耳罩外侧，别压到屏幕脸。
            g.rect(100, 84, 108, 112, LIGHT);
            hand(g, 104, 82);
        }
        Status::Waiting => {
            g.rect(24, 108, 32, 132, LIGHT);
            hand(g, 28, 134);
            g.rect(88, 108, 96, 132, LIGHT);
            hand(g, 92, 134);
        }
        Status::Done => {
            // 双手竖大拇指。
            g.rect(24, 96, 32, 116, LIGHT);
            g.rect(88, 96, 96, 116, LIGHT);
            hand(g, 28, 92);
            hand(g, 92, 92);
            g.rect(27, 78, 31, 90, WHITE);
            g.rect(89, 78, 93, 90, WHITE);
        }
        Status::Error => {
            hand(g, 28, 36);
            hand(g, 92, 36);
        }
        _ => {
            hand(g, 28, 128);
            hand(g, 92, 128);
        }
    }
}

/// 码耳的手：圆手 + 短臂，和身体之间留空隙。
fn arms_opencode_bot(g: &mut Grid, state: Status, lift: i32) {
    let hand = |g: &mut Grid, x: i32, y: i32| g.circle(x, y, 2, DEEP);
    match state {
        Status::Working => {
            // 左手敲键盘，右手托着下巴想事情。
            g.rect(6, 27 + lift, 8, 31 + lift, LIGHT);
            hand(g, 7, 31 + lift);
            g.rect(21, 19, 23, 27, LIGHT);
            hand(g, 22, 18);
        }
        Status::Waiting => {
            g.rect(6, 27, 8, 32, LIGHT);
            hand(g, 7, 33);
            g.rect(21, 27, 23, 32, LIGHT);
            hand(g, 22, 33);
        }
        Status::Done => {
            // 双手竖大拇指：举到胸前的小圆手 + 一道亮色拇指。
            g.rect(6, 24, 8, 29, LIGHT);
            g.rect(21, 24, 23, 29, LIGHT);
            hand(g, 7, 22);
            hand(g, 22, 22);
            g.rect(7, 19, 7, 21, WHITE);
            g.rect(22, 19, 22, 21, WHITE);
        }
        Status::Error => {
            hand(g, 7, 10);
            hand(g, 22, 10);
        }
        _ => {
            hand(g, 7, 31);
            hand(g, 22, 31);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(skin: Skin, state: Option<Status>, phase: usize) -> usize {
        let mut e = vec![];
        draw(&mut e, 254, 98, 4, skin, state, phase);
        e.len()
    }

    fn all_states() -> [Option<Status>; 7] {
        [
            None,
            Some(Status::Working),
            Some(Status::Waiting),
            Some(Status::Done),
            Some(Status::Error),
            Some(Status::Stopped),
            Some(Status::Unknown),
        ]
    }

    #[test]
    fn every_skin_and_state_stays_within_element_budget() {
        // 元素数只为栅格化和 PNG 体积兜底，设备走 PNG 通道不认这个数。
        // 精细造型在 p≥4 时直接输出一张设计稿图片（1 个 image 元素）；
        // 30×40 的粗造型仍按 150 的紧凑额度控制。
        for skin in Skin::ALL {
            let uses_image = matches!(skin, Skin::Sprout | Skin::OpencodeBot);
            let budget = if uses_image { 1 } else { 150 };
            for s in all_states() {
                for phase in 0..6 {
                    let n = count(skin, s, phase);
                    if uses_image {
                        assert_eq!(n, 1, "精细造型应输出单张设计稿图片，实际 {n}（{skin:?}/{s:?}）");
                    } else {
                        assert!(n > 20, "宠物必须真的画出东西，实际 {n} 个矩形（{skin:?}/{s:?}）");
                        assert!(
                            n <= budget,
                            "单个宠物不得超过 {budget} 个元素，实际 {n}（{skin:?}/{s:?}/拍 {phase}）"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn states_are_visually_distinct() {
        let render = |skin: Skin, s: Status| {
            let mut e = vec![];
            draw(&mut e, 254, 98, 4, skin, Some(s), 0);
            serde_json::to_string(&e).unwrap()
        };
        for skin in Skin::ALL {
            let base = render(skin, Status::Working);
            for s in [
                Status::Waiting,
                Status::Done,
                Status::Error,
                Status::Stopped,
                Status::Unknown,
            ] {
                assert_ne!(base, render(skin, s), "{skin:?} 的 {s:?} 必须与 Working 有可见差异");
            }
        }
    }

    #[test]
    fn skins_are_visually_distinct() {
        let render = |skin: Skin| {
            let mut e = vec![];
            draw(&mut e, 254, 98, 4, skin, Some(Status::Working), 0);
            serde_json::to_string(&e).unwrap()
        };
        for i in 0..Skin::ALL.len() {
            for j in i + 1..Skin::ALL.len() {
                assert_ne!(
                    render(Skin::ALL[i]),
                    render(Skin::ALL[j]),
                    "两套造型不能长得一样"
                );
            }
        }
    }

    #[test]
    fn every_skin_fits_inside_canvas() {
        for skin in Skin::ALL {
            let mut e = vec![];
            draw(&mut e, 254, 98, 4, skin, Some(Status::Working), 0);
            for v in e {
                let (x, y, w, h) = (
                    v["x"].as_i64().unwrap(),
                    v["y"].as_i64().unwrap(),
                    v["w"].as_i64().unwrap(),
                    v["h"].as_i64().unwrap(),
                );
                assert!(x >= 0 && y >= 0, "不能有负坐标：{v}");
                assert!(x + w <= 400 && y + h <= 300, "不能超出 400×300：{v}");
            }
        }
    }

    #[test]
    fn skin_ids_parse_back_and_unknown_is_rejected() {
        for skin in Skin::ALL {
            assert_eq!(Skin::parse(skin.id()), Some(skin));
            assert_eq!(Skin::parse(skin.name()), Some(skin));
            assert_eq!(Skin::parse(&skin.id().to_ascii_uppercase()), Some(skin));
        }
        assert_eq!(Skin::parse("nope"), None);
        assert_eq!(Skin::parse(""), None);
    }

    /// 造型归属：七只猫（含默认星芽喵）归 WorkBuddy，小豆归豆包，
    /// 小码与码耳归 opencode，两套鲸鱼归 DSH。这条规则同时管着 Web 后台的可选项、API 校验和长按切换。
    #[test]
    fn skin_ownership_splits_by_agent() {
        assert_eq!(Skin::Doubao.owner(), "doubao");
        assert_eq!(Skin::Opencode.owner(), "opencode");
        assert_eq!(Skin::OpencodeBot.owner(), "opencode");
        assert_eq!(Skin::Sprout.owner(), "workbuddy");
        assert_eq!(Skin::Whale.owner(), "dsh");
        assert_eq!(Skin::PixelWhale.owner(), "dsh");
        for s in Skin::ALL.iter().filter(|s| {
            !matches!(**s, Skin::Doubao | Skin::Opencode | Skin::OpencodeBot | Skin::Whale | Skin::PixelWhale)
        }) {
            assert_eq!(s.owner(), "workbuddy");
        }
        assert_eq!(Skin::for_agent("doubao"), vec![Skin::Doubao]);
        assert_eq!(Skin::for_agent("opencode"), vec![Skin::Opencode, Skin::OpencodeBot]);
        assert_eq!(Skin::for_agent("dsh"), vec![Skin::Whale, Skin::PixelWhale]);
        let cats = Skin::for_agent("workbuddy");
        assert_eq!(cats.len(), 7, "WorkBuddy 有七套猫");
        assert_eq!(cats[0], Skin::Sprout, "星芽喵是默认形象");
        assert_eq!(Skin::default(), Skin::Sprout);
        assert!(!cats.contains(&Skin::Doubao), "人形造型不能混进猫的循环");
        assert!(!cats.contains(&Skin::Opencode), "小码不能混进猫的循环");
        assert!(!cats.contains(&Skin::OpencodeBot), "码耳不能混进猫的循环");
        assert!(!cats.contains(&Skin::Whale), "小鲸鱼不能混进猫的循环");
        assert!(!cats.contains(&Skin::PixelWhale), "像素鲸不能混进猫的循环");
        assert!(Skin::Doubao.fits("doubao") && !Skin::Doubao.fits("workbuddy"));
        assert!(Skin::Opencode.fits("opencode") && !Skin::Opencode.fits("workbuddy"));
        assert!(Skin::OpencodeBot.fits("opencode") && !Skin::OpencodeBot.fits("workbuddy"));
        assert!(Skin::Whale.fits("dsh") && !Skin::Whale.fits("workbuddy"));
        assert!(Skin::PixelWhale.fits("dsh") && !Skin::PixelWhale.fits("workbuddy"));
        assert!(!Skin::Whale.fits("doubao") && !Skin::Whale.fits("opencode"));
        assert!(!Skin::PixelWhale.fits("doubao") && !Skin::PixelWhale.fits("opencode"));
        assert!(!Skin::OpencodeBot.fits("doubao") && !Skin::OpencodeBot.fits("dsh"));
        // 还不知道的 Agent 不做限制，免得新来源一上来就没有造型可用。
        assert_eq!(Skin::for_agent("future").len(), Skin::ALL.len());
    }

    /// dsh-TUI 官方像素鲸：横向鲸身、白肚横条、深蓝竖条眼、右上分叉双柱尾。
    /// 造型直接复刻 plugin-icon.svg，断言按官方点阵的关键位置。
    #[test]
    fn pixel_whale_matches_dsh_tui_logo() {
        let mut g = Grid::new();
        paint(&mut g, Skin::PixelWhale, Status::Working, 0);
        // 亮蓝鲸身、白肚横条、官方竖条眼。
        assert_eq!(g.get(10, 20), Some(CLOTH), "鲸身应为亮蓝灰");
        assert_eq!(g.get(10, 26), Some(WHITE), "白肚横条");
        assert_eq!(g.get(7, 21), Some(BLACK), "官方竖条眼在 x=7");
        // 右上分叉双柱尾：两柱之间有缺口。
        assert_eq!(g.get(24, 14), Some(BLACK), "左尾柱");
        assert_eq!(g.get(28, 14), Some(BLACK), "右尾柱");
        assert_eq!(g.get(26, 14), None, "两尾柱之间应留缺口");
        // 左上喷水泡。
        assert_eq!(g.get(2, 13), Some(LIGHT), "左上应有气泡");
    }

    /// 一眼要认得出是 DeepSeek：蓝发女仆 + 白围裙上的鲸 + 分叉鲸尾 + 呆毛环。
    #[test]
    fn whale_is_a_whale_not_a_cat() {
        let mut g = Grid::new();
        paint(&mut g, Skin::Whale, Status::Working, 0);
        // 呆毛环：5×5 方框，中间镂空。
        assert_eq!(g.get(14, 0), Some(DEEP), "呆毛环顶边");
        assert_eq!(g.get(12, 2), Some(DEEP), "呆毛环左边");
        assert_eq!(g.get(14, 2), None, "呆毛环中间应镂空");
        // 蓝发 + 白荷叶头箍 + 侧蝴蝶结。
        assert_eq!(g.get(15, 12), Some(METAL), "头发应为中蓝灰");
        assert_eq!(g.get(20, 8), Some(WHITE), "女仆头箍应是白边");
        // 浅色脸上的一对蓝眼睛，不是黑面罩。
        assert_eq!(g.get(15, 18), Some(LIGHT), "脸部应为浅色皮肤");
        assert_eq!(g.get(10, 15), Some(BLACK), "左眼描边");
        assert_eq!(g.get(10, 16), Some(DEEP), "左眼蓝瞳");
        assert_eq!(g.get(12, 15), Some(WHITE), "眼里要有高光");
        assert_ne!(g.get(15, 12), Some(BLACK), "不该有猫的黑面罩");
        // 白围裙上的鲸鱼标志 + 分叉鲸尾。
        let apron = (28..34).any(|y| (12..19).any(|x| g.get(x, y) == Some(WHITE)));
        assert!(apron, "应有白围裙");
        let mark = (28..34).any(|y| (12..19).any(|x| g.get(x, y) == Some(DEEP)));
        assert!(mark, "围裙上应有鲸鱼标志");
        assert_eq!(g.get(2, 32), Some(DEEP), "分叉鲸尾应露出");
        // 完成态：星星眼、张口笑。
        let mut done = Grid::new();
        paint(&mut done, Skin::Whale, Status::Done, 0);
        assert_eq!(done.get(11, 15), Some(BLACK), "完成态星星眼");
        assert_eq!(done.get(15, 21), Some(BLACK), "完成态张口笑");
    }

    /// 小码照的是 opencode 的图标：黑方块、两像素白框、框内黑屏。
    /// 这条断言防的是「以后有人把它改回猫骨架」——那就不再是 opencode 了。
    #[test]
    fn opencode_wears_its_own_icon_frame() {
        let mut g = Grid::new();
        paint(&mut g, Skin::Opencode, Status::Working, 0);
        // 外框是黑的，白框左右各两列——加粗是这只角色的体格，退回去就显空。
        assert_eq!(g.get(4, 10), Some(BLACK), "图标外壳应为黑");
        assert_eq!(g.get(6, 10), Some(WHITE), "白框左边外沿");
        assert_eq!(g.get(7, 10), Some(WHITE), "白框左边内沿（两像素厚）");
        assert_eq!(g.get(23, 10), Some(WHITE), "白框右边内沿");
        assert_eq!(g.get(24, 10), Some(WHITE), "白框右边外沿");
        // 框内是屏幕，工作态在左侧写实心 `>`，底部刷代码行。
        assert_eq!(g.get(15, 16), Some(BLACK), "屏幕底色应为黑");
        assert_eq!(g.get(11, 9), Some(WHITE), "工作态应有提示符");
        assert_eq!(g.get(11, 15), Some(LIGHT), "工作态底部应有代码行");
        // 胸口指示灯：干活时亮，出错时灭。
        assert_eq!(g.get(15, 27), Some(WHITE), "工作态胸口灯应亮");
        let mut err = Grid::new();
        paint(&mut err, Skin::Opencode, Status::Error, 0);
        assert_eq!(err.get(15, 27), Some(BLACK), "出错时胸口灯应灭");
        // 头顶不加状态符：图标是一整块黑，压符号只会糊掉。
        // 工作态 badge 会点 (23,1)，这里必须是空的。
        assert_eq!(g.get(23, 1), None, "opencode 不画头顶 badge");
        // 完成态屏幕里应是勾，不是提示符。
        let mut done = Grid::new();
        paint(&mut done, Skin::Opencode, Status::Done, 0);
        assert_eq!(done.get(10, 10), Some(BLACK), "完成态不再显示提示符");
        assert_eq!(done.get(11, 13), Some(WHITE), "勾的左端");
        assert_eq!(done.get(12, 13), Some(WHITE), "勾的左端应有两像素厚");
    }

    /// 豆包是唯一一套拟人造型：脸画在浅色皮肤上，眼睛必须是深色。
    /// 这条断言防的是"以后有人把它并回共用 face()"，那样会变成黑面罩白眼。
    #[test]
    fn doubao_face_is_dark_eyes_on_light_skin() {
        let mut g = Grid::new();
        paint(&mut g, Skin::Doubao, Status::Working, 0);
        // 脸中央是浅色皮肤。
        assert_eq!(g.get(9, 13), Some(LIGHT), "脸颊应为浅色");
        // 两只眼都是纯黑，且左右对称（以 x=14 为中线）。
        for (x, mirror) in [(10, 18), (11, 17)] {
            assert_eq!(g.get(x, 15), Some(BLACK), "({x},15) 应为黑眼");
            assert_eq!(g.get(x, 15), g.get(mirror, 15), "眼睛左右应对称");
        }
        // 右上角留一格高光：3×3 全黑在屏幕上像两颗铆钉，抠掉才有神。
        assert_eq!(g.get(12, 14), Some(LIGHT), "眼睛右上角应有高光");
        assert_eq!(g.get(18, 14), Some(LIGHT), "高光要左右对称");
        // 完成态是 `++` 星星眼：横竖各一笔，圆眼的左上角要让出来。
        let mut done = Grid::new();
        paint(&mut done, Skin::Doubao, Status::Done, 0);
        assert_eq!(done.get(10, 14), Some(LIGHT), "完成态不该是圆眼");
        assert_eq!(done.get(11, 15), Some(BLACK), "完成态应为十字眼的中心");
        assert_eq!(done.get(11, 14), Some(BLACK), "十字眼要有竖笔");
        // 等待态是 `||` 竖线眼：三行只中间一列是黑的。
        let mut wait = Grid::new();
        paint(&mut wait, Skin::Doubao, Status::Waiting, 0);
        for y in 14..=16 {
            assert_eq!(wait.get(11, y), Some(BLACK), "竖线眼 (11,{y}) 应为黑");
            assert_eq!(wait.get(10, y), Some(LIGHT), "竖线眼两侧要留皮肤");
        }
    }
}

