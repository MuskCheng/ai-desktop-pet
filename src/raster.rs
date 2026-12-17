//! 场景光栅化：把 layout 输出的元素列表（rect / text）画成 400×300 灰度 PNG。
//!
//! 上游项目把这步交给 ZECTRIX Hub 的公共渲染器；本机程序没有 Hub，
//! 因此这里用 fontdue + 系统字体实现同样的元素语义：
//! - `rect`：`fill` 有值则填充灰度，无值则描 1px 边（w/h 为 0 时画直线）
//! - `text`：`y` 是基线，`width_limit` 是可用宽度，超宽按像素裁剪
//! - `image`：`src` 是 data URI，按 `w`/`h` 缩放后灰度抖动成 1-bit；
//!   `shape: "circle"` 裁成圆形（B 站头像和网站保持一致）
//!
//! 输出是连续灰阶 PNG，不做任何量化或抖动——灰阶压缩由 SDK 按设备色板完成。

use anyhow::{Context, Result};
use fontdue::{Font, FontSettings};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use serde_json::Value;
use std::path::PathBuf;

pub const W: i32 = 400;
pub const H: i32 = 300;

pub struct Fonts {
    regular: Font,
    bold: Font,
}

fn font_dir() -> PathBuf {
    let root = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(root).join("Fonts")
}

fn load_first(names: &[&str]) -> Result<Font> {
    let dir = font_dir();
    let mut tried = vec![];
    for name in names {
        let path = dir.join(name);
        if !path.is_file() {
            continue;
        }
        let bytes =
            std::fs::read(&path).with_context(|| format!("无法读取字体 {}", path.display()))?;
        match Font::from_bytes(
            bytes,
            FontSettings {
                collection_index: 0,
                ..Default::default()
            },
        ) {
            Ok(f) => return Ok(f),
            Err(e) => tried.push(format!("{}: {e}", path.display())),
        }
    }
    anyhow::bail!(
        "没有可用的中文字体（尝试过 {names:?}）：{}",
        tried.join("; ")
    )
}

impl Fonts {
    pub fn load() -> Result<Self> {
        Ok(Self {
            regular: load_first(&["msyh.ttc", "simhei.ttf", "Deng.ttf", "simsun.ttc"])?,
            bold: load_first(&["msyhbd.ttc", "simhei.ttf", "Dengb.ttf", "msyh.ttc"])?,
        })
    }
}

struct Canvas {
    pixels: Vec<u8>,
}

impl Canvas {
    fn new() -> Self {
        Self {
            pixels: vec![255; (W * H) as usize],
        }
    }

    fn set(&mut self, x: i32, y: i32, gray: u8) {
        if x < 0 || y < 0 || x >= W || y >= H {
            return;
        }
        self.pixels[(y * W + x) as usize] = gray;
    }

    /// 用覆盖率把前景色混合到已有像素上，保留文字边缘的灰阶过渡。
    fn blend(&mut self, x: i32, y: i32, coverage: u8, ink: u8) {
        if x < 0 || y < 0 || x >= W || y >= H || coverage == 0 {
            return;
        }
        let idx = (y * W + x) as usize;
        let bg = self.pixels[idx] as u32;
        let cov = coverage as u32;
        self.pixels[idx] = ((bg * (255 - cov) + ink as u32 * cov) / 255) as u8;
    }

    /// 实心圆：按像素中心到圆心的距离判断，边缘不抗锯齿（墨水屏上硬边更干净）。
    fn fill_circle(&mut self, x: i32, y: i32, d: i32, gray: u8) {
        if d <= 0 {
            return;
        }
        let r = d as f32 / 2.0;
        let (cx, cy) = (x as f32 + r, y as f32 + r);
        for py in y..y + d {
            for px in x..x + d {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                if dx * dx + dy * dy <= r * r {
                    self.set(px, py, gray);
                }
            }
        }
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, gray: u8) {
        for py in y..y + h {
            for px in x..x + w {
                self.set(px, py, gray);
            }
        }
    }

