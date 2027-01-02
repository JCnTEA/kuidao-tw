//! 設定頁的更新標記：開發版每次更新，把「哪個頁面、哪個設定」動過的地方標出來。
//!
//! 三種顏色分三類：新增（淺綠）、優化（淺藍）、改進（橘）。
//! 第一次打開設定就開始計時，一小時內看得到；時間一到就永久消失，
//! 不會因為換版又冒出來，也不必手動關。發版時只要更新下面的 `CHANGES`。

use crate::model::Settings;
use eframe::egui;

/// 標記從第一次打開設定起算，只活一小時。
pub(crate) const WINDOW_SECS: i64 = 60 * 60;

/// 開發版建置（`KUIDAO_CHANNEL=dev`）才標；正式版一律不標。
pub(crate) fn dev_channel() -> bool {
    matches!(option_env!("KUIDAO_CHANNEL"), Some("dev"))
}

/// 更新分類：顏色與顯示名稱。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChangeKind {
    Added,
    Improved,
    Changed,
}

impl ChangeKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Added => "新增",
            Self::Improved => "優化",
            Self::Changed => "改進",
        }
    }
    pub(crate) fn color(self) -> egui::Color32 {
        match self {
            // 淺綠、淺藍、橘；深色與淺色主題下都看得清楚。
            Self::Added => egui::Color32::from_rgb(96, 186, 128),
            Self::Improved => egui::Color32::from_rgb(88, 156, 222),
            Self::Changed => egui::Color32::from_rgb(232, 148, 72),
        }
    }
}

/// 一筆更新標記：可以掛在側欄分頁、功能頁、區塊標題或某一列設定上。
#[derive(Clone, Copy)]
pub(crate) struct Change {
    pub(crate) kind: ChangeKind,
    /// 側欄分頁（`SETTINGS_GROUPS` 的起始索引）。
    pub(crate) tab: Option<usize>,
    /// 功能頁（島上的頁面編號）。
    pub(crate) page: Option<usize>,
    /// 設定頁的區塊標題。
    pub(crate) section: Option<&'static str>,
    /// 設定頁某一列的標題。
    pub(crate) row: Option<&'static str>,
}

/// 這一版的異動清單。發版時改這裡就好；圖示與顏色由分類決定。
pub(crate) const CHANGES: &[Change] = &[
    // 島體外觀：皮膚改成一個框再選，多了四季主題與秋風。
    Change { kind: ChangeKind::Added, tab: Some(13), page: None, section: None, row: Some("皮膚") },
    // 島體外觀：懸浮漸層改名為漸層，亮度設定跟著改。
    Change { kind: ChangeKind::Changed, tab: None, page: None, section: None, row: Some("亮度") },
    // 天氣：基本版與時光版切換後翻頁不再卡死。
    Change { kind: ChangeKind::Improved, tab: None, page: Some(12), section: None, row: None },
    // 關於：新增排定時間更新。
    Change { kind: ChangeKind::Added, tab: Some(9), page: None, section: None, row: Some("排定時間更新") },
];

/// 從起算點到現在是否還在這一小時內。
pub(crate) fn within_window(since: i64, now: i64) -> bool {
    since > 0 && now >= since && now - since < WINDOW_SECS
}

/// 這一輪要不要在設定頁標記。
pub(crate) fn active(settings: &Settings) -> bool {
    dev_channel() && within_window(settings.new_badge_since, chrono::Local::now().timestamp())
}

/// 第一次打開設定時起算；起算過就不再重設，換版也不會重開。
pub(crate) fn arm_on_settings_open(settings: &mut Settings) -> bool {
    if !dev_channel() || settings.new_badge_since > 0 {
        return false;
    }
    settings.new_badge_since = chrono::Local::now().timestamp();
    settings.new_badge_stamp = crate::APP_VERSION.trim().to_string();
    true
}

fn find(mut hit: impl FnMut(&Change) -> bool) -> Option<ChangeKind> {
    CHANGES.iter().find(|c| hit(c)).map(|c| c.kind)
}

/// 側欄分頁要標的分類。
pub(crate) fn tab_change(tab: usize) -> Option<ChangeKind> {
    find(|c| c.tab == Some(tab))
}

/// 功能頁要標的分類。
pub(crate) fn page_change(page: usize) -> Option<ChangeKind> {
    find(|c| c.page == Some(page))
}

/// 區塊標題要標的分類。
pub(crate) fn section_change(title: &str) -> Option<ChangeKind> {
    find(|c| c.section == Some(title))
}

/// 某一列設定要標的分類。
pub(crate) fn row_change(title: &str) -> Option<ChangeKind> {
    find(|c| c.row == Some(title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_lives_exactly_one_hour() {
        let t = 1_700_000_000;
        assert!(within_window(t, t));
        assert!(within_window(t, t + 60));
        assert!(within_window(t, t + 3_599));
        assert!(!within_window(t, t + 3_600));
        assert!(!within_window(t, t + 7_200));
    }

    #[test]
    fn window_ignores_missing_or_future_stamp() {
        assert!(!within_window(0, 1_700_000_000));
        assert!(!within_window(1_800_000_000, 1_700_000_000));
    }

    #[test]
    fn arming_happens_once_and_never_again() {
        let mut s = Settings::default();
        s.new_badge_since = 0;
        if dev_channel() {
            assert!(arm_on_settings_open(&mut s), "第一次開設定要起算");
            let first = s.new_badge_since;
            assert!(first > 0);
            assert!(!arm_on_settings_open(&mut s), "已起算就不再重設");
            assert_eq!(s.new_badge_since, first);
            s.new_badge_stamp = "9.9.9".into();
            assert!(!arm_on_settings_open(&mut s), "換版也不重開");
            assert_eq!(s.new_badge_since, first);
        } else {
            assert!(!arm_on_settings_open(&mut s), "正式版不標");
            assert_eq!(s.new_badge_since, 0);
        }
    }

    #[test]
    fn every_change_has_a_place_and_a_known_kind() {
        for change in CHANGES {
            assert!(
                change.tab.is_some() || change.page.is_some() || change.section.is_some() || change.row.is_some(),
                "每筆更新都要指定位置，否則畫不出來"
            );
            assert!(!change.kind.label().is_empty());
        }
    }

    #[test]
    fn lookups_find_the_declared_places() {
        assert_eq!(tab_change(13), Some(ChangeKind::Added));
        assert_eq!(tab_change(9), Some(ChangeKind::Added));
        assert_eq!(row_change("皮膚"), Some(ChangeKind::Added));
        assert_eq!(row_change("亮度"), Some(ChangeKind::Changed));
        assert_eq!(page_change(12), Some(ChangeKind::Improved));
        assert_eq!(page_change(999), None);
        assert_eq!(row_change("不存在的列"), None);
    }

    #[test]
    fn kinds_use_three_distinct_colors() {
        let colors = [ChangeKind::Added.color(), ChangeKind::Improved.color(), ChangeKind::Changed.color()];
        assert_eq!(colors[0], egui::Color32::from_rgb(96, 186, 128));
        assert_ne!(colors[0], colors[1]);
        assert_ne!(colors[1], colors[2]);
        assert_ne!(colors[0], colors[2]);
    }
}
