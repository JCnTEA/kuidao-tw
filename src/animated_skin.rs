use crate::model::{Dock, Skin};
use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Vec2};

pub(crate) const BASE: Color32 = Color32::from_rgb(16, 17, 22);
const PERIOD: f64 = 3.6;

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    notch: Option<(Dock, f32, f32)>,
    skin: Skin,
    time: f64,
    brightness: f32,
    feather: f32,
    countdown: Option<u32>,
) {
    let radius = radius.min(rect.width().min(rect.height()) * 0.5);
    match skin {
        Skin::StarRain => draw_rain(painter, rect, radius, time, brightness),
        Skin::DeepSea => {
            let phase = (time.rem_euclid(10.0) / 10.0) as f32 * std::f32::consts::TAU;
            shade_body(painter, rect, radius, notch, feather, &|x, y| {
                sea_haze(x, y, phase, brightness)
            });
            draw_bubbles(painter, rect, radius, phase, brightness);
        }
        Skin::Snow | Skin::Rain => crate::weather_skin::draw(painter, rect, radius, notch, skin, time, brightness, feather),
        Skin::Autumn => draw_autumn(painter, rect, radius, notch, feather, time, brightness),
        Skin::Summer => draw_summer(painter, rect, radius, notch, feather, time, brightness),
        Skin::NewYear => draw_new_year(painter, rect, radius, notch, feather, time, brightness, countdown),
        _ => {}
    }
}

/// 秋風：暖橙底、楓葉隨風斜落。葉片位置按島體座標算，切頁變高時只是多露出一些。
fn draw_autumn(painter: &egui::Painter, rect: Rect, radius: f32, notch: Option<(Dock, f32, f32)>, feather: f32, time: f64, brightness: f32) {
    shade_body(painter, rect, radius, notch, feather, &|_x, y| {
        let top = [92.0, 46.0, 24.0];
        let bottom = [34.0, 16.0, 12.0];
        let t = y.clamp(0.0, 1.0);
        let ch = |i: usize| (top[i] + (bottom[i] - top[i]) * t).clamp(0.0, 255.0) as u8;
        let (r, g, b) = (ch(0), ch(1), ch(2));
        let tint = |v: u8| (v as f32 * (0.6 + 0.4 * brightness)).clamp(0.0, 255.0) as u8;
        Color32::from_rgb(tint(r), tint(g), tint(b))
    });
    let painter = painter.with_clip_rect(rect);
    const LEAVES: [[u8; 3]; 4] = [[214, 118, 58], [176, 72, 44], [234, 172, 74], [150, 96, 52]];
    for i in 0..18u32 {
        let seed = i.wrapping_mul(0x9E37_79B9);
        let lane = noise(seed) as f64;
        let speed = 11.0 + noise(seed.wrapping_add(3)) as f64 * 15.0;
        let phase = noise(seed.wrapping_add(11)) as f64;
        let fall = (time * speed / (rect.height().max(1.0) as f64) + phase).fract() as f32;
        let sway = ((time * 0.8 + phase * 7.0).sin() as f32) * 0.05;
        let x = (lane as f32 + sway).rem_euclid(1.0);
        let center = rect.min + vec2(x * rect.width(), fall * rect.height());
        let spin = (time * 1.6 + phase * std::f64::consts::TAU).sin() as f32;
        let half = vec2(3.4 * (0.7 + 0.3 * spin.abs()), 2.0);
        let ang = (time * 1.1 + phase * 6.0) as f32;
        let (sn, cs) = (ang.sin(), ang.cos());
        let corner = |sx: f32, sy: f32| center + vec2(sx * cs - sy * sn, sx * sn + sy * cs);
        let fade = 0.55 + 0.45 * brightness;
        let color = {
            let [r, g, b] = LEAVES[i as usize % LEAVES.len()];
            Color32::from_rgba_unmultiplied(r, g, b, (fade * 235.0) as u8)
        };
        painter.add(egui::Shape::convex_polygon(
            vec![corner(half.x, 0.0), corner(0.0, half.y), corner(-half.x, 0.0), corner(0.0, -half.y)],
            color,
            egui::Stroke::NONE,
        ));
    }
    // 落葉在島下沿堆成一層，邊緣起伏、比落雪矮一點，免得蓋到頁碼點。
    crate::weather_skin::settled_leaves(&painter, rect, radius, notch.map(|(dock, ..)| dock), time, brightness);
}