    /// 圆角矩形填充：圆角处按带符号距离算覆盖率，带抗锯齿。
    fn fill_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, gray: u8) {
        if r <= 0 {
            return self.fill_rect(x, y, w, h, gray);
        }
        let r = r.min(w / 2).min(h / 2) as f32;
        let cx = x as f32 + w as f32 / 2.0;
        let cy = y as f32 + h as f32 / 2.0;
        let hx = w as f32 / 2.0 - r;
        let hy = h as f32 / 2.0 - r;
        for py in y..y + h {
            for px in x..x + w {
                let dx = (px as f32 + 0.5 - cx).abs() - hx;
                let dy = (py as f32 + 0.5 - cy).abs() - hy;
                // 圆角矩形 SDF（标准公式，末尾必须减 r）：内部为负，外部为正；
                // 0.5px 过渡带做抗锯齿
                let dist = dx.max(dy).min(0.0) + dx.max(0.0).hypot(dy.max(0.0)) - r;
                let cov = ((0.5 - dist) * 255.0).clamp(0.0, 255.0) as u8;
                if cov > 0 {
                    self.blend(px, py, cov, gray);
                }
            }
        }
    }

    /// 圆角描边：按圆角矩形的带符号距离取 1px 轮廓，
    /// 和 fill_round_rect 用同一套几何，圆角大小一致。
    fn stroke_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, gray: u8) {
        if r <= 0 || w <= 0 || h <= 0 {
            return self.stroke_rect(x, y, w, h, gray);
        }
        let r = r.min(w / 2).min(h / 2) as f32;
        let cx = x as f32 + w as f32 / 2.0;
        let cy = y as f32 + h as f32 / 2.0;
        let hx = w as f32 / 2.0 - r;
        let hy = h as f32 / 2.0 - r;
        for py in y..y + h {
            for px in x..x + w {
                let dx = (px as f32 + 0.5 - cx).abs() - hx;
                let dy = (py as f32 + 0.5 - cy).abs() - hy;
                let dist = dx.max(dy).min(0.0) + dx.max(0.0).hypot(dy.max(0.0)) - r;
                if dist.abs() <= 0.5 {
                    self.set(px, py, gray);
                }
            }
        }
    }

    fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, gray: u8) {
        if h <= 0 {
            for px in x..x + w.max(1) {
                self.set(px, y, gray);
            }
            return;
        }
        if w <= 0 {
            for py in y..y + h.max(1) {
                self.set(x, py, gray);
            }
            return;
        }
        for px in x..x + w {
            self.set(px, y, gray);
            self.set(px, y + h - 1, gray);
        }
        for py in y..y + h {
            self.set(x, py, gray);
            self.set(x + w - 1, py, gray);
        }
    }
}

fn int(el: &Value, key: &str, default: i32) -> i32 {
    el[key].as_i64().map(|v| v as i32).unwrap_or(default)
}

fn draw_rect(c: &mut Canvas, el: &Value) {
    let (x, y, w, h) = (
        int(el, "x", 0),
        int(el, "y", 0),
        int(el, "w", 0),
        int(el, "h", 0),
    );
    let radius = int(el, "radius", 0);
    // `shape: "circle"` 用来画圆形占位块（头像没拉到时的底圈），
    // 半径取短边的一半，非正方形也能得到内切圆。
    if el["shape"].as_str() == Some("circle") {
        if let Some(gray) = el["fill"].as_u64() {
            c.fill_circle(x, y, w.min(h), gray.min(255) as u8);
            return;
        }
    }
    match el["fill"].as_u64() {
        Some(gray) => c.fill_round_rect(x, y, w, h, radius, gray.min(255) as u8),
        None => c.stroke_round_rect(x, y, w, h, radius, 0),
    }
}

/// 像素点阵：`{"type":"bitmap","x":..,"y":..,"rows":["..##..",...],"fill":0}`，
/// `#` 或 `1` 为墨点，其余留白。用于充电小闪电这类需要逐像素可控的小图标。
fn draw_bitmap(c: &mut Canvas, el: &Value) {
    let Some(gray) = el["fill"].as_u64() else {
        return;
    };
    let gray = gray.min(255) as u8;
    let (x, y) = (int(el, "x", 0), int(el, "y", 0));
    let Some(rows) = el["rows"].as_array() else {
        return;
    };
    for (dy, row) in rows.iter().enumerate() {
        let Some(s) = row.as_str() else {
            continue;
        };
        for (dx, ch) in s.chars().enumerate() {
            if ch == '#' || ch == '1' {
                c.set(x + dx as i32, y + dy as i32, gray);
            }
        }
    }
}

