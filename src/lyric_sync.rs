//! 歌詞對齊：把「聽歌辨識」聽出來的曲內秒數，對照播放器自己記的時間，
//! 算出這首歌在播放器上的位移，存到使用者電腦；同一首歌下次一開頭就對齊，
//! 不必等歌詞檔的第一句從 0 秒開始唱。
//!
//! 除了固定位移，這裡也會學「速度比例」：翻唱、加速版、慢速版唱同一份歌詞時，
//! 曲內時間和播放器時間不是 1:1，只用一個位移會越唱越偏。累積三個以上彼此
//! 分散的辨識點後，會用線性回歸估出速度，寫成 `曲內 = 速度 × 播放器 + 位移`；
//! 一般原曲的速度會收斂在 1.00，不會被噪聲帶著跳。
//!
//! 進度條維持播放器真實時間，只有歌詞改用換算後的曲內時間，兩邊各自誠實；
//! 位移超過三分鐘、速度超出合理範圍都當成辨識或樣本錯誤，不採用也不儲存。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// 一首歌最多容忍三分鐘差異（前奏／口白很長的影片）；再大就當辨識錯歌。
pub const MAX_OFFSET_SECONDS: f32 = 180.0;
/// 播放器位置小於這個值，代表它根本沒給時間軸，不能拿來算位移。
pub const MIN_PLAYER_SECONDS: f64 = 0.5;
/// 辨識取樣起點到真的拿到結果之間隔太久，這段音的秒數已經對不上現在，寧可不學。
const MAX_ANCHOR_AGE_SECS: u64 = 30;
/// 正常翻唱大約落在 0.65～1.75 倍；超出這個範圍多半是認錯歌或播放器亂跳。
const MIN_RATE: f32 = 0.65;
const MAX_RATE: f32 = 1.75;
/// 至少三個、且前後相隔這麼多秒的辨識點，才敢估速度。
const MIN_RATE_SPAN_SECONDS: f64 = 18.0;
const FILE: &str = "offsets.txt";

/// 播放器每一幀報到的時間；只在記憶體裡，重開程式就重新累積。
struct Clock {
    title: String,
    artist: String,
    position: f64,
    playing: bool,
    at: Instant,
}

/// 一個辨識點：播放器當時第幾秒、辨識結果說這首歌播到第幾秒。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    player: f64,
    track: f64,
}

/// 曲內時間 = 速度 × 播放器時間 + 位移。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    pub scale: f32,
    pub offset_ms: i32,
}

impl Mapping {
    fn at(self, player_seconds: f32) -> f32 {
        (self.scale * player_seconds + self.offset_ms as f32 / 1000.0).max(0.0)
    }
}

impl Default for Mapping {
    fn default() -> Self {
        Self { scale: 1.0, offset_ms: 0 }
    }
}

static CLOCK: OnceLock<Mutex<Option<Clock>>> = OnceLock::new();
static PENDING: OnceLock<Mutex<Option<(Instant, f64)>>> = OnceLock::new();
static LAST_ANCHOR: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
/// 每首歌這次執行期間的辨識取樣；只放記憶體，不把半成品寫進使用者設定。
static SAMPLES: OnceLock<Mutex<HashMap<String, Vec<Point>>>> = OnceLock::new();
/// 同一個辨識結果只學一次；播放卡會把快取結果每輪重複送進來。
static LAST_CAPTURE: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

fn samples_slot() -> &'static Mutex<HashMap<String, Vec<Point>>> {
    SAMPLES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn last_capture_slot() -> &'static Mutex<HashMap<String, Instant>> {
    LAST_CAPTURE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn clock_slot() -> &'static Mutex<Option<Clock>> {
    CLOCK.get_or_init(|| Mutex::new(None))
}

fn pending_slot() -> &'static Mutex<Option<(Instant, f64)>> {
    PENDING.get_or_init(|| Mutex::new(None))
}