/// 夏日：暖金與嫩綠底色，微風托起青綠小葉與柔光光斑緩緩飄動，清爽明亮。
fn draw_summer(painter: &egui::Painter, rect: Rect, radius: f32, notch: Option<(Dock, f32, f32)>, feather: f32, time: f64, brightness: f32) {
    shade_body(painter, rect, radius, notch, feather, &|_x, y| {
        let top = [34.0, 92.0, 78.0];
        let bottom = [196.0, 166.0, 86.0];
        let t = y.clamp(0.0, 1.0);
        let ch = |i: usize| (top[i] + (bottom[i] - top[i]) * t) as u8;
        let tint = |v: u8| (v as f32 * (0.6 + 0.4 * brightness)).clamp(0.0, 255.0) as u8;
        Color32::from_rgb(tint(ch(0)), tint(ch(1)), tint(ch(2)))
    });
    let painter = painter.with_clip_rect(rect);

    // 柔光光斑：緩慢上下浮動，暖白與嫩黃交錯。
    for i in 0..10u32 {
        let seed = i.wrapping_mul(0x9E37_79B9);
        let phase = noise(seed) as f64;
        let drift = (time * 0.25 + phase * 6.28).sin() as f32;
        let x = rect.left() + rect.width() * (0.12 + 0.76 * noise(seed.wrapping_add(1)));
        let y = rect.top() + rect.height() * (0.30 + 0.40 * noise(seed.wrapping_add(2))) + drift * 3.0;
        let glow = (0.5 + 0.5 * (time * 1.1 + phase * 6.28).sin()) as f32;
        let a: f32 = 0.16 + 0.20 * glow;
        let cover = halo_coverage(rect, radius, pos2(x, y), 4.0);
        if cover > 0.02 {
            painter.circle_filled(pos2(x, y), 1.6 + 1.2 * glow, Color32::from_rgba_unmultiplied(255, 236, 176, (a * cover * 255.0f32) as u8));
        }
    }

    // 青綠小葉：微風斜向緩飄，輪廓跟時間輕微打轉。
    const LEAVES: [[u8; 3]; 3] = [[120, 196, 120], [168, 214, 120], [90, 176, 110]];
    for i in 0..12u32 {
        let seed = i.wrapping_mul(0x85EB_CA6B).wrapping_add(41);
        let lane = noise(seed) as f64;
        let speed = 9.0 + noise(seed.wrapping_add(3)) as f64 * 10.0;
        let phase = noise(seed.wrapping_add(11)) as f64;
        let fall = (time * speed / rect.height().max(1.0) as f64 + phase).fract() as f32;
        let sway = ((time * 0.7 + phase * 7.0).sin() as f32) * 0.06;
        let x = (lane as f32 + sway).rem_euclid(1.0);
        let center = rect.min + vec2(x * rect.width(), fall * rect.height());
        let spin = (time * 1.4 + phase * std::f64::consts::TAU).sin() as f32;
        let half = vec2(3.2 * (0.7 + 0.3 * spin.abs()), 1.8);
        let ang = (time * 0.9 + phase * 6.0) as f32;
        let (sn, cs) = (ang.sin(), ang.cos());
        let corner = |sx: f32, sy: f32| center + vec2(sx * cs - sy * sn, sx * sn + sy * cs);
        let fade = 0.55 + 0.45 * brightness;
        let [r, g, bl] = LEAVES[i as usize % LEAVES.len()];
        painter.add(egui::Shape::convex_polygon(
            vec![corner(half.x, 0.0), corner(0.0, half.y), corner(-half.x, 0.0), corner(0.0, -half.y)],
            Color32::from_rgba_unmultiplied(r, g, bl, (fade * 220.0) as u8),
            egui::Stroke::NONE,
        ));
    }
}