/// 小字二值化上限。设备的图片通道最终按 1-bit 显示，12–15px 字的抗锯齿灰边
/// 会被误差扩散切成斑点，实拍看着就是「发虚」。场景里给文字加 `"crisp": true`
/// 时，这个尺寸以下直接打成纯黑纯白。
const CRISP_MAX_SIZE: i32 = 15;

fn draw_text(c: &mut Canvas, el: &Value, fonts: &Fonts) {
    let content = el["content"].as_str().unwrap_or("");
    if content.is_empty() {
        return;
    }
    let x = int(el, "x", 0);
    let baseline = int(el, "y", 0);
    let size = int(el, "size", 12).clamp(6, 96) as f32;
    let limit = int(el, "width_limit", W - x);
    let right = (x + limit).min(W);
    let bold = el["weight"].as_str() == Some("bold");
    let font = if bold { &fonts.bold } else { &fonts.regular };
    // 墨水色默认黑；黑底白字徽章传 "color":255。
    let ink = el["color"].as_u64().map(|v| v.min(255) as u8).unwrap_or(0);
    // 默认保留抗锯齿（本机直推是 16 级灰阶，灰边能留住），图片卡片这类会被
    // 云端压成黑白的场景显式要求 `crisp`。
    let crisp = el["crisp"].as_bool().unwrap_or(false) && size <= CRISP_MAX_SIZE as f32;

    // 右对齐 / 居中：先量总宽，再从右边界（或栏中心）落笔；量不出宽度时退化为左对齐。
    let align = el["align"].as_str();
    let total: f32 = if matches!(align, Some("right") | Some("center")) {
        content
            .chars()
            .map(|ch| font.rasterize(ch, size).0.advance_width)
            .sum()
    } else {
        0.0
    };
    let mut pen = x as f32;
    match align {
        Some("right") => pen = (right as f32 - total).max(x as f32),
        Some("center") => pen = (x as f32 + (limit as f32 - total) / 2.0).max(x as f32),
        _ => {}
    }
    for ch in content.chars() {
        let (metrics, bitmap) = font.rasterize(ch, size);
        if pen >= right as f32 {
            break;
        }
        let left = pen.round() as i32 + metrics.xmin;
        let top = baseline - (metrics.ymin + metrics.height as i32);
        for row in 0..metrics.height {
            for col in 0..metrics.width {
                let coverage = bitmap[row * metrics.width + col];
                if coverage == 0 {
                    continue;
                }
                let px = left + col as i32;
                if px >= right {
                    continue;
                }
                if crisp {
                    // 阈值取 0.45 而不是 0.5：横/竖笔画正好落在两行（列）中间时，
                    // 两侧覆盖率各约 0.5，按 128 切会把整条笔画一起切掉，看着就是断笔。
                    if coverage >= 115 {
                        c.set(px, top + row as i32, ink);
                    }
                } else {
                    c.blend(px, top + row as i32, coverage, ink);
                }
            }
        }
        pen += metrics.advance_width;
    }
}

