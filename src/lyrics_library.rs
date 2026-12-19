//! 本機歌詞庫：每次成功抓到歌詞就存一份在使用者自己的電腦上。
//! 只以「正規化歌名＋歌手」當鍵，不含影片長度：同一首歌不管從 YouTube、
//! 播放卡還是聽歌辨識進來，下次都直接命中，不必再連網重抓。
//! 記住的是歌詞本身（含時間軸），不是播放狀態；換歌時由呼叫端自行判斷要不要用。

use crate::lyrics::{Lyrics, LyricsLine};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 單筆上限：超過就不寫，避免把異常的大檔塞進使用者電腦。
const MAX_LINES: usize = 4000;
const MAX_TEXT: usize = 256 * 1024;

/// 資料夾位置：設定目錄下的 `lyrics/library`，跟既有的快取放在一起。
fn dir() -> PathBuf {
    crate::model::config_dir().join("lyrics").join("library")
}

/// 鍵：歌名與歌手都先做同樣的正規化（大小寫、空白、標點都不影響），長度不參與。
pub fn key(title: &str, artist: &str) -> String {
    format!("{}|{}", normalize(title), normalize(artist))
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !c.is_whitespace() && !"()[]{}（）【】「」《》<>.,，。!！?？:：;；/\\-_·|…—～~'’＊".contains(*c)
        })
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn path_in(base: &Path, title: &str, artist: &str) -> PathBuf {
    let key = key(title, artist);
    base.join(format!("{:016x}.json", hash(&key)))
}

/// FNV-1a：同一個字串每次都得到同一個檔名，不需要另外維護索引。
fn hash(text: &str) -> u64 {
    let mut value: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        value ^= *byte as u64;
        value = value.wrapping_mul(0x1000_0000_01b3);
    }
    value
}

/// 本機有沒有這首歌的歌詞；有就直接回傳，讓「辨識完成」當下就能出詞。
pub fn read(title: &str, artist: &str) -> Option<Lyrics> {
    read_in(&dir(), title, artist)
}

fn read_in(base: &Path, title: &str, artist: &str) -> Option<Lyrics> {
    read_file(&path_in(base, title, artist))
}

fn read_file(path: &Path) -> Option<Lyrics> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_TEXT as u64 {
        return None;
    }
    let raw = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let synced = json
        .get("synced")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let lines = json
        .get("lines")
        .and_then(|v| v.as_array())?
        .iter()
        .filter_map(|line| {
            let item = line.as_array()?;
            let t = item.first()?.as_f64()? as f32;
            let text = item.get(1)?.as_str()?.to_owned();
            Some(LyricsLine { t, text })
        })
        .collect::<Vec<_>>();
    if lines.is_empty() || lines.len() > MAX_LINES {
        return None;
    }
    // 只有帶時間軸的版本才直接拿來播；純文字留在本機但不搶先顯示，仍讓呼叫端去補同步版。
    if !synced || !lines.iter().any(|line| !line.text.trim().is_empty()) {
        return None;
    }
    Some(Lyrics { lines, synced })
}

/// 抓到歌詞後寫進本機；純文字（沒有時間軸）也存，下次至少能先看到內容。
pub fn save(title: &str, artist: &str, source: &str, lyrics: &Lyrics) {
    if title.trim().is_empty() || artist.trim().is_empty() {
        return;
    }
    if lyrics.lines.is_empty() || lyrics.lines.len() > MAX_LINES {
        return;
    }
    write_in(&dir(), title, artist, source, lyrics);
}

fn write_in(base: &Path, title: &str, artist: &str, source: &str, lyrics: &Lyrics) {
    let lines: Vec<serde_json::Value> = lyrics
        .lines
        .iter()
        .map(|line| serde_json::json!([line.t, line.text]))
        .collect();
    let body = serde_json::json!({
        "title": title.trim(),
        "artist": artist.trim(),
        "source": source,
        "synced": lyrics.synced,
        "saved": now_secs(),
        "lines": lines,
    })
    .to_string();
    if body.len() > MAX_TEXT {
        return;
    }
    let _ = std::fs::create_dir_all(base);
    let _ = crate::model::atomic_write(&path_in(base, title, artist), body.as_bytes());
    invalidate_stats();
}

/// 歌詞庫裡的一首歌；給管理視窗列出用，只讀標頭，不把整份歌詞載進來。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub title: String,
    pub artist: String,
    pub source: String,
    pub synced: bool,
    pub lines: usize,
    pub bytes: u64,
    pub saved: u64,
}

impl Entry {
    /// 搜尋用：歌名與歌手都轉小寫，比對是否包含關鍵字。
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || self.title.to_lowercase().contains(&query)
            || self.artist.to_lowercase().contains(&query)
    }
}

/// 列出庫裡所有歌，新的排前面。讀不出標頭（舊版或壞檔）就跳過，不讓整個清單失敗。
pub fn entries() -> Vec<Entry> {
    entries_in(&dir())
}

fn entries_in(base: &Path) -> Vec<Entry> {
    let Ok(list) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    let mut songs = Vec::new();
    for entry in list.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext != "json") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || meta.len() > MAX_TEXT as u64 {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let title = json.get("title").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
        let artist = json.get("artist").and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
        if title.is_empty() {
            continue;
        }
        songs.push(Entry {
            title,
            artist,
            source: json.get("source").and_then(|v| v.as_str()).unwrap_or("").to_owned(),
            synced: json.get("synced").and_then(|v| v.as_bool()).unwrap_or(false),
            lines: json.get("lines").and_then(|v| v.as_array()).map_or(0, Vec::len),
            bytes: meta.len(),
            saved: json.get("saved").and_then(|v| v.as_u64()).unwrap_or(0),
        });
    }
    songs.sort_by(|a, b| (b.saved, &b.title).cmp(&(a.saved, &a.title)));
    songs
}