/// 跨年煙火：夜色漸層底、星星微光，一輪內多發錯開綻放，球狀／環狀／雙環／垂柳／星芒交替。
const NY_LOOP: f64 = 5.0;
const NY_LIFE: f32 = 1.9;
const NY_COLORS: [[u8; 3]; 8] = [
    [255, 206, 110], // 金
    [255, 128, 150], // 粉
    [128, 216, 230], // 青
    [190, 150, 255], // 紫
    [255, 150, 120], // 橘紅
    [150, 230, 170], // 綠
    [226, 234, 255], // 冰白
    [255, 180, 220], // 玫紅
];

/// 煙火樣式：牡丹球狀。
const NY_PEONY: u8 = 0;
/// 煙火樣式：單環。
const NY_RING: u8 = 1;
/// 煙火樣式：垂柳下墜。
const NY_WILLOW: u8 = 2;
/// 煙火樣式：雙環。
const NY_DOUBLE: u8 = 3;
/// 煙火樣式：星芒放射。
const NY_STAR: u8 = 4;

/// 一輪內的發排程：(水平位置, 垂直位置, 樣式, 色彩索引, 延遲秒)。
const NY_SHELLS: [(f32, f32, u8, u8, f32); 8] = [
    (0.60, 0.34, NY_PEONY, 0, 0.0),
    (0.78, 0.20, NY_RING, 1, 0.6),
    (0.90, 0.36, NY_WILLOW, 2, 1.2),
    (0.66, 0.46, NY_DOUBLE, 3, 1.9),
    (0.85, 0.30, NY_PEONY, 4, 2.6),
    (0.57, 0.24, NY_STAR, 5, 3.2),
    (0.93, 0.22, NY_RING, 6, 3.8),
    (0.75, 0.48, NY_WILLOW, 7, 4.3),
];

fn draw_new_year(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    notch: Option<(Dock, f32, f32)>,
    feather: f32,
    time: f64,
    brightness: f32,
    countdown: Option<u32>,
) {
    shade_body(painter, rect, radius, notch, feather, &|_x, y| {
        let top = [14.0, 17.0, 36.0];
        let bottom = [6.0, 8.0, 15.0];
        let t = y.clamp(0.0, 1.0);
        let ch = |i: usize| (top[i] + (bottom[i] - top[i]) * t) as u8;
        Color32::from_rgb(ch(0), ch(1), ch(2))
    });

    // 星星微光，各自以不同節奏閃爍。
    let stars = (rect.width() / 9.0).round().clamp(4.0, 18.0) as u32;
    for i in 0..stars {
        let seed = i * 11 + 701;
        let x = rect.left() + rect.width() * noise(seed);
        let y = rect.top() + rect.height() * noise(seed + 1);
        let phase = f64::from(noise(seed + 2)) * 6.28;
        let tw = 0.35 + 0.65 * (0.5 + 0.5 * (time * 1.7 + phase).sin());
        let alpha = 0.5 * tw as f32 * brightness * halo_coverage(rect, radius, pos2(x, y), 1.0);
        if alpha > 0.02 {
            painter.circle_filled(
                pos2(x, y),
                0.7,
                Color32::from_rgba_unmultiplied(226, 234, 255, (alpha * 255.0) as u8),
            );
        }
    }

    // 多發煙火錯開在島體上空右側綻放，樣式與色彩交替，彼此疊出熱鬧的夜空。
    let reach = (rect.height() * 0.55).clamp(10.0, 30.0);
    for (b, &(cx, cy, kind, color, off)) in NY_SHELLS.iter().enumerate() {
        let age = (time - off as f64).rem_euclid(NY_LOOP);
        if age > NY_LIFE as f64 {
            continue;
        }
        let age_f = age as f32 / NY_LIFE;
        let center = pos2(rect.left() + rect.width() * cx, rect.top() + rect.height() * cy);
        let [r, g, bl] = NY_COLORS[(color as usize) % NY_COLORS.len()];
        ny_burst(painter, rect, radius, center, reach, age_f, kind, [r, g, bl], brightness, b as u32);
    }

    // 倒數計時：右側金色 MM:SS，墊一層暗色襯底讓數字更突顯；僅跨年倒數窗口顯示。
    if let Some(secs) = countdown {
        let label = format!("{:02}:{:02}", secs / 60, secs % 60);
        let size = (rect.height() * 0.5).clamp(9.0, 14.0);
        let alpha = brightness.clamp(0.0, 1.0);
        let galley = painter.layout(label.clone(), egui::FontId::proportional(size), Color32::WHITE, f32::INFINITY);
        let text_pos = pos2(rect.right() - 10.0, rect.center().y);
        let pad = 4.0;
        let bg_rect = Rect::from_min_max(
            pos2(text_pos.x - galley.size().x - pad, text_pos.y - galley.size().y * 0.5 - pad),
            pos2(text_pos.x + pad, text_pos.y + galley.size().y * 0.5 + pad),
        );
        painter.rect_filled(bg_rect, 6.0, Color32::from_rgba_unmultiplied(0, 0, 0, (90.0 * alpha) as u8));
        painter.text(
            text_pos,
            egui::Align2::RIGHT_CENTER,
            label,
            egui::FontId::proportional(size),
            Color32::from_rgba_unmultiplied(255, 206, 110, (235.0 * alpha) as u8),
        );
    }
}

