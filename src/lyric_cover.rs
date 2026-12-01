//! 翻唱／改編版本辨識。
//!
//! 播放卡與網頁標題常把「翻唱」「Cover by」「R&B 版」「加速版」直接寫在歌名或頻道裡。
//! 這些字樣不能當成歌名的一部分，但也不能完全丟掉：它們代表聽到的歌聲速度、
//! 段落長度可能和原曲不同，歌詞時間軸要據此自動換算，而不是只套一個固定位移。

/// 標題、歌手或專輯是否明確標成翻唱／改編／變速版本。
pub fn is_cover(title: &str, artist: &str, album: &str) -> bool {
    [title, artist, album].into_iter().any(|text| looks_like_cover(text))
}

fn looks_like_cover(text: &str) -> bool {
    let lowered = text.to_lowercase();
    let compact = lowered.replace(' ', "");
    // 中文標註：翻唱、改編、重唱、重新詮釋、男女／女聲／男聲版、升 key、降速。
    const CJK: [&str; 18] = [
        "翻唱", "翻唱版", "改編", "改编", "改編版", "改编版", "重唱", "重製", "重制",
        "重新詮釋", "女聲版", "男聲版", "男女版", "合唱版", "升key", "降key", "降速版",
        "加速版",
    ];
    if CJK.iter().any(|needle| text.contains(needle)) {
        return true;
    }
    // 英文標註用字界，避免把 Discover／Recover 這類普通單字當成 cover。
    const ENGLISH: [&str; 15] = [
        "cover by", "cover version", "cover song", "cover feat", "cover ft",
        "official cover", "remix", "re-mix", "nightcore", "sped up", "speed up",
        "slowed", "slow version", "fast version", "re-recorded",
    ];
    if ENGLISH.iter().any(|needle| lowered.contains(needle)) {
        return true;
    }
    // 只有單獨一個 cover 字樣（例如「(Cover)」「【Cover】」）也算。
    lowered
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word == "cover")
        || compact.contains("r&b版")
        || compact.contains("rnb版")
        || compact.contains("ai翻唱")
}

/// 兩個歌名是否指同一首歌。清單頁名拆出的乾淨歌名，與聽歌辨識回來的名字
/// 常只差版本標註（例如「最近」對「最近 (Live)」），不該因此把整首當成換歌。
pub fn same_song(left: &str, right: &str) -> bool {
    fn normalize(text: &str) -> String {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    }
    let left = normalize(left);
    let right = normalize(right);
    if left.is_empty() || right.is_empty() {
        return false;
    }
    if left == right {
        return true;
    }
    let shorter = left.chars().count().min(right.chars().count());
    shorter >= 2 && (left.contains(&right) || right.contains(&left))
}

/// 從標註中取出「原唱」名字；找不到就回 None。
/// 只用於顯示與除錯，不用來改寫播放卡的歌手，避免歌詞鍵跟著變。
pub fn original_artist(text: &str) -> Option<String> {
    let markers = ["原唱", "原曲", "原作", "original artist", "original by"];
    let lowered = text.to_lowercase();
    for marker in markers {
        let Some(at) = lowered.find(marker) else { continue };
        let tail = &text[at + marker.len()..];
        let tail = tail.trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, ':' | '：' | '-' | '—' | '|' | '｜')
        });
        let name: String = tail
            .chars()
            .take_while(|c| !matches!(c, '|' | '｜' | '(' | ')' | '（' | '）' | '[' | ']' | '【' | '】' | '，' | ',' | '。' | ';' | '；'))
            .collect();
        let name = name.trim();
        if (2..=40).contains(&name.chars().count()) {
            return Some(name.to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixerbox_cover_annotation_is_recognized() {
        let title = "合輯 - 《最近》李圣杰｜有些距離，連擁抱也無法彌補·Cinematic Dark R&B 女聲翻唱 (Cover by RE:TUNE MUSIC) 播放清單｜MixerBox OnePlayer";
        assert!(is_cover(title, "", ""));
        assert_eq!(original_artist("原唱：李圣杰 (Cover by RE:TUNE MUSIC)").as_deref(), Some("李圣杰"));
    }

    #[test]
    fn clean_playlist_name_matches_the_recognized_version() {
        assert!(same_song("最近", "最近"));
        assert!(same_song("最近", "最近 (Live)"));
        assert!(same_song("一路向北", "一路向北 (R&B版)"));
        assert!(!same_song("最近", "飞鸟和蝉"), "不同歌不能被頁名蓋掉");
        assert!(!same_song("", "最近"));
    }

    #[test]
    fn ordinary_words_do_not_look_like_a_cover() {
        assert!(!is_cover("Recover", "Artist", ""));
        assert!(!is_cover("Discovery", "Artist", ""));
        assert!(!is_cover("晴天", "周杰倫", "葉惠美"));
        assert!(is_cover("晴天（翻唱版）", "", ""));
        assert!(is_cover("Song (Sped Up)", "", ""));
        assert!(is_cover("Song", "Nightcore", ""));
    }
}