/// 刪掉某一首，下次播到它就會重新上網抓。回傳是否真的刪到檔案。
pub fn remove(title: &str, artist: &str) -> bool {
    remove_in(&dir(), title, artist)
}

fn remove_in(base: &Path, title: &str, artist: &str) -> bool {
    let removed = std::fs::remove_file(path_in(base, title, artist)).is_ok();
    if removed {
        invalidate_stats();
    }
    removed
}

/// 本機歌詞庫的概況，設定頁用來顯示「已經存了幾首」，讓使用者知道這台電腦會自己長大。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub songs: usize,
    pub bytes: u64,
    pub last: Option<SystemTime>,
}

fn stats_cache() -> &'static std::sync::Mutex<Option<(std::time::Instant, Stats)>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(std::time::Instant, Stats)>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

fn invalidate_stats() {
    if let Ok(mut guard) = stats_cache().lock() {
        *guard = None;
    }
}

pub fn stats() -> Stats {
    if let Ok(guard) = stats_cache().lock() {
        if let Some((at, stats)) = guard.as_ref() {
            if at.elapsed() < Duration::from_secs(5) {
                return stats.clone();
            }
        }
    }
    let stats = stats_in(&dir());
    if let Ok(mut guard) = stats_cache().lock() {
        *guard = Some((std::time::Instant::now(), stats.clone()));
    }
    stats
}

fn stats_in(base: &Path) -> Stats {
    let mut stats = Stats::default();
    let Ok(entries) = std::fs::read_dir(base) else {
        return stats;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || entry.path().extension().is_some_and(|ext| ext != "json") {
            continue;
        }
        stats.songs += 1;
        stats.bytes = stats.bytes.saturating_add(meta.len());
        if let Ok(modified) = meta.modified() {
            stats.last = Some(stats.last.map_or(modified, |old| old.max(modified)));
        }
    }
    stats
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        // 測試會平行跑，同一個 process 內用序號避開同秒撞名。
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kuidao-library-{}-{}-{}",
            std::process::id(),
            now_secs(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample() -> Lyrics {
        Lyrics {
            lines: vec![
                LyricsLine {
                    t: 1.5,
                    text: "第一句".into(),
                },
                LyricsLine {
                    t: 4.0,
                    text: "第二句".into(),
                },
            ],
            synced: true,
        }
    }

    #[test]
    fn library_key_merges_punctuation_but_keeps_recording_variants() {
        // 只差標點與大小寫要算同一首，才不會重複下載同一份歌詞。
        assert_eq!(key("無歡…", "我們OURS"), key("無歡", "我們ours"));
        // 拉丁副標是有意義的辨識點（同名中文歌與英文版歌名不同），不能整段吃掉，
        // 否則會把別首歌的歌詞回給這一首。
        assert_ne!(key("無歡 NoFun", "我們"), key("無歡", "我們"));
        // 括號裡的場次標註是錄音差異，現場版與錄音版時間軸不同，共用歌詞會整首對不上。
        assert_ne!(key("(Live) 晴天", "周杰倫"), key("晴天", "周杰倫"));
    }

    #[test]
    fn saved_lyrics_come_back_from_the_machine() {
        let dir = temp_dir();
        write_in(&dir, "無歡", "陳華", "lrclib", &sample());
        let hit = read_in(&dir, "無歡", "陳華").expect("抓到過就該在本機");
        assert!(hit.synced);
        assert_eq!(hit.lines.len(), 2);
        assert_eq!(hit.lines[1].text, "第二句");
        assert!(
            read_in(&dir, "另一首", "別人").is_none(),
            "沒存過的歌不該在本機出現"
        );
        let stats = stats_in(&dir);
        assert_eq!(stats.songs, 1);
        assert!(stats.bytes > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn entries_list_songs_and_remove_deletes_only_that_one() {
        let dir = temp_dir();
        write_in(&dir, "晴天", "周杰倫", "lrclib", &sample());
        write_in(&dir, "無歡", "陳華", "qq", &sample());
        let mut songs = entries_in(&dir);
        songs.sort_by(|a, b| a.title.cmp(&b.title));
        assert_eq!(songs.len(), 2);
        assert_eq!(songs[0].title, "晴天");
        assert_eq!(songs[0].artist, "周杰倫");
        assert_eq!(songs[0].lines, 2);
        assert!(songs[0].bytes > 0);
        assert_eq!(songs[1].source, "qq");
        // 搜尋歌手或歌名的一部分都要命中。
        assert!(songs[0].matches("周杰"));
        assert!(songs[1].matches("無歡"));
        assert!(!songs[0].matches("陳華"));
        // 刪掉一首，另一首還在；刪掉的檔案真的不見了。
        assert!(remove_in(&dir, "晴天", "周杰倫"));
        assert_eq!(entries_in(&dir).len(), 1);
        assert!(read_in(&dir, "晴天", "周杰倫").is_none());
        assert!(!remove_in(&dir, "晴天", "周杰倫"), "第二次刪除應回 false");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plain_lyrics_are_not_served_as_synced() {
        let dir = temp_dir();
        let plain = Lyrics {
            lines: vec![LyricsLine {
                t: 0.0,
                text: "純文字".into(),
            }],
            synced: false,
        };
        write_in(&dir, "歌", "手", "netease", &plain);
        assert!(
            read_in(&dir, "歌", "手").is_none(),
            "沒有時間軸的舊資料不當同步歌詞用"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