/// 跨年年份數字：倒數段固定 2026；慶祝段整串在 1 秒內由 2026 淡入升起換成 2027。
/// 兩串都以同一中心置中對齊，不拆末位個別排版，避免數字錯位。
/// `celebration`=false 顯示 2026；true 時依 `roll_age` 滾動到 2027。
pub(crate) fn draw_ny_year(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    celebration: bool,
    roll_age: f32,
    brightness: f32,
) {
    const ROLL: f32 = 1.0;
    let alpha = brightness.clamp(0.0, 1.0);
    let roll = if celebration { (roll_age / ROLL).clamp(0.0, 1.0) } else { 0.0 };
    let font = egui::FontId::proportional(size);
    let from = "2026";
    let to = "2027";
    let h = painter.layout(from.to_string(), font.clone(), Color32::WHITE, f32::INFINITY).size().y;
    let rise = roll * h * 0.18;
    let color_for = |a: f32| Color32::from_rgba_unmultiplied(255, 210, 120, (235.0 * a * alpha) as u8);
    painter.text(
        Pos2::new(center.x, center.y - rise),
        egui::Align2::CENTER_CENTER,
        from,
        font.clone(),
        color_for(1.0 - roll),
    );
    painter.text(
        Pos2::new(center.x, center.y - rise),
        egui::Align2::CENTER_CENTER,
        to,
        font.clone(),
        color_for(roll),
    );
}

