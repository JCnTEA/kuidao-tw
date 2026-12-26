//! 皮膚調色板：把按深色主題畫好的島體內容，整體映射到淺色皮膚的配色。
//!
//! 島上的頁面、圖標與控件都按「黑底白字」設計，顏色散落在幾十處繪製代碼裡。
//! 這裡不逐處改寫，而是在一幀畫完之後對島體內容的圖形統一換色：
//! - 中性色按亮度對調：白字 → 墨色，黑底卡片 → 紙色，灰階按比例落在兩者之間；
//! - 強調色（藍）換成皮膚的主題色，其餘彩色略加深，保證在淺底上可讀；
//! - 帶紋理的圖形（專輯封面、應用圖標）原樣保留。

use eframe::egui::{self, Color32};
use eframe::epaint::{shape_transform::adjust_colors, ColorMode, Shape};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// 原來的「黑」映射到的底色（sRGB 0..255）。
    pub paper: [u8; 3],
    /// 原來的「白」映射到的文字色。
    pub ink: [u8; 3],
    /// 藍色強調色替換成的主題色；None 表示保留色相，只加深。
    pub accent: Option<[u8; 3]>,
    /// 深色塊（原卡片、按鈕底）的不透明度係數：毛玻璃讓卡片也帶一點通透。
    pub dark_alpha: f32,
    /// 文字類中性色的亮度曲線（1 = 線性；小於 1 讓灰字更亮，用於深色玻璃）。
    pub lift: f32,
    /// 非強調彩色的加深係數（淺底上需要加深；深色玻璃保持 1）。
    pub darken: f32,
    /// 深色塊（卡片、按鈕底）映射時的亮度係數：越小越接近紙色，毛玻璃淺色用它做白色磨砂按鈕。
    pub chip: f32,
    /// 保留玻璃前景的高光、描邊和凹槽。
    pub glass_chrome: bool,
}

/// 經典皮膚的原色基準，供外觀資源包替換部分令牌。
#[cfg(feature = "sdk-js")]
pub(crate) const CLASSIC: Palette = Palette { paper: [0, 0, 0], ink: [255, 255, 255], accent: None, dark_alpha: 1.0, lift: 1.0, darken: 1.0, chip: 1.0, glass_chrome: false };

/// 奶油（參考 Oyen）：暖白底、深棕字、橙色強調。
pub const CREAM: Palette = Palette { paper: [255, 243, 228], ink: [46, 32, 22], accent: Some([240, 138, 36]), dark_alpha: 1.0, lift: 1.0, darken: 0.78, chip: 1.0, glass_chrome: false };
/// 毛玻璃·淺：白色磨砂、近黑字、系統藍。
pub const GLASS_LIGHT: Palette = Palette { paper: [255, 255, 255], ink: [22, 22, 26], accent: Some([10, 112, 230]), dark_alpha: 0.8, lift: 1.0, darken: 0.78, chip: 0.6, glass_chrome: false };
/// 玻璃前景淺色調色板：保留白色輪廓，提高灰字與背景的對比度。
pub const GLASS_LIGHT_READABLE: Palette = Palette { paper: [255, 255, 255], ink: [22, 22, 26], accent: Some([10, 112, 230]), dark_alpha: 0.8, lift: 0.45, darken: 0.78, chip: 0.6, glass_chrome: true };
/// 毛玻璃·深：保持黑底白字，只把灰色文字提亮、卡片底調透，適配更通透的深色玻璃。
pub const GLASS_DARK: Palette = Palette { paper: [0, 0, 0], ink: [255, 255, 255], accent: None, dark_alpha: 0.5, lift: 0.6, darken: 1.0, chip: 1.0, glass_chrome: false };

/// 懸浮漸層：由上而下的色停（sRGB 0..255），t=0 取第一段、t=1 取最後一段。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    pub stops: [[u8; 3]; 3],
}

