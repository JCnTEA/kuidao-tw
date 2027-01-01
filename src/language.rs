//! 介面語言清單與系統語言偵測。
//!
//! 設定 → 通用 → 語言裡的下拉選單就是這份清單：每一筆有語言代碼（BCP-47 或 ISO 639-1）、
//! 該語言自己的寫法、以及繁中名稱。啟動時如果設定是「自動」，就用作業系統的介面語言
//! （Windows 的 `GetUserDefaultUILanguage`）去比對，比不到才退回英文。

/// 設定值代表「跟隨系統」。
pub const AUTO: &str = "auto";

/// 一個可選的介面語言。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lang {
    /// BCP-47 或 ISO 639-1 代碼，例如 `zh-TW`、`ja`、`pt-BR`。
    pub code: &'static str,
    /// 該語言自己的寫法，例如 `日本語`。
    pub native: &'static str,
    /// 繁體中文名稱，例如「日文」。
    pub zh: &'static str,
}

const fn l(code: &'static str, native: &'static str, zh: &'static str) -> Lang {
    Lang { code, native, zh }
}

/// 目前支援的語言。常用語言放前面，其餘依中文名稱排在後面。
pub const LANGS: &[Lang] = &[
    l("zh-TW", "繁體中文", "繁體中文（台灣）"),
    l("zh-HK", "繁體中文", "繁體中文（香港）"),
    l("zh-CN", "简体中文", "簡體中文"),
    l("en", "English", "英文"),
    l("ja", "日本語", "日文"),
    l("ko", "한국어", "韓文"),
    l("es", "Español", "西班牙文"),
    l("pt", "Português", "葡萄牙文"),
    l("fr", "Français", "法文"),
    l("de", "Deutsch", "德文"),
    l("it", "Italiano", "義大利文"),
    l("ru", "Русский", "俄文"),
    l("vi", "Tiếng Việt", "越南文"),
    l("th", "ไทย", "泰文"),
    l("id", "Bahasa Indonesia", "印尼文"),
    l("ms", "Bahasa Melayu", "馬來文"),
    l("fil", "Filipino", "菲律賓文"),
    l("hi", "हिन्दी", "印地文"),
    l("ar", "العربية", "阿拉伯文"),
    l("tr", "Türkçe", "土耳其文"),
    l("nl", "Nederlands", "荷蘭文"),
    l("pl", "Polski", "波蘭文"),
    l("uk", "Українська", "烏克蘭文"),
    l("sv", "Svenska", "瑞典文"),
    l("da", "Dansk", "丹麥文"),
    l("nb", "Norsk bokmål", "挪威文"),
    l("fi", "Suomi", "芬蘭文"),
    l("cs", "Čeština", "捷克文"),
    l("sk", "Slovenčina", "斯洛伐克文"),
    l("hu", "Magyar", "匈牙利文"),
    l("ro", "Română", "羅馬尼亞文"),
    l("el", "Ελληνικά", "希臘文"),
    l("he", "עברית", "希伯來文"),
    l("fa", "فارسی", "波斯文"),
    l("ur", "اردو", "烏爾都文"),
    l("bn", "বাংলা", "孟加拉文"),
    l("ta", "தமிழ்", "坦米爾文"),
    l("te", "తెలుగు", "泰盧固文"),
    l("mr", "मराठी", "馬拉地文"),
    l("gu", "ગુજરાતી", "古吉拉特文"),
    l("kn", "ಕನ್ನಡ", "卡納達文"),
    l("ml", "മലയാളം", "馬拉雅拉姆文"),
    l("pa", "ਪੰਜਾਬੀ", "旁遮普文"),
    l("si", "සිංහල", "僧伽羅文"),
    l("ne", "नेपाली", "尼泊爾文"),
    l("my", "မြန်မာ", "緬甸文"),
    l("km", "ខ្មែរ", "高棉文"),
    l("lo", "ລາວ", "寮文"),
    l("mn", "Монгол", "蒙古文"),
    l("bo", "བོད་ཡིག", "藏文"),
    l("kk", "Қазақша", "哈薩克文"),
    l("ky", "Кыргызча", "吉爾吉斯文"),
    l("uz", "Oʻzbekcha", "烏茲別克文"),
    l("tg", "Тоҷикӣ", "塔吉克文"),
    l("tk", "Türkmençe", "土庫曼文"),
    l("az", "Azərbaycan", "亞塞拜然文"),
    l("hy", "Հայերեն", "亞美尼亞文"),
    l("ka", "ქართული", "喬治亞文"),
    l("sq", "Shqip", "阿爾巴尼亞文"),
    l("bg", "Български", "保加利亞文"),
    l("sr", "Српски", "塞爾維亞文"),
    l("hr", "Hrvatski", "克羅埃西亞文"),
    l("bs", "Bosanski", "波士尼亞文"),
    l("sl", "Slovenščina", "斯洛維尼亞文"),
    l("mk", "Македонски", "馬其頓文"),
    l("be", "Беларуская", "白俄羅斯文"),
    l("et", "Eesti", "愛沙尼亞文"),
    l("lv", "Latviešu", "拉脫維亞文"),
    l("lt", "Lietuvių", "立陶宛文"),
    l("is", "Íslenska", "冰島文"),
    l("ga", "Gaeilge", "愛爾蘭文"),
    l("gd", "Gàidhlig", "蘇格蘭蓋爾文"),
    l("cy", "Cymraeg", "威爾斯文"),
    l("eu", "Euskara", "巴斯克文"),
    l("ca", "Català", "加泰隆尼亞文"),
    l("gl", "Galego", "加利西亞文"),
    l("mt", "Malti", "馬爾他文"),
    l("lb", "Lëtzebuergesch", "盧森堡文"),
    l("fo", "Føroyskt", "法羅文"),
    l("rm", "Rumantsch", "羅曼什文"),
    l("af", "Afrikaans", "南非荷蘭文"),
    l("sw", "Kiswahili", "史瓦希里文"),
    l("am", "አማርኛ", "阿姆哈拉文"),
    l("ti", "ትግርኛ", "提格利尼亞文"),
    l("so", "Soomaali", "索馬利亞文"),
    l("ha", "Hausa", "豪薩文"),
    l("yo", "Yorùbá", "約魯巴文"),
    l("ig", "Igbo", "伊博文"),
    l("zu", "isiZulu", "祖魯文"),
    l("xh", "isiXhosa", "科薩文"),
    l("st", "Sesotho", "塞索托文"),
    l("tn", "Setswana", "札那文"),
    l("rw", "Ikinyarwanda", "盧安達文"),
    l("mg", "Malagasy", "馬拉加西文"),
    l("ny", "Chichewa", "齊切瓦文"),
    l("sn", "chiShona", "紹納文"),
    l("om", "Oromoo", "奧羅莫文"),
    l("ps", "پښتو", "普什圖文"),
    l("ku", "Kurdî", "庫德文"),
    l("sd", "سنڌي", "信德文"),
    l("jv", "Basa Jawa", "爪哇文"),
    l("su", "Basa Sunda", "巽他文"),
    l("ht", "Kreyòl ayisyen", "海地克里奧爾文"),
    l("qu", "Runasimi", "克丘亞文"),
    l("gn", "Avañe'ẽ", "瓜拉尼文"),
    l("ay", "Aymar aru", "艾馬拉文"),
    l("eo", "Esperanto", "世界語"),
];