/// 單發煙火：依樣式把粒子往四面八方散開，附中心亮光、重力與淡出。
#[allow(clippy::too_many_arguments)]
fn ny_burst(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    center: Pos2,
    reach: f32,
    age_f: f32,
    kind: u8,
    [r, g, bl]: [u8; 3],
    brightness: f32,
    seed: u32,
) {
    let fade = (1.0 - age_f).powf(1.5);
    if fade < 0.02 {
        return;
    }
    let nse = |k: u32| noise(seed.wrapping_mul(31).wrapping_add(k));

    // 綻放瞬間的中心柔光。
    let glow = (1.0 - age_f).min(1.0) * 0.28 * fade;
    if glow > 0.02 {
        painter.circle_filled(
            center,
            reach * 0.34,
            Color32::from_rgba_unmultiplied(r, g, bl, (glow * 255.0) as u8),
        );
    }

    let dot = |painter: &egui::Painter, at: Pos2, scale: f32, a: f32| {
        let alpha = a * brightness * halo_coverage(rect, radius, at, 1.6);
        if alpha < 0.02 {
            return;
        }
        painter.circle_filled(at, 1.7 * scale, Color32::from_rgba_unmultiplied(r, g, bl, (40.0 * alpha) as u8));
        painter.circle_filled(at, 0.75 * scale, Color32::from_rgba_unmultiplied(r, g, bl, (215.0 * alpha) as u8));
    };

    match kind {
        NY_PEONY => {
            let n = 26;
            for j in 0..n {
                let ang = std::f32::consts::TAU * j as f32 / n as f32 + nse(j) * 0.3;
                let dir = vec2(ang.cos(), ang.sin());
                let speed = reach * (0.5 + 0.5 * nse(j + 1));
                let gravity = age_f * age_f * reach * 0.12;
                let at = center + dir * (age_f * speed) + vec2(0.0, gravity);
                dot(painter, at, 0.8 + 0.4 * nse(j + 2), fade);
            }
        }
        NY_RING => {
            let n = 18;
            for j in 0..n {
                let ang = std::f32::consts::TAU * j as f32 / n as f32 + seed as f32 * 0.35;
                let dir = vec2(ang.cos(), ang.sin());
                let at = center + dir * (age_f * reach);
                dot(painter, at, 1.0, fade);
            }
        }
        NY_DOUBLE => {
            for (n, rr) in [(18, 1.0), (14, 0.62)] {
                for j in 0..n {
                    let ang = std::f32::consts::TAU * j as f32 / n as f32;
                    let dir = vec2(ang.cos(), ang.sin());
                    let at = center + dir * (age_f * reach * rr);
                    dot(painter, at, 0.9, fade * if rr < 0.8 { 0.7 } else { 1.0 });
                }
            }
        }
        NY_WILLOW => {
            let n = 22;
            for j in 0..n {
                let ang = std::f32::consts::TAU * j as f32 / n as f32 + nse(j) * 0.4;
                let dir = vec2(ang.cos(), ang.sin());
                let speed = reach * (0.6 + 0.35 * nse(j + 1));
                let gravity = age_f * age_f * reach * 0.9;
                let at = center + dir * (age_f * speed) + vec2(0.0, gravity);
                let f2 = (1.0 - age_f).powf(1.1);
                dot(painter, at, 0.85, f2);
            }
        }
        NY_STAR => {
            let spokes = 8;
            for s in 0..spokes {
                let ang = std::f32::consts::TAU * s as f32 / spokes as f32;
                let dir = vec2(ang.cos(), ang.sin());
                for k in 1..=3 {
                    let at = center + dir * (reach * (k as f32 / 3.0) * age_f);
                    dot(painter, at, 1.0 - 0.18 * k as f32, fade);
                }
            }
        }
        _ => {}
    }
}

fn draw_rain(painter: &egui::Painter, rect: Rect, radius: f32, time: f64, brightness: f32) {
    draw_glow(painter, rect, radius, brightness);
    let count = (rect.width() / 5.5).round().clamp(6.0, 33.0) as u32;
    for index in 0..count {
        let (center, radius_px, opacity) = particle(rect, index, time);
        let halo = radius_px + 1.5;
        // 胶囊是刘海轮廓的内接范围，给光晕留出羽化空间。
        let opacity = opacity * brightness * halo_coverage(rect, radius, center, halo);
        if opacity < 0.018 {
            continue;
        }
        let [r, g, b] = if index % 3 == 2 {
            [248, 248, 255]
        } else {
            [116, 120, 219]
        };
        painter.circle_filled(
            center,
            halo,
            Color32::from_rgba_unmultiplied(r, g, b, (23.0 * opacity) as u8),
        );
        painter.circle_filled(
            center,
            radius_px,
            Color32::from_rgba_unmultiplied(r, g, b, (178.0 * opacity) as u8),
        );
    }
}