pub const GRADIENT_BRIGHTNESS_MIN: u32 = 60;
pub const GRADIENT_BRIGHTNESS_MAX: u32 = 100;
pub const GRADIENT_BRIGHTNESS_DEFAULT: u32 = 80;

impl Gradient {
    /// 依亮度百分比把色停往黑色收；100% 保持原色，60% 最暗。文字與圖示不受影響。
    pub fn dimmed(self, percent: u32) -> Self {
        let scale = percent.clamp(GRADIENT_BRIGHTNESS_MIN, GRADIENT_BRIGHTNESS_MAX) as f32 / 100.0;
        let mut stops = self.stops;
        for stop in &mut stops {
            for channel in stop {
                *channel = (*channel as f32 * scale).round().clamp(0.0, 255.0) as u8;
            }
        }
        Self { stops }
    }
    /// 取 t 位置的顏色（三段線性內插，t 夾在 0..1）。
    pub fn at(&self, t: f32) -> Color32 {
        let seg = (self.stops.len() - 1) as f32;
        let t = t.clamp(0.0, 1.0) * seg;
        let i = (t as usize).min(self.stops.len() - 2);
        let k = (t - i as f32).clamp(0.0, 1.0);
        let (a, b) = (self.stops[i], self.stops[i + 1]);
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgb(mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2]))
    }
    /// 中段色：設定頁小預覽與膠囊形狀用單色表現時取它。
    pub fn mid(&self) -> Color32 {
        self.at(0.5)
    }
}

/// 懸浮·紫霞：深紫 → 洋紅 → 桃紅。
pub const GRAD_AURORA: Gradient = Gradient { stops: [[64, 12, 134], [178, 16, 148], [232, 22, 86]] };
/// 懸浮·深海：淺藍 → 藍 → 深藍。
pub const GRAD_ABYSS: Gradient = Gradient { stops: [[88, 138, 224], [38, 88, 190], [14, 52, 132]] };
/// 懸浮·霓虹：綠黃 → 橙 → 紫。
pub const GRAD_NEON: Gradient = Gradient { stops: [[126, 208, 112], [242, 148, 70], [168, 50, 168]] };
/// 懸浮·夕陽：紅 → 橘 → 金黃。
pub const GRAD_SUNSET: Gradient = Gradient { stops: [[222, 50, 88], [244, 128, 48], [250, 198, 58]] };
/// 懸浮·糖粉：紫 → 粉 → 洋紅。
pub const GRAD_PINK: Gradient = Gradient { stops: [[162, 62, 208], [230, 112, 200], [240, 44, 140]] };
/// 懸浮·藍紫：藍 → 藍紫 → 洋紅。
pub const GRAD_VIOLET: Gradient = Gradient { stops: [[70, 160, 222], [94, 74, 208], [204, 74, 152]] };
/// 懸浮·碧野：藍 → 綠 → 黃。
pub const GRAD_MEADOW: Gradient = Gradient { stops: [[64, 166, 226], [76, 196, 136], [212, 210, 74]] };

/// 某個皮膚的懸浮漸層；不是漸層皮膚時回 None。
pub fn gradient(skin: crate::model::Skin) -> Option<Gradient> {
    use crate::model::Skin;
    Some(match skin {
        Skin::GradAurora => GRAD_AURORA,
        Skin::GradAbyss => GRAD_ABYSS,
        Skin::GradNeon => GRAD_NEON,
        Skin::GradSunset => GRAD_SUNSET,
        Skin::GradPink => GRAD_PINK,
        Skin::GradViolet => GRAD_VIOLET,
        Skin::GradMeadow => GRAD_MEADOW,
        _ => return None,
    })
}

/// 某個懸浮漸層套用使用者亮度後的色停；非漸層皮膚回 None。
pub fn gradient_with_brightness(skin: crate::model::Skin, percent: u32) -> Option<Gradient> {
    gradient(skin).map(|gradient| gradient.dimmed(percent))
}