/// 用代碼找語言（大小寫與 `_`／`-` 都容忍）。
pub fn find(code: &str) -> Option<&'static Lang> {
    let want = code.trim().replace('_', "-").to_ascii_lowercase();
    if want.is_empty() {
        return None;
    }
    LANGS
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(&want))
        .or_else(|| {
            // 只有主語言時（例如 `zh`、`en-US` 找不到）退回同語言的第一筆。
            let primary = want.split('-').next().unwrap_or("");
            LANGS
                .iter()
                .find(|l| l.code.split('-').next().unwrap_or("") == primary)
        })
}

/// 設定值 → 實際語言。「自動」或看不懂的值都用系統語言。
pub fn resolve(setting: &str) -> &'static Lang {
    if setting.trim().eq_ignore_ascii_case(AUTO) {
        return system();
    }
    find(setting).unwrap_or_else(system)
}

/// 系統介面語言；偵測不到就用英文。
pub fn system() -> &'static Lang {
    find(&detect_code()).unwrap_or_else(|| find("en").expect("英文一定要在清單裡"))
}

/// 系統語言代碼（BCP-47）。
pub fn detect_code() -> String {
    #[cfg(windows)]
    {
        // kernel32 的 GetUserDefaultUILanguage 回傳 LANGID：低 10 位是主語言，高 6 位是子語言。
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        let langid = unsafe { GetUserDefaultUILanguage() };
        if let Some(code) = langid_to_code(langid) {
            return code.to_string();
        }
        return "en".into();
    }
    #[cfg(not(windows))]
    {
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(value) = std::env::var(key) {
                let value = value.split(['.', '@']).next().unwrap_or("").trim();
                if !value.is_empty() && value != "C" && value != "POSIX" {
                    return value.replace('_', "-");
                }
            }
        }
        "en".into()
    }
}