/// 播放器每一幀回報目前播到第幾秒；換歌或停止就清掉，免得拿上一首的秒數去對。
pub fn tick(title: &str, artist: &str, position: f64, playing: bool) {
    if title.trim().is_empty() {
        if let Ok(mut guard) = clock_slot().lock() {
            *guard = None;
        }
        return;
    }
    if let Ok(mut guard) = clock_slot().lock() {
        *guard = Some(Clock {
            title: title.to_string(),
            artist: artist.to_string(),
            position,
            playing,
            at: Instant::now(),
        });
    }
}

/// 認出歌的當下比對用：這段音的起點，播放器是第幾秒。
fn player_now() -> Option<f64> {
    let guard = clock_slot().lock().ok()?;
    let clock = guard.as_ref()?;
    if !clock.playing || clock.position < MIN_PLAYER_SECONDS {
        return None;
    }
    Some(clock.position + clock.at.elapsed().as_secs_f64())
}

/// 取樣結束時換算這段音在播放器上的起點。
/// 比「按下錄音前的時間」準：錄音裝置初始化常常晚幾百毫秒，直接用起點會把歌詞校正往前偏。
pub fn capture_start(listened_seconds: f32) -> Option<f64> {
    if !listened_seconds.is_finite() || listened_seconds <= 0.0 { return None; }
    player_now().map(|end| (end - listened_seconds as f64).max(0.0))
}

/// 取樣前先記一筆：之後辨識回來的「曲內起點秒數」就是對照這個時刻。
pub fn mark_capture() {
    let value = player_now().map(|seconds| (Instant::now(), seconds));
    if let Ok(mut guard) = pending_slot().lock() {
        *guard = value;
    }
}

/// 曲內秒數 ↔ 播放器秒數的差；不合理就回 None（不猜）。
pub fn resolved(track_seconds: f32, player_seconds: f64) -> Option<f32> {
    if !track_seconds.is_finite() || track_seconds <= 0.0 {
        return None;
    }
    if !player_seconds.is_finite() || player_seconds < MIN_PLAYER_SECONDS {
        return None;
    }
    let offset = track_seconds - player_seconds as f32;
    (offset.abs() <= MAX_OFFSET_SECONDS).then_some(offset)
}

/// 位移只在同一種播放來源之間通用：影片版（瀏覽器）與播放器版（曲內時間）本來就不該套同一個位移。
fn scope(source: &str) -> &'static str {
    if crate::smtc::is_browser_source(source) { "web" } else { "local" }
}

fn store_key(title: &str, artist: &str, source: &str) -> String {
    format!("{}@{}", crate::lyrics_library::key(title, artist), scope(source))
}

fn dir() -> PathBuf {
    crate::model::config_dir().join("lyrics")
}

fn parse(text: &str) -> HashMap<String, Mapping> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let Some(key) = parts.next() else { continue };
        let Some(first) = parts.next() else { continue };
        let Ok(first_value) = first.trim().parse::<f32>() else { continue };
        // 新格式：位移毫秒、速度；舊格式只有位移毫秒，速度視為 1。
        if let Some(rate) = parts.next() {
            let Ok(rate) = rate.trim().parse::<f32>() else { continue };
            if rate.is_finite() && (MIN_RATE..=MAX_RATE).contains(&rate) {
                map.insert(key.to_string(), Mapping { scale: rate, offset_ms: first_value.round() as i32 });
            }
        } else if first_value.is_finite() {
            map.insert(key.to_string(), Mapping { scale: 1.0, offset_ms: first_value.round() as i32 });
        }
    }
    map
}

fn read_from(dir: &Path) -> HashMap<String, Mapping> {
    std::fs::read_to_string(dir.join(FILE)).map(|text| parse(&text)).unwrap_or_default()
}

fn write_to(dir: &Path, map: &HashMap<String, Mapping>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut text = String::new();
    for key in keys {
        text.push_str(key);
        text.push('\t');
        text.push_str(&map[key].offset_ms.to_string());
        text.push('\t');
        text.push_str(&format!("{:.5}", map[key].scale));
        text.push('\n');
    }
    std::fs::write(dir.join(FILE), text)
}

struct Cache {
    loaded: bool,
    map: HashMap<String, Mapping>,
}

static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

fn cache() -> &'static Mutex<Cache> {
    CACHE.get_or_init(|| Mutex::new(Cache { loaded: false, map: HashMap::new() }))
}