/// 單色圖標紋理（白色圖形 + 透明度，如 AI 廠商標識）：和文字一樣參與換色。
/// 其餘紋理（專輯封面、應用圖標、檔案預覽）保持原樣。
fn monochrome() -> &'static std::sync::Mutex<std::collections::HashSet<egui::TextureId>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<egui::TextureId>>> = std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

/// 登記一張單色圖標紋理。
pub fn mark_monochrome(id: egui::TextureId) {
    monochrome().lock().unwrap_or_else(|e| e.into_inner()).insert(id);
}

/// 彩色標識不參與皮膚換色，同時清除紋理編號複用時的舊登記。
pub fn mark_colored(id:egui::TextureId){
    monochrome().lock().unwrap_or_else(|e|e.into_inner()).remove(&id);
}

fn is_monochrome(id: egui::TextureId) -> bool {
    monochrome().lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
}

/// 鬼島自己的主題藍（按鈕、進度、飲水等）。只有這幾種藍會換成皮膚的主題色；
/// 使用者為 AI 帳號等選的品牌色一律保留色相。
fn theme_blue(c: [f32; 3]) -> Option<bool> {
    let near = |t: eframe::egui::Color32| {
        let d = |a: f32, b: u8| (a * 255.0 - b as f32).abs();
        d(c[0], t.r()) <= 10.0 && d(c[1], t.g()) <= 10.0 && d(c[2], t.b()) <= 10.0
    };
    use eframe::egui::Color32 as C;
    // 界面裡實際用到的藍：按鈕、選中態、鏈接、進度、飲水；不含 AI 帳號可選的品牌藍。
    const BRIGHT: [C; 8] = [crate::theme::BLUE, crate::theme::CYAN, C::from_rgb(82, 162, 255), C::from_rgb(10, 132, 255), C::from_rgb(70, 150, 255), C::from_rgb(64, 156, 255), C::from_rgb(86, 204, 242), C::from_rgb(77, 192, 242)];
    const DEEP: [C; 4] = [crate::theme::BLUE_DEEP, crate::theme::WATER_TRACK, C::from_rgb(45, 105, 165), C::from_rgb(28, 65, 100)];
    if BRIGHT.iter().any(|t| near(*t)) {
        Some(true)
    } else if DEEP.iter().any(|t| near(*t)) {
        Some(false)
    } else {
        None
    }
}

pub(crate) fn light_paper(p: &Palette) -> bool {
    luma([p.paper[0] as f32 / 255.0, p.paper[1] as f32 / 255.0, p.paper[2] as f32 / 255.0]) > 0.5
}

fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    crate::glass::contrast(a, b)
}

fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

pub(crate) fn keep_glass_chrome(color: Color32, palette: &Palette) -> Color32 {
    if palette.glass_chrome { color } else { map_color(color, palette) }
}