pub(crate) fn halo_coverage(rect: Rect, radius: f32, center: Pos2, halo: f32) -> f32 {
    let corner = (center - rect.center()).abs() - (rect.size() * 0.5 - Vec2::splat(radius));
    let distance = corner.max(Vec2::ZERO).length() + corner.x.max(corner.y).min(0.0) - radius;
    ((-distance - halo) * 0.7).clamp(0.0, 1.0)
}

pub(crate) fn shade_body(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    notch: Option<(Dock, f32, f32)>,
    feather: f32,
    light: &dyn Fn(f32, f32) -> Color32,
) {
    let (dock, flare, flare_h) = notch.unwrap_or((Dock::Top, 0.0, 0.5));
    let (map, frame) = crate::shape::EdgeMap::of(rect, dock);
    let mut rows = crate::shape::sections(frame, flare, flare_h, radius);
    if notch.is_none() {
        let mid = frame.center().y;
        rows.retain(|row| row.0 > mid && row.0 >= frame.bottom() - radius);
        let top = rows
            .iter()
            .rev()
            .map(|&(y, left, right)| (2.0 * mid - y, left, right))
            .collect::<Vec<_>>();
        rows.splice(..0, top);
    }
    let mut mesh = crate::shape::shade_mesh(frame, rows, feather, &|x, y| {
        let point = map.apply(pos2(x, y)) - rect.min;
        light(point.x / rect.width(), point.y / rect.height())
    });
    if dock != Dock::Top {
        for vertex in &mut mesh.vertices {
            vertex.pos = map.apply(vertex.pos);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn sea_haze(x: f32, y: f32, phase: f32, brightness: f32) -> Color32 {
    let mist = |cx: f32, cy: f32, width: f32, height: f32| {
        (1.0 - ((x - cx) / width).powi(2) - ((y - cy) / height).powi(2))
            .max(0.0)
            .powi(2)
    };
    let blue = 0.64 * mist(0.64, 0.95, 0.65, 0.73);
    let purple = 0.61 * mist(0.48 + 0.13 * (phase - 0.58).sin(), 1.10, 0.47, 0.84);
    let lilac = 0.27 * mist(0.39 + 0.10 * phase.sin(), 0.92, 0.35, 0.56);
    let channel = |base: u8, a: f32, b: f32, c: f32| {
        (f32::from(base) + brightness * (blue * a + purple * b + lilac * c)).clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        channel(16, 24.0, 75.0, 93.0),
        channel(17, 53.0, 37.0, 69.0),
        channel(22, 140.0, 143.0, 166.0),
    )
}

fn draw_bubbles(painter: &egui::Painter, rect: Rect, radius: f32, phase: f32, brightness: f32) {
    let swell = |angle: f32, sharpness: i32| (0.5 + 0.5 * (phase - angle).cos()).powi(sharpness);
    let surge = swell(2.58, 12) + 0.78 * swell(5.11, 18);
    let near = 0.13 + 0.87 * swell(-0.14, 5);
    let amount = (rect.width() / 3.6).round().clamp(12.0, 60.0) as u32;
    for i in 0..amount {
        let seed = i * 7;
        let offset = noise(seed) * std::f32::consts::TAU;
        let (sin, cos) = (offset + phase).sin_cos();
        let depth = 0.5 + 0.5 * sin;
        let x = 0.08 + 0.84 * noise(seed + 1) + (0.025 + 0.065 * noise(seed + 2)) * sin;
        let y =
            0.25 + 0.74 * noise(seed + 3) + (0.06 + 0.19 * noise(seed + 4)) * cos - 0.11 * surge;
        let center = rect.min + vec2(x * rect.width(), y * rect.height());
        let front = i % 6 == 0;
        let size = (0.39 + 0.75 * noise(seed + 5)) * (0.60 + 0.56 * depth);
        let size = if front { size * 2.2 } else { size };
        let halo = size + if front { 2.5 } else { 1.0 };
        let light = if front {
            near * 0.66
        } else {
            0.16 + 0.20 * near + 0.65 * surge
        };
        let opacity = brightness
            * light
            * (0.45 + 0.55 * noise(seed + 6))
            * halo_coverage(rect, radius, center, halo)
            * ((y - 0.18) * 4.0).clamp(0.0, 1.0);
        if opacity < 0.018 {
            continue;
        }
        painter.circle_filled(
            center,
            halo,
            Color32::from_rgba_unmultiplied(116, 88, 216, (80.0 * opacity) as u8),
        );
        painter.circle_filled(
            center,
            size,
            Color32::from_rgba_unmultiplied(207, 189, 255, (210.0 * opacity) as u8),
        );
    }
}

fn draw_glow(painter: &egui::Painter, rect: Rect, radius: f32, brightness: f32) {
    let center =
        rect.center_bottom() - vec2(0.0, (radius * 0.37).min(rect.height() * 0.23).max(1.5));
    let radii = vec2(rect.width() * 0.37, (rect.height() * 0.25).min(26.0));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(
        center,
        Color32::from_rgba_unmultiplied(69, 71, 130, (108.0 * brightness) as u8),
    );
    for step in 0..=24 {
        let angle = std::f32::consts::TAU * step as f32 / 24.0;
        let (sin, cos) = angle.sin_cos();
        let vertical = if sin < 0.0 {
            radii.y
        } else {
            rect.bottom() - center.y
        };
        mesh.colored_vertex(
            center + vec2(radii.x * cos, vertical * sin),
            Color32::TRANSPARENT,
        );
        if step > 0 {
            mesh.add_triangle(0, step, step + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn particle(rect: Rect, index: u32, time: f64) -> (Pos2, f32, f32) {
    let seed = index * 5;
    let phase = (time / PERIOD + f64::from(noise(seed))).rem_euclid(1.0) as f32;
    let height = rect.height() * (0.32 + 0.68 * noise(seed + 1));
    let x = rect.left() + rect.width() * (0.08 + 0.84 * noise(seed + 2));
    let drift = (noise(seed + 3) - 0.5) * (rect.width() * 0.07).min(10.0);
    let y = rect.top() + height * phase * (0.72 + 0.28 * phase);
    let radius = (0.37 + 0.68 * noise(seed + 4)) * (0.68 + 0.40 * phase);
    let opacity = (phase / 0.16).min(1.0) * (1.0 - phase).sqrt();
    (pos2(x + drift * phase, y), radius, opacity)
}

pub(crate) fn noise(seed: u32) -> f32 {
    let bits = seed.wrapping_add(1).wrapping_mul(0x9E37_79B9);
    let bits = (bits ^ (bits >> 16)).wrapping_mul(0x85EB_CA6B);
    (bits >> 8) as f32 / 16_777_216.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sea_light_keeps_its_color_as_it_moves() {
        let sea = sea_haze(0.6, 0.88, 0.0, 1.0);
        assert!(sea.b() > sea.r() && sea.b() > sea.g());
        assert_ne!(sea, sea_haze(0.6, 0.88, 3.0, 1.0));
        assert_eq!(sea_haze(0.5, 0.03, 0.0, 1.0), BASE);
    }

    #[test]
    fn motes_fall_in_screen_coordinates_and_fade_before_wrapping() {
        for size in [vec2(164.0, 28.0), vec2(28.0, 164.0), vec2(430.0, 184.0)] {
            let rect = Rect::from_min_size(pos2(20.0, 30.0), size);
            for index in 0..33 {
                let start = -PERIOD * f64::from(noise(index * 5));
                let (first, _, _) = particle(rect, index, start + 0.2 * PERIOD);
                let (later, _, _) = particle(rect, index, start + 0.7 * PERIOD);
                let (_, _, ending) = particle(rect, index, start + 0.9999 * PERIOD);
                let (_, _, restart) = particle(rect, index, start + PERIOD);
                assert!(later.y > first.y && rect.contains(first) && rect.contains(later));
                assert!(ending < 0.02 && restart < 0.02);
            }
        }
    }
}