fn stored(title: &str, artist: &str, source: &str) -> Option<Mapping> {
    if title.trim().is_empty() {
        return None;
    }
    let key = store_key(title, artist, source);
    let Ok(mut guard) = cache().lock() else { return None };
    if !guard.loaded {
        guard.map = read_from(&dir());
        guard.loaded = true;
    }
    guard.map.get(&key).copied()
}

/// 這首歌學到的位移（秒）；沒學過就是 0。
pub fn offset_seconds(title: &str, artist: &str, source: &str) -> f32 {
    stored(title, artist, source).map_or(0.0, |mapping| mapping.offset_ms as f32 / 1000.0)
}

/// 這首歌學到的速度比例；沒學過或一般原曲就是 1.0。
pub fn scale_ratio(title: &str, artist: &str, source: &str) -> f32 {
    stored(title, artist, source).map_or(1.0, |mapping| mapping.scale)
}

/// 把播放器時間換成歌詞檔的曲內時間。
/// 一般歌只差位移時就是 `播放器 + 位移`；翻唱／變速時再乘上速度比例，
/// 歌詞才不會前段正確、後段越拉越遠。
pub fn track_position(title: &str, artist: &str, source: &str, player_seconds: f32) -> f32 {
    if !player_seconds.is_finite() {
        return 0.0;
    }
    stored(title, artist, source)
        // 不把負值夾成 0：使用者把歌詞延後時，開頭會暫時落在 0 秒前，
        // 夾成 0 會讓第一句提前顯示。負值交給歌詞模組判定「尚未進場」。
        .map_or(player_seconds, |mapping| mapping.at(player_seconds))
}

/// 記住這首歌的對齊；回傳實際存進去的位移毫秒數。
pub fn remember(title: &str, artist: &str, source: &str, offset: f32) -> Option<i32> {
    remember_mapping(title, artist, source, Mapping { scale: 1.0, offset_ms: (offset * 1000.0).round() as i32 })
}

fn remember_mapping(title: &str, artist: &str, source: &str, mapping: Mapping) -> Option<i32> {
    if title.trim().is_empty()
        || !mapping.scale.is_finite()
        || !(MIN_RATE..=MAX_RATE).contains(&mapping.scale)
        || (mapping.offset_ms as f32 / 1000.0).abs() > MAX_OFFSET_SECONDS
    {
        return None;
    }
    let key = store_key(title, artist, source);
    let Ok(mut guard) = cache().lock() else { return None };
    if !guard.loaded {
        guard.map = read_from(&dir());
        guard.loaded = true;
    }
    guard.map.insert(key, mapping);
    let _ = write_to(&dir(), &guard.map);
    Some(mapping.offset_ms)
}

/// 忘掉這首歌的對齊（使用者手動歸零時用）。
pub fn forget(title: &str, artist: &str, source: &str) {
    if title.trim().is_empty() {
        return;
    }
    let key = store_key(title, artist, source);
    let Ok(mut guard) = cache().lock() else { return };
    if !guard.loaded {
        guard.map = read_from(&dir());
        guard.loaded = true;
    }
    guard.map.remove(&key);
    let _ = write_to(&dir(), &guard.map);
    if let Ok(mut samples) = samples_slot().lock() { samples.remove(&key); }
    if let Ok(mut captures) = last_capture_slot().lock() { captures.remove(&key); }
}

/// 同一個辨識結果會被播放卡每一輪沿用，不能每幀都重寫檔案；十秒最多校正一次。
const ANCHOR_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10);
/// 同一首歌保留最近幾次辨識取樣，取穩定的部分再寫入。
const SAMPLE_WINDOW: usize = 8;
/// 取樣彼此相差在這個範圍內，視為同一組可信值。
const SAMPLE_INLIER_MS: f64 = 0.6;
/// 新值跟已存對齊差不到這個量就不重寫，避免歌詞每幾秒微調一次。
const SAMPLE_SETTLE_MS: i32 = 300;
/// 速度變化小於這個量視為原曲的正常抖動，不另外存速度。
const RATE_SETTLE: f32 = 0.004;

