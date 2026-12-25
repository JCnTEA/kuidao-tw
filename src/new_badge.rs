//! 設定頁的「NEW」小標記：只在開發版出現，換版後三天內標示這一版新加的東西。
//!
//! 標記不佔版面，只有打開設定才畫出來；使用者沒開設定就完全看不到，
//! 三天一過就自動消失，不用手動關。

use crate::model::Settings;

/// 標記存活三天。
pub(crate) const WINDOW_SECS: i64 = 3 * 24 * 60 * 60;

/// 開發版建置（`KUIDAO_CHANNEL=dev`）才標 NEW；正式版一律不標。
pub(crate) fn dev_channel() -> bool {
    matches!(option_env!("KUIDAO_CHANNEL"), Some("dev"))
}

/// 這一版新上線的設定群組（側欄列的起始分頁）：音樂、專注與健康、天氣。
pub(crate) const NEW_TABS: &[usize] = &[1, 2, 12];

/// 這一版新上線的功能頁（頁面頂部卡片）：音樂、天氣、計時器。
pub(crate) const NEW_PAGES: &[usize] = &[1, 12, 13];

/// 頁內區塊標題：只標這幾段。
pub(crate) const NEW_SECTIONS: &[&str] = &["歌詞顏色"];

/// 從起算點到現在是否還在三天內。
pub(crate) fn within_window(since: i64, now: i64) -> bool {
    since > 0 && now >= since && now - since < WINDOW_SECS
}

/// 這一輪要不要在設定頁標 NEW。
pub(crate) fn active(settings: &Settings) -> bool {
    dev_channel() && within_window(settings.new_badge_since, chrono::Local::now().timestamp())
}

/// 這段標題是不是這一版的新東西。
pub(crate) fn section_is_new(title: &str) -> bool {
    NEW_SECTIONS.iter().any(|t| *t == title)
}

/// 換版後第一次啟動時記下版號與時間；同一個版號只寫一次。
pub(crate) fn stamp_if_new_version(settings: &mut Settings) -> bool {
    if !dev_channel() {
        return false;
    }
    let version = crate::APP_VERSION.trim();
    if settings.new_badge_stamp == version {
        return false;
    }
    settings.new_badge_stamp = version.to_string();
    settings.new_badge_since = chrono::Local::now().timestamp();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_lives_about_three_days() {
        let t = 1_700_000_000;
        assert!(within_window(t, t));
        assert!(within_window(t, t + 86_400));
        assert!(within_window(t, t + 86_400 * 3 - 60));
        assert!(!within_window(t, t + 86_400 * 3));
        assert!(!within_window(t, t + 86_400 * 4));
    }

    #[test]
    fn window_ignores_missing_or_future_stamp() {
        assert!(!within_window(0, 1_700_000_000));
        assert!(!within_window(1_800_000_000, 1_700_000_000));
    }

    #[test]
    fn stamp_only_moves_when_version_changes() {
        let mut s = Settings::default();
        s.new_badge_since = 0;
        s.new_badge_stamp = crate::APP_VERSION.trim().into();
        assert!(!stamp_if_new_version(&mut s));
        assert_eq!(s.new_badge_since, 0);
        s.new_badge_stamp = "0.0.0".into();
        if dev_channel() {
            assert!(stamp_if_new_version(&mut s));
            assert!(s.new_badge_since > 0);
        }
    }

    #[test]
    fn sections_are_a_short_list() {
        assert!(section_is_new("歌詞顏色"));
        assert!(!section_is_new("歌詞"));
    }
}