/// Windows LANGID → 語言代碼。認不得就回 None，由呼叫端退回英文。
pub fn langid_to_code(langid: u16) -> Option<&'static str> {
    let primary = langid & 0x3ff;
    let sub = langid >> 10;
    match primary {
        // 中文要靠子語言分繁簡與地區：1=台灣、2=中國、3=香港、4=新加坡、5=澳門。
        0x04 => Some(match sub {
            0x01 => "zh-TW",
            0x03 => "zh-HK",
            0x05 => "zh-HK",
            _ => "zh-CN",
        }),
        0x01 => Some("ar"),
        0x02 => Some("bg"),
        0x03 => Some("ca"),
        0x05 => Some("cs"),
        0x06 => Some("da"),
        0x07 => Some("de"),
        0x08 => Some("el"),
        0x09 => Some("en"),
        0x0a => Some("es"),
        0x0b => Some("fi"),
        0x0c => Some("fr"),
        0x0d => Some("he"),
        0x0e => Some("hu"),
        0x0f => Some("is"),
        0x10 => Some("it"),
        0x11 => Some("ja"),
        0x12 => Some("ko"),
        0x13 => Some("nl"),
        0x14 => Some("nb"),
        0x15 => Some("pl"),
        0x16 => Some("pt"),
        0x17 => Some("rm"),
        0x18 => Some("ro"),
        0x19 => Some("ru"),
        0x1a => Some("hr"),
        0x1b => Some("sk"),
        0x1c => Some("sq"),
        0x1d => Some("sv"),
        0x1e => Some("th"),
        0x1f => Some("tr"),
        0x20 => Some("ur"),
        0x21 => Some("id"),
        0x22 => Some("uk"),
        0x23 => Some("be"),
        0x24 => Some("sl"),
        0x25 => Some("et"),
        0x26 => Some("lv"),
        0x27 => Some("lt"),
        0x28 => Some("tg"),
        0x29 => Some("fa"),
        0x2a => Some("vi"),
        0x2b => Some("hy"),
        0x2c => Some("az"),
        0x2d => Some("eu"),
        0x2f => Some("mk"),
        0x32 => Some("tn"),
        0x34 => Some("xh"),
        0x35 => Some("zu"),
        0x36 => Some("af"),
        0x37 => Some("ka"),
        0x38 => Some("fo"),
        0x39 => Some("hi"),
        0x3a => Some("mt"),
        0x3c => Some("ga"),
        0x3e => Some("ms"),
        0x3f => Some("kk"),
        0x40 => Some("ky"),
        0x41 => Some("sw"),
        0x42 => Some("tk"),
        0x43 => Some("uz"),
        0x45 => Some("bn"),
        0x46 => Some("pa"),
        0x47 => Some("gu"),
        0x49 => Some("ta"),
        0x4a => Some("te"),
        0x4b => Some("kn"),
        0x4c => Some("ml"),
        0x4e => Some("mr"),
        0x50 => Some("mn"),
        0x51 => Some("bo"),
        0x52 => Some("cy"),
        0x53 => Some("km"),
        0x54 => Some("lo"),
        0x55 => Some("my"),
        0x56 => Some("gl"),
        0x59 => Some("sd"),
        0x5b => Some("si"),
        0x5e => Some("am"),
        0x62 => Some("ne"),
        0x64 => Some("ps"),
        0x65 => Some("fil"),
        0x69 => Some("ha"),
        0x6b => Some("yo"),
        0x6f => Some("lb"),
        0x72 => Some("ti"),
        _ => None,
    }
}