/// 映射單個顏色（Color32 為預乘 alpha）。
pub fn map_color(color: Color32, p: &Palette) -> Color32 {
    let a = color.a();
    if a == 0 {
        return color;
    }
    // egui 的淡入淡出（gamma_multiply）直接在 sRGB 數值上乘透明度，
    // 所以這裡也在 sRGB 空間裡還原/預乘，半透明的白字才會被識別為「白」。
    let af = a as f32 / 255.0;
    let c = [color.r() as f32 / 255.0 / af, color.g() as f32 / 255.0 / af, color.b() as f32 / 255.0 / af].map(|v| v.min(1.0));
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let f = |v: [u8; 3]| [v[0] as f32 / 255.0, v[1] as f32 / 255.0, v[2] as f32 / 255.0];
    let (out, alpha) = if max - min < 0.16 || max < 0.14 {
        // 中性色：亮度對調
        let t = luma(c).clamp(0.0, 1.0);
        let t = if t > 0.3 { t.powf(p.lift) } else { t * p.chip };
        let (paper, ink) = (f(p.paper), f(p.ink));
        let mixed = [paper[0] + (ink[0] - paper[0]) * t, paper[1] + (ink[1] - paper[1]) * t, paper[2] + (ink[2] - paper[2]) * t];
        let alpha = if t < 0.3 { a as f32 * p.dark_alpha } else { a as f32 };
        (mixed, alpha)
    } else {
        match (p.accent, theme_blue(c)) {
            (Some(accent), Some(bright)) => {
                // 主題藍換成皮膚主題色；深藍底色映射成淺色的主題色背景
                let acc = f(accent);
                if !bright {
                    let paper = f(p.paper);
                    ([paper[0] + (acc[0] - paper[0]) * 0.28, paper[1] + (acc[1] - paper[1]) * 0.28, paper[2] + (acc[2] - paper[2]) * 0.28], a as f32)
                } else {
                    (acc, a as f32)
                }
            }
            _ if light_paper(p) && max < 0.5 => {
                // 深色的彩色底塊（選中態按鈕、強調卡片）：在淺底上改為「紙色 + 淡淡的色相」，
                // 上面換成墨色的文字才看得清。
                let hue = [c[0] / max, c[1] / max, c[2] / max];
                let paper = f(p.paper);
                let k = 0.24;
                ([paper[0] + (hue[0] - paper[0]) * k, paper[1] + (hue[1] - paper[1]) * k, paper[2] + (hue[2] - paper[2]) * k], a as f32)
            }
            _ => {
                // 其它彩色（文字、圖標、進度）：淺底上逐步加深，直到對比度至少 3:1。
                let mut out = c;
                let mut alpha = a as f32;
                if light_paper(p) {
                    // 按「疊在紙色上的實際效果」計算對比度，半透明的彩色字也要可讀。
                    let paper = f(p.paper);
                    let seen = |c: [f32; 3], alpha: f32| {
                        let t = alpha / 255.0;
                        [paper[0] + (c[0] - paper[0]) * t, paper[1] + (c[1] - paper[1]) * t, paper[2] + (c[2] - paper[2]) * t]
                    };
                    let mut k = 1.0;
                    while k > 0.45 && contrast(seen(out, alpha), paper) < 3.0 {
                        k -= 0.05;
                        out = [c[0] * k, c[1] * k, c[2] * k];
                    }
                    // 只有原本就比較實（不是淡淡的裝飾色）的半透明彩色才補足不透明度。
                    if a >= 110 {
                        while alpha < 255.0 && contrast(seen(out, alpha), paper) < 3.0 {
                            alpha = (alpha * 1.15).min(255.0);
                        }
                    }
                } else if max > 0.6 {
                    out = [c[0] * p.darken, c[1] * p.darken, c[2] * p.darken];
                }
                (out, alpha)
            }
        }
    };
    let alpha = alpha.round().clamp(0.0, 255.0);
    let to = |v: f32| (v.clamp(0.0, 1.0) * alpha).round() as u8;
    Color32::from_rgba_premultiplied(to(out[0]), to(out[1]), to(out[2]), alpha as u8)
}

/// 遞歸地給一個圖形換色。
///
/// 直接改寫圖形裡**已經生效**的顏色（包括文字每個字形的頂點色），所以淡入淡出
/// 乘進去的透明度、一段文字裡的多種顏色都會原樣保留。
pub fn recolor(shape: &mut Shape, p: &Palette) {
    recolor_with(shape, p, map_color)
}

