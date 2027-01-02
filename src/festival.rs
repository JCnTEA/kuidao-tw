//! 節日強制慶祝覆蓋層。
//!
//! 在跨年／春節／端午／中秋當天自動（或開發版從設定手動預覽）強制打開島體，
//! 顯示一段獨立的慶祝畫面；播完時長後自動回到原本頁面。
//! - 跨年：約 20 秒。
//! - 其餘節日：約 10 秒。
//!
//! 這是獨立於常規翻頁循環的覆蓋層，不會寫入設定裡的皮膚或目前頁面。

use chrono::{Datelike, NaiveDateTime, NaiveTime};
use eframe::egui::Color32;

use crate::lunar_calendar;

/// 目前支援的節日。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Festival {
    /// 跨年（12/31 晚間 → 1/1 清晨）。
    NewYear,
    /// 春節（農曆正月初一）。
    Spring,
    /// 端午（農曆五月初五）。
    Dragon,
    /// 中秋（農曆八月十五）。
    Moon,
}

impl Festival {
    /// 設定頁預覽選項：(索引, 顯示名稱)。索引 0 保留給「關閉／正常」。
    pub(crate) const PREVIEW_OPTIONS: [(u8, &'static str); 4] = [
        (1, "跨年"),
        (2, "春節"),
        (3, "端午"),
        (4, "中秋"),
    ];

    /// 由設定頁預覽索引還原節日；0 或未知索引回傳 None。
    pub(crate) fn from_index(index: u8) -> Option<Self> {
        match index {
            1 => Some(Self::NewYear),
            2 => Some(Self::Spring),
            3 => Some(Self::Dragon),
            4 => Some(Self::Moon),
            _ => None,
        }
    }

    /// 慶祝畫面總時長（秒）：跨年 12 秒，其餘節日 5 秒。
    pub(crate) fn duration_secs(&self) -> f64 {
        match self {
            Self::NewYear => 12.0,
            _ => 5.0,
        }
    }

    /// 主標題（大字賀詞）。
    pub(crate) fn title(&self) -> &'static str {
        match self {
            Self::NewYear => "新年快樂",
            Self::Spring => "羊年納福",
            Self::Dragon => "濃情端午",
            Self::Moon => "月滿中秋",
        }
    }

    /// 副標題（小賀詞）。
    pub(crate) fn wish(&self) -> &'static str {
        match self {
            Self::NewYear => "Happy New Year",
            Self::Spring => "新歲大吉 恭喜發財",
            Self::Dragon => "粽葉飄香 端午安康",
            Self::Moon => "共此一輪月 人間團圓",
        }
    }

    /// 節日主色，用於副標題與慶祝點綴。
    pub(crate) fn accent(&self) -> Color32 {
        match self {
            Self::NewYear => Color32::from_rgb(255, 210, 90),
            Self::Spring => Color32::from_rgb(235, 86, 86),
            Self::Dragon => Color32::from_rgb(80, 205, 150),
            Self::Moon => Color32::from_rgb(255, 214, 140),
        }
    }

    /// 背景漸層：上深下略淺，壓在島體底色上做慶祝氛圍。
    pub(crate) fn background(&self) -> (Color32, Color32) {
        let top = Color32::from_rgb(16, 18, 30);
        let bottom = match self {
            Self::NewYear => Color32::from_rgb(40, 30, 18),
            Self::Spring => Color32::from_rgb(44, 20, 22),
            Self::Dragon => Color32::from_rgb(18, 38, 32),
            Self::Moon => Color32::from_rgb(28, 22, 44),
        };
        (top, bottom)
    }
}

/// 按本地時間判斷今天要慶祝哪個節日；非節日回傳 None。
///
/// 跨年窗口沿用既有跨年皮膚的概念：12/31 22:00 後到 1/1 01:00 前；
/// 春節／端午／中秋按農曆當天全天。
pub(crate) fn detect(now: NaiveDateTime) -> Option<Festival> {
    let date = now.date();
    let time = now.time();
    match (date.month(), date.day()) {
        (12, 31) => {
            let after = NaiveTime::from_hms_opt(22, 0, 0).unwrap();
            (time >= after).then_some(Festival::NewYear)
        }
        (1, 1) => {
            let before = NaiveTime::from_hms_opt(1, 0, 0).unwrap();
            (time < before).then_some(Festival::NewYear)
        }
        _ => {
            let lunar = lunar_calendar::for_date(date)?;
            match lunar.label.as_str() {
                "正月初一" => Some(Festival::Spring),
                "五月初五" => Some(Festival::Dragon),
                "八月十五" => Some(Festival::Moon),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn detects_lunar_festival_labels() {
        let cases = [
            (2026, 2, 17, Some(Festival::Spring)), // 正月初一
            (2026, 6, 19, Some(Festival::Dragon)),  // 五月初五（2026）
            (2026, 9, 25, Some(Festival::Moon)),    // 八月十五（2026）
        ];
        for (y, m, d, expected) in cases {
            let date = NaiveDate::from_ymd_opt(y, m, d).unwrap();
            let now = date.and_hms_opt(12, 0, 0).unwrap();
            assert_eq!(detect(now), expected, "{date}");
        }
    }

    #[test]
    fn preview_index_round_trip() {
        for (idx, _) in Festival::PREVIEW_OPTIONS {
            assert!(Festival::from_index(idx).is_some());
        }
        assert!(Festival::from_index(0).is_none());
        assert!(Festival::from_index(9).is_none());
    }
}