/// 只用位移時的穩定值：剔除離群、要求至少兩筆共識。
fn pick_offset(points: &[Point], current: Option<Mapping>) -> Option<Mapping> {
    if points.is_empty() { return None; }
    let offsets: Vec<f64> = points.iter().map(|point| point.track - point.player).collect();
    let mut sorted = offsets.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = sorted[sorted.len() / 2];
    let inliers: Vec<f64> = offsets.iter().copied()
        .filter(|value| (value - median).abs() <= SAMPLE_INLIER_MS).collect();
    if points.len() >= 2 && inliers.len() < 2 { return None; }
    if inliers.is_empty() { return None; }
    if inliers.len() == 1 && current.is_some() { return None; }
    let average = inliers.iter().sum::<f64>() / inliers.len() as f64;
    let candidate = Mapping { scale: 1.0, offset_ms: (average * 1000.0).round() as i32 };
    if let Some(previous) = current {
        if (candidate.offset_ms - previous.offset_ms).abs() <= SAMPLE_SETTLE_MS
            && (candidate.scale - previous.scale).abs() < RATE_SETTLE
        {
            return None;
        }
    }
    Some(candidate)
}

/// 三個以上、且拉開時間的點才估速度；先做最小平方回歸，再剔除殘差過大的點重算。
fn pick_rate(points: &[Point], current: Option<Mapping>) -> Option<Mapping> {
    let mut usable: Vec<Point> = points.iter().copied()
        .filter(|point| point.player.is_finite() && point.track.is_finite())
        .collect();
    if usable.len() < 3 { return None; }
    usable.sort_by(|a, b| a.player.partial_cmp(&b.player).unwrap_or(std::cmp::Ordering::Equal));
    let span = usable.last()?.player - usable.first()?.player;
    if span < MIN_RATE_SPAN_SECONDS { return None; }
    if usable.len() > SAMPLE_WINDOW { usable.drain(..usable.len() - SAMPLE_WINDOW); }

    // 用兩兩斜率的中位數先抓骨幹：單一辨識錯歌的點不會把整條線拉歪。
    let mut slopes: Vec<f64> = Vec::new();
    for left in 0..usable.len() {
        for right in left + 1..usable.len() {
            let gap = usable[right].player - usable[left].player;
            if gap < 1.0 { continue; }
            let slope = (usable[right].track - usable[left].track) / gap;
            if slope.is_finite() && (MIN_RATE as f64..=MAX_RATE as f64).contains(&slope) {
                slopes.push(slope);
            }
        }
    }
    if slopes.len() < 2 { return None; }
    slopes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let robust_scale = slopes[slopes.len() / 2];

    let mut intercepts: Vec<f64> = usable.iter()
        .map(|point| point.track - robust_scale * point.player)
        .collect();
    intercepts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let robust_offset = intercepts[intercepts.len() / 2];
    if (robust_offset).abs() > MAX_OFFSET_SECONDS as f64 { return None; }

    let inliers: Vec<Point> = usable.iter().copied()
        .filter(|point| {
            let predicted = point.player * robust_scale + robust_offset;
            (predicted - point.track).abs() <= 2.5
        })
        .collect();
    if inliers.len() < 3 { return None; }
    let span = inliers.last()?.player - inliers.first()?.player;
    if span < MIN_RATE_SPAN_SECONDS { return None; }

    let fit = |points: &[Point]| -> Option<(f32, i32)> {
        let mean_player = points.iter().map(|point| point.player).sum::<f64>() / points.len() as f64;
        let mean_track = points.iter().map(|point| point.track).sum::<f64>() / points.len() as f64;
        let variance: f64 = points.iter().map(|point| (point.player - mean_player).powi(2)).sum();
        if variance < 1.0 { return None; }
        let covariance: f64 = points.iter()
            .map(|point| (point.player - mean_player) * (point.track - mean_track)).sum();
        let scale = (covariance / variance) as f32;
        let offset = (mean_track - scale as f64 * mean_player) * 1000.0;
        if !scale.is_finite() || !(MIN_RATE..=MAX_RATE).contains(&scale) { return None; }
        if !offset.is_finite() || (offset / 1000.0).abs() > MAX_OFFSET_SECONDS as f64 { return None; }
        Some((scale, offset.round() as i32))
    };
    let (mut scale, mut offset_ms) = fit(&inliers)?;
    // 速度只差不到半個百分點，就當成原曲：避免把 1.001 的抖動存成翻唱速度。
    if (scale - 1.0).abs() < RATE_SETTLE {
        scale = 1.0;
        let offsets: Vec<f64> = inliers.iter().map(|point| point.track - point.player).collect();
        let mut sorted = offsets;
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        offset_ms = (sorted[sorted.len() / 2] * 1000.0).round() as i32;
    }
    let candidate = Mapping { scale, offset_ms };
    if let Some(previous) = current {
        if (candidate.scale - previous.scale).abs() < RATE_SETTLE
            && (candidate.offset_ms - previous.offset_ms).abs() <= SAMPLE_SETTLE_MS
        {
            return None;
        }
    }
    Some(candidate)
}
fn pick_mapping(points: &[Point], current: Option<Mapping>) -> Option<Mapping> {
    // 樣本已經拉開到足以判斷變速時，就不退回固定位移：翻唱／變速若被硬當成位移，
    // 後段歌詞只會越跑越遠。只有樣本不足、還看不出速度時才先學固定位移。
    if points.len() >= 3 {
        if let (Some(first), Some(last)) = (
            points.iter().map(|point| point.player).reduce(f64::min),
            points.iter().map(|point| point.player).reduce(f64::max),
        ) {
            if last - first >= MIN_RATE_SPAN_SECONDS {
                return pick_rate(points, current);
            }
        }
    }
    pick_offset(points, current)
}