/// 同 `recolor`，但用指定的換色函數。
fn recolor_with(shape: &mut Shape, p: &Palette, tone: Tone) {
    let palette = *p;
    let adjust = move |c: &mut Color32| {
        if *c != Color32::PLACEHOLDER {
            *c = tone(*c, &palette);
        }
    };
    match shape {
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|s| recolor_with(s, p, tone)),
        // 帶紋理的網格是圖片（專輯封面、圖標），保持原樣；單色圖標照常換色。
        Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() && !is_monochrome(mesh.texture_id) => {}
        // 帶紋理的矩形同理，只換描邊。
        Shape::Rect(s) if s.brush.as_ref().is_some_and(|b| !is_monochrome(b.fill_texture_id)) => adjust(&mut s.stroke.color),
        Shape::Callback(_) => {}
        _ => adjust_colors(shape, adjust),
    }
}

/// 實心彩色底塊（按鈕、開關、日期圓點）的範圍；落在上面的白字與白色圖標保持白色。
fn colored_fill(shape: &Shape) -> Option<egui::Rect> {
    let (color, rect) = match shape {
        Shape::Rect(r) if r.brush.is_none() => (r.fill, r.rect),
        Shape::Circle(c) => (c.fill, egui::Rect::from_center_size(c.center, egui::Vec2::splat(c.radius * 2.0))),
        Shape::Path(p) if p.closed => (p.fill, shape.visual_bounding_rect()),
        Shape::Mesh(m) if m.texture_id == egui::TextureId::default() && !m.vertices.is_empty() => (m.vertices[0].color, m.calc_bounds()),
        _ => return None,
    };
    let a = color.a();
    if a < 180 { return None; }
    let af = a as f32 / 255.0;
    let c = [color.r() as f32 / 255.0 / af, color.g() as f32 / 255.0 / af, color.b() as f32 / 255.0 / af];
    let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    (max - min > 0.3 && max > 0.45 && rect.is_positive()).then_some(rect)
}

/// 圖形的主要顏色是否為淺色中性色（白字、白色圖標）。
fn light_neutral(shape: &Shape) -> bool {
    let color = match shape {
        Shape::Text(t) => t.galley.rows.iter().flat_map(|r| r.visuals.mesh.vertices.first()).next().map(|v| v.color).unwrap_or(t.fallback_color),
        Shape::Circle(c) => if c.fill.a() > 0 { c.fill } else { c.stroke.color },
        Shape::Path(p) => if p.fill.a() > 0 { p.fill } else if let ColorMode::Solid(c) = p.stroke.color { c } else { return false },
        Shape::Rect(r) => r.fill,
        Shape::LineSegment { stroke, .. } => stroke.color,
        Shape::Mesh(m) if m.texture_id == egui::TextureId::default() => match m.vertices.first() { Some(v) => v.color, None => return false },
        _ => return false,
    };
    let a = color.a();
    if a < 90 { return false; }
    let af = a as f32 / 255.0;
    let c = [color.r() as f32 / 255.0 / af, color.g() as f32 / 255.0 / af, color.b() as f32 / 255.0 / af];
    let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    max - min < 0.12 && luma(c) > 0.8
}

/// 換色函數：輸入按深色主題畫的顏色，輸出該皮膚下的顏色。
pub type Tone = fn(Color32, &Palette) -> Color32;

/// 本幀登記過自帶配色的圖形區段：(圖層, 起, 止, 換色函數)，附帶登記時的幀號，跨幀自動作廢。
#[derive(Clone, Default)]
struct Toned { pass: u64, spans: Vec<(egui::LayerId, usize, usize, Tone)> }

fn toned_id() -> egui::Id { egui::Id::new("skin-paint-toned") }

/// 把 `from` 起到當前為止畫在 `layer` 上的圖形登記為自帶配色：換膚時改用 `tone`，
/// 不走通用的「彩色逐步加深」。用於天氣圖標這類本身就有淺色版配色的插畫式圖形。
pub fn tone_since(ctx: &egui::Context, layer: egui::LayerId, from: usize, tone: Tone) {
    let to = shape_count(ctx, layer);
    if to <= from { return; }
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Toned>(toned_id());
        if list.pass != pass { list.pass = pass; list.spans.clear(); }
        list.spans.push((layer, from, to, tone));
    });
}

