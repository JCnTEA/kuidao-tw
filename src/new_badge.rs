//! 設定頁的「NEW」小標記：只在開發版出現。
//!
//! 規則很簡單：第一次打開設定就開始計時，一個小時內在設定頁標示新版的地方，
//! 時間一到就永久消失，不會因為換版又冒出來，也不用使用者手動關。

use crate::model::Settings;

/// 標記從第一次打開設定起算，只活一小時。
pub(crate) const WINDOW_SECS: i64 = 60 * 60;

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

/// 從起算點到現在是否還在這一小時內。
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

/// 第一次打開設定時起算；起算過就不再重設，換版也不會重開。
pub(crate) fn arm_on_settings_open(settings: &mut Settings) -> bool {
    if !dev_channel() || settings.new_badge_since > 0 {
        return false;
    }
    settings.new_badge_since = chrono::Local::now().timestamp();
    settings.new_badge_stamp = crate::APP_VERSION.trim().to_string();
    true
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
            // 換版也不重開：版號欄位只是紀錄。
            s.new_badge_stamp = "9.9.9".into();
            assert!(!arm_on_settings_open(&mut s));
            assert_eq!(s.new_badge_since, first);
        } else {
            assert!(!arm_on_settings_open(&mut s), "正式版不標 NEW");
            assert_eq!(s.new_badge_since, 0);
        }
    }

    #[test]
    fn sections_are_a_short_list() {
        assert!(section_is_new("歌詞顏色"));
        assert!(!section_is_new("歌詞"));
    }
}
