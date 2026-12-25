//! 時光島：一頁看完現在時間、逐小時天氣，以及接下來的行程與待辦。
//!
//! 版面順序固定：上面是大字時間與現在天氣，中間一條逐小時預報，下面是未來 24 小時的行程
//! 與還沒完成的待辦。四套主題只換底色與強調色，不動排版。

use eframe::egui::Color32;

use crate::app::{App, Env};
use crate::paint::{Card, H};
use crate::theme::{self, W};

/// 這一頁的固定高度。
pub(crate) const PAGE_H: f32 = 268.0;
const PAGE_W: f32 = 330.0;

/// 時光島的底色主題。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    /// 潮線：深海藍底、青綠強調。
    #[default]
    Tide,
    /// 晨光：暖褐底、橘金強調。
    Dawn,
    /// 暮色：紫灰底、粉紫強調。
    Dusk,
    /// 玻璃：中性深灰底、淡藍強調。
    Glass,
}

impl Theme {
    pub const ALL: [Theme; 4] = [Theme::Tide, Theme::Dawn, Theme::Dusk, Theme::Glass];

    pub fn key(self) -> &'static str {
        match self {
            Theme::Tide => "tide",
            Theme::Dawn => "dawn",
            Theme::Dusk => "dusk",
            Theme::Glass => "glass",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text.trim() {
            "dawn" => Theme::Dawn,
            "dusk" => Theme::Dusk,
            "glass" => Theme::Glass,
            _ => Theme::Tide,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::Tide => "潮線",
            Theme::Dawn => "晨光",
            Theme::Dusk => "暮色",
            Theme::Glass => "玻璃",
        }
    }

    /// 底色、較亮的底色（卡片）與強調色。
    pub fn palette(self) -> (Color32, Color32, Color32) {
        match self {
            Theme::Tide => (
                Color32::from_rgb(12, 26, 36),
                Color32::from_rgb(20, 40, 52),
                Color32::from_rgb(96, 214, 208),
            ),
            Theme::Dawn => (
                Color32::from_rgb(34, 24, 20),
                Color32::from_rgb(48, 34, 27),
                Color32::from_rgb(255, 178, 102),
            ),
            Theme::Dusk => (
                Color32::from_rgb(26, 20, 36),
                Color32::from_rgb(38, 30, 52),
                Color32::from_rgb(186, 150, 255),
            ),
            Theme::Glass => (
                Color32::from_rgb(22, 22, 26),
                Color32::from_rgb(32, 32, 38),
                Color32::from_rgb(150, 196, 255),
            ),
        }
    }
}