fn toned_spans(ctx: &egui::Context, layer: egui::LayerId) -> Vec<(usize, usize, Tone)> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Toned>(toned_id()))
        .filter(|list| list.pass == pass)
        .map(|list| list.spans.iter().filter(|s| s.0 == layer).map(|s| (s.1, s.2, s.3)).collect())
        .unwrap_or_default()
}

/// 給某個圖層中 `ranges` 範圍內的圖形換色。
///
/// 先找出這些範圍裡的實心彩色底塊；之後畫在它們上面的白字、白色圖標保持白色
/// （「儲存」按鈕、播放鍵裡的三角、開關的滑塊），其餘照常換色。
pub fn recolor_layer(ctx: &egui::Context, layer: egui::LayerId, ranges: &[(usize, usize)], p: &Palette) {
    let toned = toned_spans(ctx, layer);
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx().0;
        let mut fills: Vec<(usize, egui::Rect)> = Vec::new();
        if light_paper(p) {
            for (i, entry) in list.all_entries().enumerate() {
                if ranges.iter().any(|&(from, to)| i >= from && i < to.min(end)) {
                    if let Some(rect) = colored_fill(&entry.shape) { fills.push((i, rect)); }
                }
            }
        }
        for &(from, to) in ranges {
            for i in from..to.min(end) {
                if let Some(&(_, _, tone)) = toned.iter().rev().find(|&&(a, b, _)| i >= a && i < b) {
                    list.mutate_shape(egui::layers::ShapeIdx(i), |s| recolor_with(&mut s.shape, p, tone));
                    continue;
                }
                list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                    if !fills.is_empty() && light_neutral(&s.shape) {
                        let center = s.shape.visual_bounding_rect().center();
                        if fills.iter().any(|&(at, rect)| at < i && rect.contains(center)) { return; }
                    }
                    recolor(&mut s.shape, p)
                });
            }
        }
    });
}

