//! 介面語言：以繁體中文為原文，簡體走字級轉換（OpenCC 繁→簡對照表），
//! 英文走 `assets/i18n/en.txt` 的對照表；沒翻到的字串原樣顯示原文。
//! 所有畫面上的文字都會經過 `tr()`，設定改了語言就立刻生效。

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

const TS_RAW: &str = include_str!("../assets/zh/TSCharacters.txt");
const EN_RAW: &str = include_str!("../assets/i18n/en.txt");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ui {
    Traditional,
    Simplified,
    English,
    Other,
}

static LANG: OnceLock<RwLock<String>> = OnceLock::new();

fn store() -> &'static RwLock<String> {
    LANG.get_or_init(|| RwLock::new(crate::language::AUTO.to_owned()))
}

/// 設定裡選的語言代碼（可能是 `auto`）。
pub fn set(code: &str) {
    *store().write().unwrap_or_else(|error| error.into_inner()) = code.to_owned();
}

pub fn code() -> String {
    store().read().unwrap_or_else(|error| error.into_inner()).clone()
}

/// 換算成目前實際要顯示的介面語言（`auto` 會解析成系統語言）。
pub fn ui() -> Ui {
    match crate::language::resolve(&code()).code {
        "zh-TW" => Ui::Traditional,
        "zh-CN" => Ui::Simplified,
        "en" => Ui::English,
        _ => Ui::Other,
    }
}

/// 這個語言是否已經有實際的介面文字（只有繁中、簡中、英文有）。
pub fn supported(code: &str) -> bool {
    matches!(crate::language::resolve(code).code, "zh-TW" | "zh-CN" | "en")
}

fn ts_table() -> &'static HashMap<char, char> {
    static TS: OnceLock<HashMap<char, char>> = OnceLock::new();
    TS.get_or_init(|| {
        let mut map = HashMap::new();
        for line in TS_RAW.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split('\t');
            let (Some(from), Some(value)) = (parts.next(), parts.next()) else { continue; };
            let mut from_chars = from.chars();
            let (Some(from), None) = (from_chars.next(), from_chars.next()) else { continue; };
            // 一對多時取第一個候選，跟繁體化那層的做法一致。
            let Some(to) = value.split_whitespace().next().and_then(|value| value.chars().next()) else { continue; };
            map.insert(from, to);
        }
        map
    })
}

fn en_table() -> &'static HashMap<&'static str, &'static str> {
    static EN: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    EN.get_or_init(|| {
        let mut map = HashMap::new();
        for line in EN_RAW.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((zh, en)) = line.split_once('\t') {
                map.insert(zh.trim_end(), en.trim_end());
            }
        }
        map
    })
}

/// 繁中轉簡中；沒有對照表的字原樣保留。
pub fn to_simplified(text: &str) -> String {
    let map = ts_table();
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    for c in text.chars() {
        match map.get(&c) {
            Some(&to) => {
                changed = true;
                out.push(to);
            }
            None => out.push(c),
        }
    }
    if changed { out } else { text.to_owned() }
}

/// 英文對照：整串比對，比不到就保留原文（代表這句還沒翻）。
fn english<'a>(text: &'a str) -> Cow<'a, str> {
    match en_table().get(text) {
        Some(translated) => Cow::Borrowed(*translated),
        None => Cow::Borrowed(text),
    }
}

/// 把一句原文換成目前語言的字串。
pub fn tr<'a>(text: &'a str) -> Cow<'a, str> {
    match ui() {
        Ui::Traditional => Cow::Borrowed(text),
        Ui::Other => Cow::Borrowed(text),
        Ui::Simplified => Cow::Owned(to_simplified(text)),
        Ui::English => english(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_lang<R>(code: &str, body: impl FnOnce() -> R) -> R {
        let saved = super::code();
        set(code);
        let out = body();
        set(&saved);
        out
    }

    #[test]
    fn traditional_stays_untouched() {
        with_lang("zh-TW", || {
            assert_eq!(tr("設定").as_ref(), "設定");
            assert_eq!(ui(), Ui::Traditional);
        });
    }

    #[test]
    fn simplified_converts_han_characters() {
        with_lang("zh-CN", || {
            assert_eq!(ui(), Ui::Simplified);
            assert_eq!(tr("設定與資訊").as_ref(), "设定与资讯");
            assert_eq!(tr("天氣").as_ref(), "天气");
            assert_eq!(to_simplified("abc 123"), "abc 123");
        });
    }

    #[test]
    fn english_uses_the_table_and_falls_back_to_the_original() {
        with_lang("en", || {
            assert_eq!(ui(), Ui::English);
            assert_eq!(tr("設定").as_ref(), "Settings");
            assert_eq!(tr("這句還沒翻").as_ref(), "這句還沒翻");
        });
    }

    #[test]
    fn auto_follows_the_system_language() {
        with_lang(crate::language::AUTO, || {
            let expected = match crate::language::system().code {
                "zh-CN" => Ui::Simplified,
                "en" => Ui::English,
                _ => Ui::Traditional,
            };
            assert_eq!(ui(), expected);
        });
    }

    #[test]
    fn only_three_languages_have_translated_text() {
        assert!(supported("zh-TW") && supported("zh-CN") && supported("en"));
        assert!(!supported("ja") && !supported("de"));
    }
}