/// 用剛拿到的辨識結果校正這首歌：算出對齊、併入取樣、穩定後寫進本機並留一行診斷。
pub fn anchor(title: &str, artist: &str, source: &str, track_seconds: f32, captured: Instant, player_start: Option<f64>) -> Option<i32> {
    // 優先用「錄音結束時間 - 實際音訊長度」算出的取樣起點；沒有播放時鐘才退回錄音前記下的位置。
    let player_seconds = match player_start {
        Some(seconds) if seconds.is_finite() && seconds >= MIN_PLAYER_SECONDS => seconds,
        _ => {
            let pending = *pending_slot().lock().ok()?.as_ref()?;
            if pending.0.elapsed().as_secs() > MAX_ANCHOR_AGE_SECS { return None; }
            pending.1
        }
    };
    let key = store_key(title, artist, source);
    {
        let mut seen = last_capture_slot().lock().ok()?;
        if seen.get(&key).is_some_and(|last| *last == captured) { return None; }
        seen.insert(key.clone(), captured);
    }
    {
        let mut last = LAST_ANCHOR.get_or_init(|| Mutex::new(None)).lock().ok()?;
        if last.is_some_and(|at: Instant| at.elapsed() < ANCHOR_INTERVAL) { return None; }
        *last = Some(Instant::now());
    }
    resolved(track_seconds, player_seconds)?;
    let point = Point { player: player_seconds, track: track_seconds as f64 };
    let current = stored(title, artist, source);
    let (samples, candidate) = {
        let mut guard = samples_slot().lock().ok()?;
        let list = guard.entry(key.clone()).or_default();
        list.push(point);
        if list.len() > SAMPLE_WINDOW { let extra = list.len() - SAMPLE_WINDOW; list.drain(..extra); }
        let snapshot = list.clone();
        (snapshot.clone(), pick_mapping(&snapshot, current)?)
    };
    let ms = remember_mapping(title, artist, source, candidate)?;
    let line = format!(
        "對齊 {title} - {artist}：曲內 {track_seconds:.1}s、播放器 {player_seconds:.1}s → 速度 ×{:.3}、位移 {:+.2}s（取樣 {} 筆 {:?}）\n",
        candidate.scale, ms as f32 / 1000.0, samples.len(), samples
    );
    crate::resources::append_log(&crate::model::config_dir().join("diagnostics"), "lyric-sync.log", &line);
    Some(ms)
}