impl App {
    pub(crate) fn page_time_island(&mut self, c: &Card, _header: &Card, _env: &Env) {
        let (bg, panel, accent) = self.settings.time_island_theme.palette();
        c.fill(0.0, 0.0, PAGE_W, PAGE_H, 0.0, bg);

        // ---- 左上：現在時間與日期 ----
        let now = chrono::Local::now();
        let clock = now.format("%H:%M").to_string();
        let date = now.format("%m/%d　%a").to_string();
        c.text(18.0, 46.0, &clock, 30.0, W::Bold, theme::WHITE, H::Left);
        c.text(18.0, 64.0, &date, 11.0, W::Regular, self.settings_quiet_color(), H::Left);
        // 秒數用細一點的字接在後面。
        c.text(18.0 + 74.0, 46.0, &format!(":{:02}", now.format("%S").to_string().parse::<u32>().unwrap_or(0)), 12.0, W::Regular, accent, H::Left);

        // ---- 右上：現在天氣 ----
        match self.weather.snapshot.as_ref() {
            Some(s) => {
                let temp = format!("{:.0}°", s.temp);
                let condition = s.condition.clone().unwrap_or_default();
                c.text(312.0, 30.0, &temp, 22.0, W::Bold, theme::WHITE, H::Right);
                c.text(312.0, 48.0, &condition, 10.5, W::Regular, self.settings_quiet_color(), H::Right);
                c.text(312.0, 62.0, &s.place, 9.5, W::Regular, accent, H::Right);
            }
            None => {
                c.text(312.0, 40.0, "尚無天氣", 12.0, W::Regular, self.settings_quiet_color(), H::Right);
            }
        }

        // ---- 中間：逐小時預報 ----
        c.text(18.0, 92.0, "逐小時", 10.0, W::Semibold, accent, H::Left);
        if self.settings.time_island_hourly {
            let hours: Vec<crate::weather::Hour> = self
                .weather
                .snapshot
                .as_ref()
                .map(|s| s.hourly.iter().cloned().take(self.settings.time_island_hourly_count.clamp(3, 8)).collect())
                .unwrap_or_default();
            if hours.is_empty() {
                c.text(18.0, 112.0, "還沒有逐小時資料，到天氣頁按一次重新整理", 10.5, W::Regular, self.settings_quiet_color(), H::Left);
            } else {
                let count = hours.len() as f32;
                let gap = 6.0;
                let cell = ((PAGE_W - 36.0) - gap * (count - 1.0)) / count;
                for (index, hour) in hours.iter().enumerate() {
                    let x = 18.0 + index as f32 * (cell + gap);
                    c.fill(x, 100.0, cell, 46.0, 8.0, panel);
                    c.text(x + cell * 0.5, 114.0, &format!("{}時", hour.hour_label()), 9.5, W::Regular, self.settings_quiet_color(), H::Center);
                    c.text(x + cell * 0.5, 130.0, &format!("{:.0}°", hour.temp), 12.0, W::Semibold, theme::WHITE, H::Center);
                    let rain = if hour.rain > 0 { format!("{}%", hour.rain) } else { String::new() };
                    c.text(x + cell * 0.5, 141.0, &rain, 8.5, W::Regular, accent, H::Center);
                }
            }
        } else {
            c.text(18.0, 112.0, "逐小時預報已關閉，可在設定開啟", 10.5, W::Regular, self.settings_quiet_color(), H::Left);
        }

        // ---- 下面：行程與待辦 ----
        let today = now.format("%Y-%m-%d").to_string();
        c.text(18.0, 172.0, "接下來", 10.0, W::Semibold, accent, H::Left);
        let upcoming: Vec<&crate::mail::Meeting> = self
            .calendar
            .events
            .iter()
            .filter(|m| m.start >= now.timestamp() && m.start < now.timestamp() + 86_400)
            .take(2)
            .collect();
        if upcoming.is_empty() {
            c.text(18.0, 186.0, "未來 24 小時沒有行程", 10.0, W::Regular, self.settings_quiet_color(), H::Left);
        } else {
            for (index, event) in upcoming.iter().enumerate() {
                let y = 186.0 + index as f32 * 18.0;
                c.text(18.0, y, &event.at, 10.0, W::Semibold, theme::WHITE, H::Left);
                c.text(96.0, y, &event.title, 10.0, W::Regular, theme::WHITE, H::Left);
            }
        }

        c.text(18.0, 226.0, "待辦", 10.0, W::Semibold, accent, H::Left);
        let pending: Vec<&crate::model::TodoItem> = self
            .todos
            .items
            .iter()
            .filter(|item| !item.done_for(&today))
            .take(2)
            .collect();
        if pending.is_empty() {
            c.text(18.0, 240.0, "待辦都清空了", 10.0, W::Regular, self.settings_quiet_color(), H::Left);
        } else {
            for (index, item) in pending.iter().enumerate() {
                let y = 240.0 + index as f32 * 17.0;
                c.circle(22.0, y - 3.5, 2.5, accent);
                c.text(30.0, y, &item.text, 10.0, W::Regular, theme::WHITE, H::Left);
            }
        }
    }

    /// 次要文字色：四套主題都是深底，固定用同一個灰，不再跟設定頁深淺跑。
    fn settings_quiet_color(&self) -> Color32 {
        Color32::from_rgb(150, 156, 166)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_keys_round_trip() {
        for theme in Theme::ALL {
            assert_eq!(Theme::parse(theme.key()), theme);
        }
        assert_eq!(Theme::parse("unknown"), Theme::Tide);
    }

    #[test]
    fn four_themes_with_distinct_palettes() {
        assert_eq!(Theme::ALL.len(), 4);
        for (index, theme) in Theme::ALL.iter().enumerate() {
            for other in Theme::ALL.iter().skip(index + 1) {
                assert_ne!(theme.palette(), other.palette());
            }
        }
    }
}