/// 把一张位图（data URI）画进画布：缩放到目标尺寸 → 灰度 → Floyd–Steinberg 抖动。
///
/// 墨水屏只有黑白两级，头像必须抖动，否则整块糊成一团灰。圆形裁剪按像素到圆心的
/// 距离算，边缘保留一点点抗锯齿会显得脏，所以直接硬裁。
fn draw_image(c: &mut Canvas, el: &Value) {
    let src = el["src"].as_str().unwrap_or("");
    let payload = src.split_once(',').map(|(_, b)| b).unwrap_or(src);
    let Ok(bytes) = base64_decode(payload) else {
        return;
    };
    let Ok(img) = image::load_from_memory(&bytes) else {
        return;
    };
    let x = int(el, "x", 0);
    let y = int(el, "y", 0);
    let w = int(el, "w", 0).clamp(1, W);
    let h = int(el, "h", 0).clamp(1, H);
    let circle = el["shape"].as_str() == Some("circle");
    // 线稿模式：图片本身就是纯黑白两级（宠物设计稿），缩小时用最近邻、
    // 落笔用硬阈值，绝不插值也不抖动——插值出的灰边会被抖动切成脏点，
    // 把干净的线条毁成毛边。照片 / 头像仍走下面的抖动路径。
    let sharp = el["sharp"].as_bool().unwrap_or(false);
    let raw = img.to_luma8();
    let filter = if sharp {
        image::imageops::FilterType::Nearest
    } else {
        image::imageops::FilterType::Triangle
    };
    let gray = image::imageops::resize(&raw, w as u32, h as u32, filter);

    let mut bits = vec![false; (w * h) as usize];
    if sharp {
        for row in 0..h {
            for col in 0..w {
                bits[(row * w + col) as usize] = gray.get_pixel(col as u32, row as u32)[0] < 128;
            }
        }
        // 小尺寸线稿缩小后线条会细到 1px、局部断开；按需做一次四邻域膨胀，
        // 让描边重新连起来。大图不加粗，否则线条会变胖失真。
        if el["thicken"].as_bool().unwrap_or(false) {
            let mut grown = bits.clone();
            for row in 0..h {
                for col in 0..w {
                    if bits[(row * w + col) as usize] {
                        for (dy, dx) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
                            let (nr, nc) = (row + dy, col + dx);
                            if nr >= 0 && nr < h && nc >= 0 && nc < w {
                                grown[(nr * w + nc) as usize] = true;
                            }
                        }
                    }
                }
            }
            bits = grown;
        }
    } else {
        // 先算 1-bit 抖动结果，再按形状落笔。
        let mut err = vec![0f32; (w + 2) as usize];
        for row in 0..h {
            let mut next = vec![0f32; (w + 2) as usize];
            for col in 0..w {
                let v = gray.get_pixel(col as u32, row as u32)[0] as f32 + err[(col + 1) as usize];
                let on = v < 128.0;
                bits[(row * w + col) as usize] = on;
                let e = v - if on { 0.0 } else { 255.0 };
                // Floyd–Steinberg：右 7/16、左下 3/16、下 5/16、右下 1/16。
                err[(col + 2) as usize] += e * 7.0 / 16.0;
                next[col as usize] += e * 3.0 / 16.0;
                next[(col + 1) as usize] += e * 5.0 / 16.0;
                next[(col + 2) as usize] += e * 1.0 / 16.0;
            }
            err = next;
        }
    }

    let r = w.min(h) as f32 / 2.0;
    let (cx, cy) = (x as f32 + w as f32 / 2.0, y as f32 + h as f32 / 2.0);
    for row in 0..h {
        for col in 0..w {
            if !bits[(row * w + col) as usize] {
                continue;
            }
            if circle {
                let dx = x as f32 + col as f32 + 0.5 - cx;
                let dy = y as f32 + row as f32 + 0.5 - cy;
                if dx * dx + dy * dy > r * r {
                    continue;
                }
            }
            c.set(x + col, y + row, 0);
        }
    }
}

fn base64_decode(s: &str) -> Result<Vec<u8>> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    STANDARD.decode(s.trim()).context("头像数据不是合法 base64")
}

pub fn render(scene: &Value, fonts: &Fonts) -> Vec<u8> {
    let mut canvas = Canvas::new();
    if let Some(elements) = scene["elements"].as_array() {
        for el in elements {
            match el["type"].as_str() {
                Some("rect") => draw_rect(&mut canvas, el),
                Some("bitmap") => draw_bitmap(&mut canvas, el),
                Some("text") => draw_text(&mut canvas, el, fonts),
                Some("image") => draw_image(&mut canvas, el),
                _ => {}
            }
        }
    }
    canvas.pixels
}

pub fn encode_png(pixels: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(pixels, W as u32, H as u32, ExtendedColorType::L8)
        .context("PNG 编码失败")?;
    Ok(out)
}

/// 从整幅渲染结果里裁一块出来单独编码 PNG。
///
/// 管理后台的造型缩略图只关心宠物那一小块，整幅 400×300 编码出去
/// 既费流量又要前端再缩放；裁完只剩 166×216，体积小一个量级。
pub fn crop_png(pixels: &[u8], x: i32, y: i32, w: i32, h: i32) -> Result<Vec<u8>> {
    anyhow::ensure!(w > 0 && h > 0, "裁切尺寸必须为正");
    let mut out = vec![255u8; (w * h) as usize];
    for row in 0..h {
        let sy = y + row;
        if sy < 0 || sy >= H {
            continue;
        }
        for col in 0..w {
            let sx = x + col;
            if sx < 0 || sx >= W {
                continue;
            }
            out[(row * w + col) as usize] = pixels[(sy * W + sx) as usize];
        }
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&out, w as u32, h as u32, ExtendedColorType::L8)
        .context("PNG 编码失败")?;
    Ok(png)
}