/// 歌詞播放時鐘：播放器回報會隨視窗焦點、採樣頻率改變，但歌詞不能跟著倒退或跳動。
/// 同一個歌名／歌手只前進不倒退；小幅落後的舊取樣視為噪聲，真正跳轉（超過三秒）才重設。
#[derive(Default)]
pub struct LyricClock {
    key: String,
    position: f64,
    at: Option<Instant>,
    playing: bool,
    duration: f64,
}

impl LyricClock {
    pub fn reset(&mut self) { *self = Self::default(); }

    pub fn observe(&mut self, key: &str, raw: f64, playing: bool, duration: f64) {
        self.observe_at(Instant::now(), key, raw, playing, duration);
    }

    fn observe_at(&mut self, now: Instant, key: &str, raw: f64, playing: bool, duration: f64) {
        let raw = if raw.is_finite() { raw.max(0.0) } else { 0.0 };
        let raw = if duration > 0.0 { raw.min(duration) } else { raw };
        if key.trim().is_empty() || !playing || !self.playing || self.at.is_none() || key != self.key {
            self.key = key.to_string(); self.position = raw; self.at = Some(now);
            self.playing = playing; self.duration = duration; return;
        }
        let elapsed = now.duration_since(self.at.unwrap()).as_secs_f64();
        let expected = self.position + elapsed;
        let expected = if duration > 0.0 { expected.min(duration) } else { expected };
        // 舊取樣小幅落後：維持時鐘自然前進，不把歌詞拉回去。
        // 真的往回跳（>3 秒）才當成使用者拖動進度條；往前跳同樣當成跳轉。
        let next = if raw < self.position - 3.0 || raw > expected + 2.5 { raw } else { raw.max(expected) };
        self.position = if duration > 0.0 { next.min(duration) } else { next };
        self.at = Some(now); self.playing = playing; self.duration = duration;
    }

    pub fn seconds(&self) -> f32 { self.seconds_at(Instant::now()) }