/// 當前圖層已有的圖形數量，用來標記換色範圍。
pub fn shape_count(ctx: &egui::Context, layer: egui::LayerId) -> usize {
    ctx.graphics_mut(|g| g.entry(layer).next_idx().0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutrals_swap_lightness_and_keep_alpha() {
        assert_eq!(map_color(Color32::WHITE, &CREAM), Color32::from_rgb(46, 32, 22));
        assert_eq!(map_color(Color32::BLACK, &CREAM), Color32::from_rgb(255, 243, 228));
        let faint = map_color(Color32::from_white_alpha(40), &CREAM);
        assert_eq!(faint.a(), 40, "半透明高光保留透明度");
        assert!(faint.r() <= 8, "半透明的白仍按白處理：{faint:?}");
        let gray = map_color(Color32::from_rgb(142, 142, 153), &CREAM).to_srgba_unmultiplied();
        assert!(gray[0] > 46 && gray[0] < 255, "灰階落在紙色與墨色之間");
        assert_eq!(map_color(Color32::TRANSPARENT, &CREAM), Color32::TRANSPARENT);
        // 毛玻璃淺色：深色卡片帶上通透感，文字仍不透明
        assert!(map_color(Color32::from_rgb(22, 22, 24), &GLASS_LIGHT).a() < 230);
        assert_eq!(map_color(Color32::WHITE, &GLASS_LIGHT).a(), 255);
    }

    #[test]
    fn blue_accents_take_the_skin_color_and_other_hues_darken() {
        let blue = map_color(Color32::from_rgb(62, 172, 248), &CREAM);
        assert_eq!(blue, Color32::from_rgb(240, 138, 36), "強調藍換成奶油主題的橙色");
        let deep = map_color(Color32::from_rgb(15, 38, 64), &CREAM).to_srgba_unmultiplied();
        assert!(deep[0] > 200, "深藍底色變成淺橙底：{deep:?}");
        let brand = map_color(Color32::from_rgb(40, 126, 255), &CREAM).to_srgba_unmultiplied();
        assert!(brand[2] > brand[0], "使用者選的品牌藍不能被換成橙色：{brand:?}");
        let red = map_color(Color32::from_rgb(242, 48, 70), &CREAM).to_srgba_unmultiplied();
        assert!(red[0] > red[1] && red[0] > 150, "紅色保留色相：{red:?}");
        let f = |c: [u8; 4]| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0];
        let paper = [255.0 / 255.0, 243.0 / 255.0, 228.0 / 255.0];
        for bright in [Color32::from_rgb(253, 104, 92), Color32::from_rgb(255, 196, 61), Color32::from_rgb(118, 196, 151), Color32::from_rgb(48, 209, 88)] {
            let m = map_color(bright, &CREAM).to_srgba_unmultiplied();
            assert!(crate::glass::contrast(f(m), paper) >= 2.95, "淺亮彩色在淺底上要加深到可讀：{bright:?} -> {m:?}");
        }
        let save = map_color(Color32::from_rgb(82, 162, 255), &CREAM);
        assert_eq!(save, Color32::from_rgb(240, 138, 36), "介面按鈕藍跟隨奶油主題色");
        let faded_red = map_color(Color32::from_rgb(253, 104, 92).gamma_multiply(0.6), &CREAM).to_srgba_unmultiplied();
        let fr = [faded_red[0] as f32 / 255.0, faded_red[1] as f32 / 255.0, faded_red[2] as f32 / 255.0];
        let seen = [paper[0] + (fr[0] - paper[0]) * faded_red[3] as f32 / 255.0, paper[1] + (fr[1] - paper[1]) * faded_red[3] as f32 / 255.0, paper[2] + (fr[2] - paper[2]) * faded_red[3] as f32 / 255.0];
        assert!(crate::glass::contrast(seen, paper) >= 2.9, "半透明的彩色字也要可讀：{faded_red:?}");
        // 深色彩色底塊（選中態）變成淺色淡彩，墨色文字壓在上面清晰可讀
        let chip = map_color(Color32::from_rgb(30, 58, 110), &GLASS_LIGHT).to_srgba_unmultiplied();
        assert!(chip[0] > 180 && chip[2] > chip[0], "深色選取底塊變為淺淡藍：{chip:?}");
        let ink = [22.0 / 255.0, 22.0 / 255.0, 26.0 / 255.0];
        assert!(crate::glass::contrast(f(chip), ink) >= 7.0);
    }

    #[test]
    fn gradient_brightness_dims_the_stops_without_touching_the_hue() {
        let original = GRAD_PINK;
        assert_eq!(original.dimmed(100), original, "100% 保持原始色停");
        let dim = original.dimmed(60);
        for (before, after) in original.stops.iter().zip(dim.stops.iter()) {
            for channel in 0..3 {
                assert!(after[channel] <= before[channel], "只會變暗：{before:?} -> {after:?}");
            }
        }
        assert!(dim.mid().r() < original.mid().r(), "中段色也一起變暗");
        assert_eq!(gradient_with_brightness(crate::model::Skin::GradPink, 80), Some(original.dimmed(80)));
        assert!(gradient_with_brightness(crate::model::Skin::Classic, 80).is_none());
    }

    #[test]
    fn dark_glass_brightens_gray_text_and_keeps_white_and_accents() {
        assert_eq!(map_color(Color32::WHITE, &GLASS_DARK), Color32::WHITE);
        let gray = map_color(Color32::from_rgb(142, 142, 153), &GLASS_DARK).to_srgba_unmultiplied();
        assert!(gray[0] > 165, "灰色文字提亮：{gray:?}");
        assert_eq!(map_color(Color32::from_rgb(62, 172, 248), &GLASS_DARK), Color32::from_rgb(62, 172, 248), "強調色不變");
        assert!(map_color(Color32::from_rgb(22, 22, 24), &GLASS_DARK).a() < 160, "卡片底帶通透感");
    }

    #[test]
    fn fading_text_keeps_its_fade_after_recoloring() {
        // 切頁時舊頁面的文字按透明度淡出；換色後必須仍是半透明，不能和新頁面疊在一起。
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let mut faded = painter.clone();
            faded.multiply_opacity(0.25);
            faded.text(egui::Pos2::ZERO, egui::Align2::LEFT_TOP, "淡出", egui::FontId::proportional(14.0), Color32::WHITE);
            recolor_layer(ctx, egui::LayerId::background(), &[(0, 1)], &CREAM);
            let shapes: Vec<_> = ctx.graphics_mut(|g| g.entry(egui::LayerId::background()).all_entries().cloned().collect());
            let Shape::Text(t) = &shapes[0].shape else { panic!() };
            let color = t.galley.rows.iter().flat_map(|r| r.visuals.mesh.vertices.iter()).next().unwrap().color;
            assert_eq!(color.a(), 64, "淡出透明度要保留：{color:?}");
            assert!(color.r() <= 13, "淡出的白字換成同樣淡出的墨色：{color:?}");
            assert!(t.override_text_color.is_none(), "不能用統一顏色覆蓋整段文字");
        });
    }

    #[test]
    fn monochrome_icons_follow_the_text_color() {
        let id = egui::TextureId::User(4242);
        mark_monochrome(id);
        let mut shape = Shape::image(id, egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(10.0)), egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
        recolor(&mut shape, &CREAM);
        let tint = match &shape { Shape::Rect(r) => r.fill, Shape::Mesh(m) => m.vertices[0].color, other => panic!("{other:?}") };
        assert_eq!(tint, Color32::from_rgb(46, 32, 22), "白色標識在淺底上變成墨色");
    }

    #[test]
    fn white_marks_on_colored_buttons_stay_white() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let layer = egui::LayerId::background();
            let painter = ctx.layer_painter(layer);
            painter.rect_filled(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(60.0, 24.0)), 12.0, Color32::from_rgb(82, 162, 255));
            painter.text(egui::pos2(30.0, 12.0), egui::Align2::CENTER_CENTER, "儲存", egui::FontId::proportional(12.0), Color32::WHITE);
            painter.text(egui::pos2(120.0, 12.0), egui::Align2::CENTER_CENTER, "取消", egui::FontId::proportional(12.0), Color32::WHITE);
            recolor_layer(ctx, layer, &[(0, 3)], &CREAM);
            let shapes: Vec<_> = ctx.graphics_mut(|g| g.entry(layer).all_entries().cloned().collect());
            let first = |s: &Shape| match s { Shape::Text(t) => t.galley.rows.iter().flat_map(|r| r.visuals.mesh.vertices.first()).next().unwrap().color, _ => panic!() };
            assert_eq!(first(&shapes[1].shape), Color32::WHITE, "彩色按鈕上的白字保持白色");
            assert_eq!(first(&shapes[2].shape), Color32::from_rgb(46, 32, 22), "普通白字換成墨色");
            let Shape::Rect(r) = &shapes[0].shape else { panic!() };
            assert_eq!(r.fill, Color32::from_rgb(240, 138, 36), "按鈕本身換成主題色");
        });
    }

    #[test]
    fn textured_meshes_are_left_alone() {
        let mut image = egui::Mesh::with_texture(egui::TextureId::User(7));
        image.vertices.push(eframe::epaint::Vertex { pos: egui::Pos2::ZERO, uv: egui::Pos2::ZERO, color: Color32::WHITE });
        let mut shape = Shape::mesh(image);
        recolor(&mut shape, &CREAM);
        let Shape::Mesh(mesh) = shape else { unreachable!() };
        assert_eq!(mesh.vertices[0].color, Color32::WHITE);
    }
}