pub fn to_png(scene: &Value, fonts: &Fonts) -> Result<Vec<u8>> {
    encode_png(&render(scene, fonts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canvas_is_400x300_white_by_default() {
        let px = render(
            &json!({"canvas":{"w":400,"h":300},"elements":[]}),
            &Fonts::load().unwrap(),
        );
        assert_eq!(px.len(), 400 * 300);
        assert!(px.iter().all(|p| *p == 255));
    }

    fn dark(pixels: &[u8]) -> usize {
        pixels.iter().filter(|p| **p < 128).count()
    }

    /// 头像图元：位图要能画进来，且 `shape: circle` 必须把四角裁掉。
    /// 四角留白是「圆形头像」和「方形头像」唯一的像素级差别。
    #[test]
    fn image_element_draws_and_crops_to_circle() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        use image::{ExtendedColorType as ECT, ImageEncoder};
        let f = Fonts::load().unwrap();
        // 全黑 40×40，任何一点画上去都应该是黑的。
        let img = image::GrayImage::from_pixel(40, 40, image::Luma([20u8]));
        let mut buf = Vec::new();
        PngEncoder::new(&mut buf)
            .write_image(img.as_raw(), 40, 40, ECT::L8)
            .unwrap();
        let src = format!("data:image;base64,{}", STANDARD.encode(&buf));
        let src_clone = src.clone();
        let scene = json!({"elements":[
            {"type":"image","src":src,"x":10,"y":10,"w":40,"h":40,"shape":"circle"}
        ]});
        let px = render(&scene, &f);
        let at = |x: i32, y: i32| px[(y * W + x) as usize];
        // 圆心（10+20, 10+20）是黑的。
        assert_eq!(at(30, 30), 0, "圆心应该是黑的");
        // 外接正方形的四角在圆外，必须保持白底。
        for (x, y) in [(11, 11), (48, 11), (11, 48), (48, 48)] {
            assert_eq!(at(x, y), 255, "圆外 ({x},{y}) 不该被画出方形角");
        }
        // 去掉 shape 再画一次：四角这时应该是黑的，证明上面裁掉的不是「图本来就没画到」。
        let square = json!({"elements":[
            {"type":"image","src":src_clone,"x":10,"y":10,"w":40,"h":40}
        ]});
        let sq = render(&square, &f);
        assert_eq!(sq[(11 * W + 11) as usize], 0, "方形模式下左上角应是黑的");
    }

    #[test]
    fn rect_fill_and_stroke() {
        let f = Fonts::load().unwrap();
        let filled = render(
            &json!({"elements":[{"type":"rect","x":10,"y":10,"w":20,"h":20,"fill":0}]}),
            &f,
        );
        assert_eq!(dark(&filled), 400);
        // w=0/h=0 的描边退化为 1px 直线
        let line = render(
            &json!({"elements":[{"type":"rect","x":16,"y":82,"w":100,"h":0}]}),
            &f,
        );
        assert_eq!(dark(&line), 100);
        let vline = render(
            &json!({"elements":[{"type":"rect","x":16,"y":80,"w":0,"h":10}]}),
            &f,
        );
        assert_eq!(dark(&vline), 10);
    }

    #[test]
    fn rounded_rect_stroke_rounds_the_corners() {
        let f = Fonts::load().unwrap();
        let px = render(
            &json!({"elements":[{"type":"rect","x":10,"y":10,"w":40,"h":30,"radius":12}]}),
            &f,
        );
        let at = |x, y| px[(y * 400 + x) as usize];
        assert_eq!(at(10, 10), 255, "圆角矩形左上角外应留白");
        assert_eq!(at(49, 10), 255, "右上角外应留白");
        assert_eq!(at(10, 25), 0, "左侧边中段应是黑线");
        assert_eq!(at(25, 10), 0, "顶边中段应是黑线");
    }

    #[test]
    fn text_draws_ink_and_respects_width_limit() {
        let f = Fonts::load().unwrap();
        let wide = render(
            &json!({"elements":[{"type":"text","content":"工作搭子","x":20,"y":60,"size":28,"width_limit":300}]}),
            &f,
        );
        assert!(dark(&wide) > 100, "文字应产生黑色像素");
        let clipped = render(
            &json!({"elements":[{"type":"text","content":"工作搭子","x":20,"y":60,"size":28,"width_limit":40}]}),
            &f,
        );
        assert!(dark(&clipped) < dark(&wide), "超宽内容必须裁剪");
        // 裁剪只作用于 x 之后：起点左侧与宽度上限右侧都必须保持白色
        let narrow = render(
            &json!({"elements":[{"type":"text","content":"工作搭子","x":300,"y":60,"size":28,"width_limit":20}]}),
            &f,
        );
        for y in 0..300 {
            for x in 0..300 {
                assert_eq!(
                    narrow[(y * 400 + x) as usize],
                    255,
                    "文字起点左侧必须保持白色"
                );
            }
            for x in 320..400 {
                assert_eq!(
                    narrow[(y * 400 + x) as usize],
                    255,
                    "宽度限制外必须保持白色"
                );
            }
        }
    }

    #[test]
    fn right_aligned_text_hugs_the_right_edge() {
        let f = Fonts::load().unwrap();
        let px = render(
            &json!({"elements":[{"type":"text","content":"跟随","x":0,"y":60,"size":20,"width_limit":400,"align":"right"}]}),
            &f,
        );
        let cols: Vec<i32> = (0..400)
            .filter(|x| (0..300).any(|y| px[(y * 400 + x) as usize] < 200))
            .collect();
        assert!(!cols.is_empty());
        let rightmost = *cols.last().unwrap();
        let leftmost = *cols.first().unwrap();
        assert!(rightmost >= 380, "文字应贴近右边界，实际右端 {rightmost}");
        assert!(leftmost > 300, "右对齐后左侧应留白，实际左端 {leftmost}");
    }

    #[test]
    fn crisp_text_is_binary_and_plain_text_keeps_antialiasing() {
        let f = Fonts::load().unwrap();
        // 图片卡片显式要求 crisp：小字必须只有纯黑/纯白，否则云端压成黑白时
        // 灰边会变成斑点，实拍就是「发虚」。
        let crisp = render(
            &json!({"elements":[{"type":"text","content":"获赞 投币","x":16,"y":40,"size":13,"width_limit":300,"crisp":true}]}),
            &f,
        );
        assert!(
            crisp.iter().all(|&v| v == 0 || v == 255),
            "crisp 小字应二值化，不允许出现灰边"
        );
        // 没写 crisp 的走原来的抗锯齿：本机直推是 16 级灰阶，灰边留得住。
        let plain = render(
            &json!({"elements":[{"type":"text","content":"获赞 投币","x":16,"y":40,"size":13,"width_limit":300}]}),
            &f,
        );
        assert!(
            plain.iter().any(|&v| v > 0 && v < 255),
            "默认文字应保留抗锯齿"
        );
    }

    #[test]
    fn text_y_is_baseline_not_top() {
        let f = Fonts::load().unwrap();
        // 上游布局把 y 当基线：size=28、y=59 的字块必须整体落在基线之上
        let px = render(
            &json!({"elements":[{"type":"text","content":"工作搭子","x":16,"y":59,"size":28,"width_limit":340}]}),
            &f,
        );
        let rows: Vec<i32> = (0..300)
            .filter(|y| (0..400).any(|x| px[(y * 400 + x) as usize] < 200))
            .collect();
        let top = *rows.first().unwrap();
        let bottom = *rows.last().unwrap();
        // 允许少量下伸笔画（如「子」的竖钩）与抗锯齿，但绝不能是「以 y 为顶」的 59..90
        assert!(bottom <= 65, "字块主体必须落在基线附近，实际底边 {bottom}");
        assert!(
            (30..=40).contains(&top),
            "字块顶部应在基线上方约一个字号处，实际 {top}"
        );
    }

    #[test]
    fn bitmap_plots_exactly_the_marked_pixels() {
        // 两行点阵：只画 # 所在像素，按 x/y 偏移；越界像素静默忽略。
        let px = render(
            &json!({"elements":[{"type":"bitmap","x":399,"y":10,"fill":0,
                "rows":["##","#."]}]}),
            &Fonts::load().unwrap(),
        );
        let at = |x: i32, y: i32| px[(y * 400 + x) as usize];
        assert_eq!(at(399, 10), 0, "# 要画成墨点");
        assert_eq!(at(399, 11), 0, "第二行 # 要画在 y+1");
        assert_eq!(at(398, 10), 255, ". 必须留白");
        assert_eq!(at(398, 11), 255, "点阵左侧不能溢出");
        assert_eq!(at(399, 12), 255, "点阵下方不能溢出");
        assert_eq!(at(0, 11), 255, "超出右缘的像素不能绕回下一行");
    }
}