    fn seconds_at(&self, now: Instant) -> f32 {
        if !self.playing { return self.position as f32; }
        let elapsed = self.at.map_or(0.0, |at| now.duration_since(at).as_secs_f64());
        let seconds = self.position + elapsed;
        let seconds = if self.duration > 0.0 { seconds.min(self.duration) } else { seconds };
        seconds as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn point(player: f64, track: f64) -> Point { Point { player, track } }

    #[test]
    fn resolved_measures_the_gap_between_track_and_player() {
        // 影片有 20 秒前奏：畫面 45 秒時，歌其實唱到 25 秒。
        assert_eq!(resolved(25.0, 45.0), Some(-20.0));
        // 播放器慢半拍（藍牙延遲）：歌詞要往後挪。
        assert_eq!(resolved(30.5, 30.0), Some(0.5));
    }

    #[test]
    fn resolved_rejects_broken_samples() {
        assert!(resolved(0.0, 10.0).is_none(), "曲內位置 0 代表辨識沒給時間");
        assert!(resolved(10.0, 0.0).is_none(), "播放器沒時間軸時不能比");
        assert!(resolved(600.0, 10.0).is_none(), "差太多當成認錯歌");
        assert!(resolved(f32::NAN, 10.0).is_none());
    }

    #[test]
    fn mappings_round_trip_through_the_file() {
        let root = std::env::temp_dir().join(format!("kuidao-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut map = HashMap::new();
        map.insert(store_key("夢中的情話", "江蕙", "chrome.exe"), Mapping { scale: 1.0, offset_ms: -20000 });
        map.insert(store_key("最近", "李圣杰", "msedge.exe"), Mapping { scale: 1.045, offset_ms: 3200 });
        write_to(&root, &map).unwrap();
        let back = read_from(&root);
        assert_eq!(back, map, "速度與位移要原樣讀得回來");
        assert_eq!(parse("舊格式\t-12000\n").get("舊格式"), Some(&Mapping { scale: 1.0, offset_ms: -12000 }), "舊檔只有位移時速度視為 1");
        assert_eq!(parse("壞行\n另一行\t12\n").get("另一行"), Some(&Mapping { scale: 1.0, offset_ms: 12 }), "壞行要跳過，好行照收");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn video_and_player_offsets_stay_separate() {
        assert_eq!(store_key("稻香", "周杰倫", "chrome.exe"), store_key("稻香", "周杰倫", "msedge.exe"), "瀏覽器之間共用");
        assert_ne!(store_key("稻香", "周杰倫", "chrome.exe"), store_key("稻香", "周杰倫", "cloudmusic.exe"), "播放器不套用影片位移");
    }

    #[test]
    fn remember_ignores_impossible_offsets() {
        assert!(remember("", "江蕙", "chrome.exe", 3.0).is_none(), "沒有歌名不能存");
        assert!(remember("夢中的情話", "江蕙", "chrome.exe", 999.0).is_none(), "超過上限不存");
    }

    #[test]
    fn calibration_waits_for_two_matching_samples_before_moving_a_known_offset() {
        assert_eq!(pick_offset(&[point(10.0, 12.0)], None).map(|m| m.offset_ms), Some(2000), "第一次辨識就採用，不必等兩輪");
        assert_eq!(pick_offset(&[point(10.0, 12.0), point(11.0, 13.05)], None).map(|m| m.offset_ms), Some(2025), "兩次接近就平均，抖動不直接覆寫");
        assert_eq!(pick_offset(&[point(10.0, 12.0), point(11.0, 15.0)], None), None, "沒有共識寧可不學");
        assert_eq!(pick_offset(&[point(10.0, 12.0), point(11.0, 13.04), point(12.0, 15.1)], None).map(|m| m.offset_ms), Some(2020), "少數離群值要被剔除");
        assert_eq!(pick_offset(&[point(10.0, 12.0)], Some(Mapping { scale: 1.0, offset_ms: 1500 })), None, "已有位移時單次新取樣不能改");
        assert_eq!(pick_offset(&[point(10.0, 12.0), point(11.0, 13.05)], Some(Mapping { scale: 1.0, offset_ms: 1500 })).map(|m| m.offset_ms), Some(2025), "兩次一致才修正");
        assert_eq!(pick_offset(&[point(10.0, 12.0), point(11.0, 13.05)], Some(Mapping { scale: 1.0, offset_ms: 2000 })), None, "差距小於穩定門檻不重寫");
    }

    #[test]
    fn cover_tempo_is_learned_from_spread_out_anchors() {
        // 翻唱比原曲快 5%，且開頭多 3 秒：曲內 = 1.05 × 播放器 + 3。
        let points = [point(10.0, 13.5), point(50.0, 55.5), point(90.0, 97.5)];
        let mapping = pick_rate(&points, None).expect("三個分散的點應能估出速度");
        assert!((mapping.scale - 1.05).abs() < 0.001, "速度應為 1.05，實際 {}", mapping.scale);
        assert_eq!(mapping.offset_ms, 3000, "位移應為 3 秒");
        assert!((mapping.at(30.0) - 34.5).abs() < 0.01, "播放器 30 秒時歌詞應在 34.5 秒");
    }

    #[test]
    fn cover_tempo_ignores_one_bad_anchor_and_refuses_short_span() {
        let points = [point(10.0, 13.5), point(50.0, 55.5), point(90.0, 97.5), point(70.0, 90.0)];
        let mapping = pick_rate(&points, None).expect("離群點應被剔除");
        assert!((mapping.scale - 1.05).abs() < 0.002, "離群點不能把速度拉走");
        assert!(pick_rate(&[point(10.0, 13.5), point(13.0, 16.6), point(16.0, 19.8)], None).is_none(), "時間跨度太小不能估速度");
        assert!(pick_rate(&[point(10.0, 13.5), point(50.0, 55.5), point(90.0, 200.0)], None).is_none(), "點太少或太亂不硬估");
    }

    #[test]
    fn real_rnb_cover_samples_learn_the_slower_original_timeline() {
        // 使用者電腦上「一路向北 (R&B版)」的實際辨識點：播放器 6.3 秒對到原曲 6.4 秒，
        // 播放器 26.3 秒已對到原曲 39.1 秒。R&B 翻唱比原曲慢，速度約 1.63。
        let points = [point(6.3, 6.4), point(26.3, 39.1), point(26.5, 39.1)];
        let mapping = pick_rate(&points, None).expect("真實翻唱取樣應能估出速度");
        assert!((mapping.scale - 1.635).abs() < 0.02, "速度應約 1.63，實際 {}", mapping.scale);
        assert!((mapping.at(26.3) - 39.1).abs() < 0.2);
    }

    #[test]
    fn delayed_lyrics_before_the_first_line_stay_negative() {
        assert_eq!(track_position("Track", "Artist", "", -0.3), -0.3, "開頭延時要保留負值，不能夾成 0");
        assert_eq!(track_position("Track", "Artist", "", 0.6), 0.6);
    }

    #[test]
    fn a_cover_that_merely_starts_late_does_not_become_a_quarter_speed_song() {
        // 0.25 倍速已超出合理範圍，不能被存成速度；樣本跨度夠長時也不退回固定位移，
        // 否則整首歌會被一個假的起點位移帶走。
        let points = [point(0.6, 0.1), point(25.1, 6.32), point(24.9, 6.316)];
        assert!(pick_rate(&points, None).is_none(), "不合理的速度不能存");
        assert!(pick_mapping(&points, None).is_none(), "跨度足夠時不要硬存位移");
    }

    #[test]
    fn normal_song_stays_at_rate_one() {
        let points = [point(20.0, 19.2), point(60.0, 59.3), point(100.0, 99.2)];
        let mapping = pick_rate(&points, None).expect("一般歌曲也應有位移");
        assert_eq!(mapping.scale, 1.0, "速度抖動要收回 1.00");
        assert!((mapping.offset_ms as f32 / 1000.0 - (-0.7)).abs() < 0.2);
    }

    #[test]
    fn lyric_clock_does_not_go_back_when_a_stale_sample_arrives() {
        let start = Instant::now();
        let mut clock = LyricClock::default();
        clock.observe_at(start, "稻香\u{1f}周杰倫", 42.0, true, 240.0);
        assert!((clock.seconds_at(start + Duration::from_secs(1)) - 43.0).abs() < 0.01);
        // 切視窗後播放器回報同一個舊位置：時鐘照本機時間往前，不把歌詞拉回 42 秒。
        clock.observe_at(start + Duration::from_secs(1), "稻香\u{1f}周杰倫", 42.0, true, 240.0);
        assert!((clock.seconds_at(start + Duration::from_secs(1)) - 43.0).abs() < 0.01);
        assert!((clock.seconds_at(start + Duration::from_secs(2)) - 44.0).abs() < 0.01);
        clock.observe_at(start + Duration::from_secs(2), "稻香\u{1f}周杰倫", 44.5, true, 240.0);
        assert!((clock.seconds_at(start + Duration::from_secs(2)) - 44.5).abs() < 0.01);
        clock.observe_at(start + Duration::from_secs(3), "稻香\u{1f}周杰倫", 10.0, true, 240.0);
        assert!((clock.seconds_at(start + Duration::from_secs(3)) - 10.0).abs() < 0.01, "真正往回拖超過三秒才重設");
    }

    #[test]
    fn lyric_clock_resets_on_pause_song_change_and_seek_target() {
        let start = Instant::now();
        let mut clock = LyricClock::default();
        clock.observe_at(start, "A\u{1f}X", 30.0, true, 120.0);
        clock.observe_at(start + Duration::from_secs(2), "A\u{1f}X", 30.0, false, 120.0);
        assert!((clock.seconds_at(start + Duration::from_secs(5)) - 30.0).abs() < 0.01, "暫停不能繼續走");
        clock.observe_at(start + Duration::from_secs(5), "A\u{1f}X", 30.0, true, 120.0);
        assert!((clock.seconds_at(start + Duration::from_secs(6)) - 31.0).abs() < 0.01);
        clock.observe_at(start + Duration::from_secs(6), "B\u{1f}Y", 10.0, true, 120.0);
        assert!((clock.seconds_at(start + Duration::from_secs(6)) - 10.0).abs() < 0.01, "換歌要立即換到新歌位置");
    }
}