/// 顯示字串，例如「日本語 · 日文（ja）」；中文系語言名稱重疊時只留一種寫法。
pub fn label(lang: &Lang) -> String {
    if lang.zh.contains(lang.native) {
        format!("{}  {}", lang.zh, lang.code)
    } else {
        format!("{} · {}（{}）", lang.native, lang.zh, lang.code)
    }
}

/// 下拉選單第一列的「自動」文字；後面帶實際套用的語言。
pub fn auto_label() -> String {
    format!("自動（跟隨系統：{}）", system().zh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_complete_and_unique() {
        assert!(LANGS.len() >= 100, "語言清單太少：{}", LANGS.len());
        let mut codes: Vec<&str> = LANGS.iter().map(|l| l.code).collect();
        codes.sort_unstable();
        let before = codes.len();
        codes.dedup();
        assert_eq!(before, codes.len(), "語言代碼不能重複");
        for lang in LANGS {
            assert!(!lang.code.is_empty() && !lang.native.is_empty() && !lang.zh.is_empty(), "{lang:?}");
            assert!(find(lang.code).is_some(), "{lang:?} 找不到自己");
        }
        assert!(LANGS.iter().any(|l| l.code == "zh-TW"));
        assert!(LANGS.iter().any(|l| l.code == "en"));
    }

    #[test]
    fn find_tolerates_case_and_region() {
        assert_eq!(find("zh_tw").map(|l| l.code), Some("zh-TW"));
        assert_eq!(find("JA").map(|l| l.code), Some("ja"));
        assert_eq!(find("zh").map(|l| l.code), Some("zh-TW"), "只有主語言時退回第一筆");
        assert_eq!(find("en-US").map(|l| l.code), Some("en"));
        assert_eq!(find("pt-BR").map(|l| l.code), Some("pt"));
        assert!(find("xx").is_none());
    }

    #[test]
    fn auto_resolves_to_a_catalog_entry() {
        for value in ["auto", "AUTO", "", "不是語言"] {
            let lang = resolve(value);
            assert!(LANGS.iter().any(|l| l.code == lang.code), "{value} 應退回清單內的語言");
        }
        assert_eq!(resolve("ja").code, "ja");
        assert!(!auto_label().is_empty());
    }

    #[test]
    fn windows_langids_map_to_supported_languages() {
        // 0x0404 = zh-TW、0x0804 = zh-CN、0x0C04 = zh-HK、0x0409 = en-US、0x0411 = ja-JP。
        assert_eq!(langid_to_code(0x0404), Some("zh-TW"));
        assert_eq!(langid_to_code(0x0804), Some("zh-CN"));
        assert_eq!(langid_to_code(0x0c04), Some("zh-HK"));
        assert_eq!(langid_to_code(0x0409), Some("en"));
        assert_eq!(langid_to_code(0x0411), Some("ja"));
        assert_eq!(langid_to_code(0x0407), Some("de"));
        assert_eq!(langid_to_code(0x9fff), None, "認不得的語言要回 None 讓呼叫端退回英文");
        for langid in [0x0404u16, 0x0409, 0x0411, 0x0412, 0x040c, 0x0416, 0x0419] {
            let code = langid_to_code(langid).expect("常見語言要有對照");
            assert!(find(code).is_some(), "{code} 不在清單裡");
        }
    }
}
