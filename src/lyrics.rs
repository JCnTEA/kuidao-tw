//! 歌詞：按播放器與歌曲資訊匹配 QQ 音樂、網易雲及 LRCLIB，同步歌詞成功後緩存。

const MAX_TEXT:usize=1024*1024;
const MAX_LINES:usize=5000;
const MAX_LINE_TEXT:usize=8192;
fn rejected_lyrics()->Lyrics{crate::resources::REJECTED_DATA.fetch_add(1,std::sync::atomic::Ordering::Relaxed);Lyrics::default()}

/// 確認「所有來源都沒有同步歌詞」後記住 7 天，期間不再聯網；網路失敗不會寫入。
const NEGATIVE_TTL:std::time::Duration=std::time::Duration::from_secs(7*24*3600);
const TRACE_LIMIT:usize=24;

thread_local!{static TRACE:std::cell::RefCell<Vec<String>>=const{std::cell::RefCell::new(Vec::new())};}
/// 記錄本次查詞經過的步驟，只寫本機診斷日誌，便於定位「為什麼沒詞」。
fn trace(step:impl FnOnce()->String){
    TRACE.with(|trace|{let mut trace=trace.borrow_mut();if trace.len()<TRACE_LIMIT{trace.push(step());}});
}
fn take_trace()->Vec<String>{TRACE.with(|trace|std::mem::take(&mut *trace.borrow_mut()))}
fn outcome(result:&Result<Lyrics,FetchError>)->String{
    match result {
        Ok(lyrics) if lyrics.synced=>format!("同步{}行",lyrics.lines.len()),
        Ok(lyrics)=>format!("文字{}行",lyrics.lines.len()),
        Err(error)=>match error {FetchError::NotFound=>"未找到".into(),FetchError::IncompleteMetadata=>"資訊不完整".into(),FetchError::Unavailable(_)=>"網路失敗".into(),FetchError::InvalidResponse(_)=>"響應異常".into()},
    }
}

fn is_native_script(c:char)->bool {
    // 韓文音節與字母、日文假名：這類歌名對應的歌詞正文應以同一種文字為主。
    matches!(c,'\u{AC00}'..='\u{D7A3}'|'\u{1100}'..='\u{11FF}'|'\u{3130}'..='\u{318F}'|'\u{3040}'..='\u{30FF}')
}

/// 歌名是韓文或日文假名，歌詞正文卻幾乎全是拉丁字母：判定為羅馬音（音譯）版本。
/// 只看歌名不看歌手：韓國歌手唱英文歌（歌名是英文）時歌詞本來就是英文，不能誤判。
pub(crate) fn romanized(track:&str,lyrics:&Lyrics)->bool {
    if !track.chars().any(is_native_script){return false;}
    let (mut native,mut latin)=(0usize,0usize);
    for line in lyrics.lines.iter().filter(|line|!is_credit(&line.text)) {
        for c in line.text.chars() {
            if is_native_script(c){native+=1;} else if c.is_ascii_alphabetic(){latin+=1;}
        }
    }
    latin>=40 && native*20<native+latin
}

/// 歌詞不太可能是這首歌的原文：羅馬拼音版本，或是明顯另一種語言的翻譯版。
/// 呼叫端照舊可以拿它當備選，但不會存進快取或本機歌詞庫，下次仍會嘗試找原文。
pub(crate) fn wrong(track:&str,artist:&str,lyrics:&Lyrics)->bool {
    romanized(track,lyrics) || crate::lyrics_lang::mismatch(track,artist,lyrics).is_some()
}

/// 只有歌名、沒有歌手時（例如酷狗本機檔）用的版本。
pub(crate) fn wrong_title(track:&str,lyrics:&Lyrics)->bool {
    romanized(track,lyrics) || crate::lyrics_lang::mismatch(track,"",lyrics).is_some()
}

fn negative_path(path:&std::path::Path)->std::path::PathBuf {
    // 每次加入新的跨語言／歌手別名規則，就換一次副檔名，讓舊版寫下的「沒有歌詞」失效。
    // 0.6.78 的 No Reason 就是卡在舊記錄，明明網易雲有同步歌詞卻不再連網。
    path.with_extension("none3")
}
thread_local!{static SKIP_NEGATIVE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
/// 使用者手動點「重試」時，本線程的這次查詢跳過「近期已確認沒有歌詞」的記錄，真正重新聯網。
/// 查詢結束（含提前返回）後自動恢復，不影響之後的自動查詢。
struct SkipNegative(bool);
impl SkipNegative {fn set(on:bool)->Self {Self(SKIP_NEGATIVE.with(|skip|skip.replace(on)))}}
impl Drop for SkipNegative {fn drop(&mut self){SKIP_NEGATIVE.with(|skip|skip.set(self.0));}}

fn read_negative(path:&std::path::Path)->Option<Result<Lyrics,FetchError>> {
    use std::io::Read;
    if SKIP_NEGATIVE.with(|skip|skip.get()){trace(||"手動重試:跳過無歌詞記錄".into());return None;}
    let path=negative_path(path);
    let file=std::fs::File::open(&path).ok()?;
    let meta=file.metadata().ok()?;
    if meta.len()>MAX_TEXT as u64 || meta.modified().ok()?.elapsed().map_or(true,|age|age>NEGATIVE_TTL){return None;}
    let mut raw=String::new();file.take(MAX_TEXT as u64).read_to_string(&mut raw).ok()?;
    let lyrics=from_plain(&raw);
    Some(if lyrics.lines.is_empty(){Err(FetchError::NotFound)}else{Ok(lyrics)})
}
fn write_negative(path:&std::path::Path,plain:Option<&Lyrics>) {
    if let Some(parent)=path.parent(){if std::fs::create_dir_all(parent).is_err(){return;}}
    let raw=plain.map(|lyrics|lyrics.lines.iter().map(|line|line.text.as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
    let _=crate::model::atomic_write(&negative_path(path),raw.as_bytes());
}

#[derive(Clone, Debug)]
pub struct LyricsLine {
    pub t: f32,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Lyrics {
    pub lines: Vec<LyricsLine>,
    pub synced: bool,
}

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum FetchError {
    Unavailable(String),
    NotFound,
    InvalidResponse(String),
    IncompleteMetadata,
}
impl FetchError {
    pub fn label(&self)->&'static str {
        match self {
            Self::Unavailable(_)=>"暫未取得歌詞，請重試",
            Self::NotFound=>"未找到匹配歌詞",
            Self::InvalidResponse(_)=>"歌詞響應異常",
            Self::IncompleteMetadata=>"播放器未提供完整歌曲資訊",
        }
    }
}

impl Lyrics {
    /// 返回當前時間點應顯示的行號。
    pub fn index_at(&self, secs: f32) -> Option<usize> {
        self.lines.iter().rposition(|line|line.t<=secs)
    }

    /// 某一句的起訖時間；最後一句沒有下一條時，用歌曲總時長收尾，總時長未知則保留 4 秒。
    pub fn line_span(&self, index: usize, duration: f32) -> Option<(f32, f32)> {
        let start = self.lines.get(index)?.t;
        let end = self
            .lines
            .get(index + 1)
            .map(|line| line.t)
            .filter(|end| *end > start)
            .unwrap_or_else(|| if duration > start { duration } else { start + 4.0 });
        (end > start).then_some((start, end))
    }

    /// 導唱用：這一句已經唱到幾成（0..1）。暫停、跳轉都直接跟播放位置。
    pub fn line_progress(&self, index: usize, position: f32, duration: f32) -> Option<f32> {
        let (start, end) = self.line_span(index, duration)?;
        Some(((position - start) / (end - start)).clamp(0.0, 1.0))
    }
}

/// 這首歌是不是中文歌：用漢字佔比判斷，出現假名或韓文就不算（日韓原文交給翻譯處理）。
pub fn is_chinese_lyrics(lyrics:&Lyrics)->bool{
    let (mut han,mut latin)=(0usize,0usize);
    for line in &lyrics.lines {
        for c in line.text.chars() {
            if crate::zh::has_kana_or_hangul(c){return false;}
            if crate::zh::is_han(c){han+=1;} else if c.is_ascii_alphabetic(){latin+=1;}
        }
    }
    han>=4 && han*10>=(han+latin)*7
}

fn parse_time(tag: &str) -> Option<f32> {
    // mm:ss.xx 或 mm:ss:xx
    let mut parts = tag.split(':');
    let m: u32 = parts.next()?.trim().parse().ok()?;
    let rest = parts.next()?.trim();
    let seconds=match parts.next() {Some(fraction)=>format!("{rest}.{fraction}"),None=>rest.replace(',', ".")};
    if parts.next().is_some(){return None;}
    let s: f32 = seconds.parse().ok()?;
    if !s.is_finite() || !(0.0..60.0).contains(&s){return None;}
    Some(m as f32 * 60.0 + s)
}

pub fn parse_lrc(raw: &str) -> Lyrics {
    if raw.len()>MAX_TEXT{return rejected_lyrics();}
    let mut lines = Vec::new();
    let mut copied=0usize;
    for line in raw.lines() {
        let mut times = Vec::new();
        let mut text = line;
        while text.starts_with('[') {
            let start=0;
            let Some(end_rel) = text[start..].find(']') else { break };
            let end = start + end_rel;
            let tag = &text[start + 1..end];
            if let Some(t) = parse_time(tag) {
                times.push(t);
            } else if !times.is_empty() { break; }
            text = &text[end + 1..];
        }
        let body = text.trim();
        copied=copied.saturating_add(body.len().saturating_mul(times.len()));
        if body.len()>MAX_LINE_TEXT || copied>2*MAX_TEXT || lines.len()+times.len()>MAX_LINES{return rejected_lyrics();}
        if body.is_empty() && times.is_empty() {
            continue;
        }
        for t in times {
            lines.push(LyricsLine { t, text: body.to_string() });
        }
    }
    lines.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    let synced = !lines.is_empty();
    Lyrics { lines, synced }
}

#[test]
fn quality_lyrics_keep_brackets_in_the_actual_text() {
    let parsed=parse_lrc("[00:01.00]唱到[副歌]這裡\n[00:02.00][00:03.00]下一句");
    assert_eq!(parsed.lines[0].text,"唱到[副歌]這裡");
    assert_eq!(parsed.lines.len(),3);
}

/// 純文本沒有同步時間，保留正文但不偽造逐行時間戳。
pub fn from_plain(raw: &str) -> Lyrics {
    if raw.len()>MAX_TEXT || raw.lines().count()>MAX_LINES || raw.lines().any(|line|line.len()>MAX_LINE_TEXT){return rejected_lyrics();}
    let lines: Vec<LyricsLine> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| LyricsLine { t: 0.0, text: l.trim().to_string() })
        .collect();
    Lyrics { lines, synced: false }
}

#[path="soda_cache.rs"]
mod soda_cache;
#[path="kugou_cache.rs"]
pub(crate) mod kugou_cache;

pub fn is_soda(source:&str)->bool {matches!(source,"汽水音樂"|"汽水音樂") || source.to_ascii_lowercase().contains("sodamusic")}

/// 本機歌詞緩存的「版本」：檔案修改時間與大小都沒變時不必再完整讀取。目前只有汽水音樂的單檔案緩存可靠適用。
pub(crate) fn native_fingerprint(source:&str)->Option<(std::time::SystemTime,u64)> {
    if is_soda(source){return soda_cache::fingerprint();}
    None
}

pub(crate) fn read_native(source:&str,track:&str,artist:&str,duration:f64)->Option<Lyrics> {
    read_native_detail(source,track,artist,duration).ok()
}

/// 本機緩存讀取；未命中時給出原因，供診斷日誌使用。
pub(crate) fn read_native_detail(source:&str,track:&str,artist:&str,duration:f64)->Result<Lyrics,&'static str> {
    if source.to_ascii_lowercase().contains("kugou") {return kugou_cache::read(track,artist,duration).ok_or("未命中");}
    if is_soda(source) {
        let lyrics=parse_krc(&soda_cache::read_detail(track,artist,duration).map_err(|miss|miss.label())?);
        return if lyrics.synced {Ok(lyrics)}else{Err("快取歌詞無時間軸")};
    }
    Err("不支援本機讀取")
}

/// 後台本機輪詢（客戶端稍後才寫好歌詞）的結果單獨記一行，命中或放棄時各寫一次。
pub(crate) fn log_native(source:&str,track:&str,artist:&str,outcome:&str,elapsed:std::time::Duration) {
    if cfg!(test) {return;}
    let line=format!("{} {source} · {track} - {artist} → 本機輪詢:{outcome} 用時{}ms\n",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),elapsed.as_millis());
    crate::resources::append_log(&crate::model::config_dir().join("diagnostics"),"lyrics.log",&line);
}

/// 返回歌詞及是否仍需等待酷狗緩存；等待期間複用已有歌詞，不重複訪問在線服務。
pub fn fetch_for_display(source:&str,track:&str,artist:&str,duration:f64,song_id:Option<u64>,cached:Option<Lyrics>)->Result<(Lyrics,bool),FetchError>{
    fetch_for_display_with(source,track,artist,duration,song_id,cached,false)
}

/// `manual`：使用者手動重試，跳過近期「沒有歌詞」的記錄。網路失敗仍不會被記成沒有歌詞。
pub fn fetch_for_display_with(source:&str,track:&str,artist:&str,duration:f64,song_id:Option<u64>,cached:Option<Lyrics>,manual:bool)->Result<(Lyrics,bool),FetchError>{
    take_trace();
    let _skip=SkipNegative::set(manual);
    let started=std::time::Instant::now();
    let result=(||{
        if source.to_ascii_lowercase().contains("kugou"){
            if let Some(lyrics)=kugou_cache::read(track,artist,duration){trace(||"酷狗本機:命中".into());return Ok((lyrics,false));}
            trace(||"酷狗本機:無".into());
            return cached.map(Ok).unwrap_or_else(||fetch(track,artist,duration)).map(|lyrics|(lyrics,true));
        }
        #[cfg(windows)]
        if source.eq_ignore_ascii_case("bodian_pc.exe") {
            if let Some(lyrics)=song_id.and_then(crate::smtc::bodian::read_lyrics){trace(||"波點本機:命中".into());return Ok((lyrics,false));}
            return cached.map(Ok).unwrap_or_else(||fetch(track,artist,duration)).map(|lyrics|(lyrics,true));
        }
        #[cfg(windows)]
        if source.eq_ignore_ascii_case("kwmusic.exe") {
            if let Some(lyrics)=crate::smtc::kuwo::read_lyrics(track,artist){trace(||"酷我本機:命中".into());return Ok((lyrics,false));}
            return cached.map(Ok).unwrap_or_else(||fetch(track,artist,duration)).map(|lyrics|(lyrics,true));
        }
        fetch_for_source(source,track,artist,duration,song_id).map(|lyrics|(lyrics,false))
    })();
    let summary=outcome(&result.as_ref().map(|(lyrics,_)|lyrics.clone()).map_err(Clone::clone));
    let id=song_id.map(|id|format!(" ID={id}")).unwrap_or_default();
    let line=format!("{} {source} · {track} - {artist}{id} → {} → 結果:{summary} 用時{}ms\n",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
        take_trace().join(" → "),started.elapsed().as_millis());
    // 測試時不寫，免得把模擬數據混進使用者的真實診斷日誌。
    if !cfg!(test) {crate::resources::append_log(&crate::model::config_dir().join("diagnostics"),"lyrics.log",&line);}
    result
}

/// 原生緩存優先；未緩存的新歌仍可使用已有在線來源。
pub fn fetch_for_source(source:&str,track:&str,artist:&str,duration:f64,song_id:Option<u64>)->Result<Lyrics,FetchError> {
    // 瀏覽器的系統媒體資訊常把「歌手 - 歌名」整串放在標題，歌手欄卻是頻道名或「歌手 - Topic」。
    // 先依 YouTube 常見寫法拆出候選，再走一般歌詞來源；其他播放器不受影響。
    if crate::smtc::is_browser_source(source) {
        return fetch_browser(track,artist,duration);
    }
    if crate::smtc::is_kkbox(source) {
        return fetch_kkbox(track,artist,duration);
    }
    #[cfg(windows)]
    if source.eq_ignore_ascii_case("kwmusic.exe") {
        if let Some(lyrics)=crate::smtc::kuwo::read_lyrics(track,artist){trace(||"酷我本機:命中".into());return Ok(lyrics);}
    }
    #[cfg(windows)]
    if source.eq_ignore_ascii_case("bodian_pc.exe") {
        if let Some(lyrics)=song_id.and_then(crate::smtc::bodian::read_lyrics){trace(||"波點本機:命中".into());return Ok(lyrics);}
    }
    if source.to_ascii_lowercase().contains("qqmusic") {
        let common=cache_path(track,artist,duration);
        let path=common.parent().unwrap().join("qqmusic").join(common.file_name().unwrap());
        if let Some(lyrics)=read_cache(&path).filter(|lyrics|!wrong(track,artist,lyrics)){trace(||"本機快取:命中".into());return Ok(lyrics);}
        if let Some(remembered)=read_negative(&path){trace(||"近期已確認無同步歌詞".into());return remembered;}
        let preferred=fetch_qqmusic("https://c.y.qq.com",track,artist,duration);
        trace(||format!("QQ音樂:{}",outcome(&preferred)));
        if let Ok(lyrics)=&preferred {if lyrics.synced && !wrong(track,artist,lyrics) {write_cache(&path,lyrics);return preferred;}}
        let (fallback,failed)=fetch_online_detail(track,artist,duration,Skip::QqMusic);
        if !failed && matches!(&preferred,Ok(_)|Err(FetchError::NotFound)) && !fallback.as_ref().is_ok_and(|l|l.synced) {
            write_negative(&path,preferred.as_ref().ok().or(fallback.as_ref().ok()));
        }
        return match (preferred,fallback) {
            (_,Ok(lyrics)) if lyrics.synced=>Ok(lyrics),
            (Ok(lyrics),_)|(_,Ok(lyrics))=>Ok(lyrics),
            (Err(FetchError::NotFound),Err(error))|(Err(error),_)=>Err(error),
        };
    }
    if source.to_ascii_lowercase().contains("kugou"){
        if let Some(lyrics)=kugou_cache::read(track,artist,duration){return Ok(lyrics);}
    }
    if source.eq_ignore_ascii_case("cloudmusic.exe"){
        if let Some(id)=song_id.filter(|id|*id>0){
            let path=crate::model::config_dir().join("lyrics").join(format!("netease-{id}.lrc"));
            if let Some(lyrics)=read_cache(&path).filter(|lyrics|!wrong(track,artist,lyrics)){trace(||"本機快取:命中".into());return Ok(lyrics);}
            if let Some(remembered)=read_negative(&path){trace(||"近期已確認無同步歌詞".into());return remembered;}
            let by_id=fetch_netease_song("https://music.163.com",id);
            trace(||format!("網易雲按ID:{}",outcome(&by_id)));
            match by_id{
                Ok(lyrics) if lyrics.synced=>{write_cache(&path,&lyrics);return Ok(lyrics);}
                // 網易雲本身只有文本歌詞（「暫無自動滾動」）：不再重複搜網易雲，改到 QQ 音樂、LRCLIB 找同步版本。
                Ok(plain)=>{
                    let (other,failed)=fetch_online_detail(track,artist,duration,Skip::Netease);
                    if let Ok(lyrics)=&other {if lyrics.synced{if !wrong(track,artist,lyrics){write_cache(&path,lyrics);}return other;}}
                    if !failed{write_negative(&path,Some(&plain));}
                    return Ok(plain);
                }
                // 按 ID 取詞失敗（限流、斷網）時仍走搜尋，避免一次失敗就整首無詞。
                Err(_)=>{}
            }
        }
    }
    if is_soda(source) {
        match soda_cache::read_detail(track,artist,duration) {
            Ok(raw)=>{
                let lyrics=parse_krc(&raw);
                if lyrics.synced {trace(||"汽水本機:命中".into());return Ok(lyrics);}
                trace(||"汽水本機:無時間軸".into());
            }
            Err(miss)=>trace(||format!("汽水本機:{}",miss.label())),
        }
    }
    let primary=fetch(track,artist,duration);
    if primary.as_ref().is_ok_and(|lyrics|lyrics.synced){return primary;}
    match fetch_kkbox_only(track,artist,duration,&[]) {
        Ok(lyrics) if lyrics.synced=>{trace(||"其他播放器改用KKBOX:命中".into());Ok(lyrics)}
        Ok(lyrics)=>if primary.is_err(){Ok(lyrics)}else{primary},
        Err(_)=>primary,
    }
}

fn parse_krc(raw:&str)->Lyrics {
    if raw.len()>MAX_TEXT || raw.lines().count()>MAX_LINES/2{return rejected_lyrics();}
    static LINE_TAG:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static WORD_TAG:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    // 本機歌詞會被輪詢讀取，正則只編譯一次。
    let line_tag=LINE_TAG.get_or_init(||regex::Regex::new(r"^\[(\d+),(\d+)\]").unwrap());
    let word_tag=WORD_TAG.get_or_init(||regex::Regex::new(r"<\d+,\d+,\d+>").unwrap());
    let mut timed=Vec::new();
    for line in raw.lines() {
        let Some(c)=line_tag.captures(line) else{continue;};
        let (Ok(start),Ok(length))=(c[1].parse::<u32>(),c[2].parse::<u32>()) else{continue;};
        let Some(end)=start.checked_add(length).filter(|end|*end<=86_400_000) else{continue;};
        let text=word_tag.replace_all(&line[c.get(0).unwrap().end()..],"").trim().to_string();
        if text.len()>MAX_LINE_TEXT{return rejected_lyrics();}
        timed.push((start,end,text));
    }
    if timed.is_empty(){return parse_lrc(raw);}
    timed.sort_by_key(|line|line.0);
    let mut lines=Vec::new();
    for (i,(start,end,text)) in timed.iter().enumerate() {
        lines.push(LyricsLine{t:*start as f32/1000.0,text:text.clone()});
        // 短暫換氣保留上一句，只在至少 3 秒的間奏或尾奏清空歌詞。
        if end>start && timed.get(i+1).is_none_or(|next|next.0.saturating_sub(*end)>=3000) {
            lines.push(LyricsLine{t:*end as f32/1000.0,text:String::new()});
        }
    }
    Lyrics{synced:lines.iter().any(|line|!line.text.is_empty()),lines}
}

/// MixerBox 有時把整個播放清單頁名放進播放卡，而不是目前歌曲。
/// 這類標題不該直接拿去搜歌詞，必須先拆出「歌名 + 歌手」。
pub(crate) fn playlist_page_title(title:&str)->bool {
    let name=normalized(title);
    name.contains("播放清單") || name.contains("playlist")
        || name.contains("mixerboxoneplayer") || name.contains("oneapptoplaythemall")
        || name.contains("合輯")
}

/// 從 MixerBox／網頁播放清單標題取出目前歌曲。
/// 例：`合輯 - 《最近》李圣杰｜有些距離… 播放清單｜MixerBox OnePlayer`
/// 回傳 `(最近, 李圣杰)`；拆不出可靠的一組就回 None，寧可不用也不猜。
pub(crate) fn playlist_track_identity(title:&str)->Option<(String,String)> {
    if !playlist_page_title(title) {return None;}
    let text=title.trim();
    static QUOTED:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let quoted=QUOTED.get_or_init(||regex::Regex::new(r"《([^》]{1,80})》\s*([^|｜·•\r\n]{1,40})").unwrap());
    if let Some(caps)=quoted.captures(text) {
        let song=caps[1].trim().to_owned();
        let artist=clean_youtube_artist(&caps[2]);
        if !song.is_empty() && !artist.is_empty() {return Some((song,artist));}
    }
    // 另一種常見格式：`動態歌詞 | Lyrics - 合輯 - 李佳薇 - 甲乙丙丁『…』`。
    static TRIPLE:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let triple=TRIPLE.get_or_init(||regex::Regex::new(r"合輯\s*[-–—]\s*([^\-–—|｜『「《\r\n]{2,40})\s*[-–—]\s*([^『「|｜《\r\n]{2,80})").unwrap());
    if let Some(caps)=triple.captures(text) {
        let artist=clean_youtube_artist(&caps[1]);
        let song=youtube_part(&caps[2]);
        if !song.is_empty() && !artist.is_empty() {return Some((song,artist));}
    }
    None
}

/// 瀏覽器不會提供 YouTube 影片網址，Windows 播放卡只有歌名與頻道。
/// 這裡先把 YouTube／YouTube Music 常見的標題格式拆成「歌名 + 歌手」候選：
/// `歌手 - 歌名`、`歌名 - 歌手`、`歌手 '歌名' MV`、`歌手｜歌名｜專輯`，並去掉頻道綴字與影片標註。
fn clean_youtube_title(title:&str)->String {
    static SUFFIX:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static NOISE:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static PREFIX:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let suffix=SUFFIX.get_or_init(||regex::Regex::new(r"(?i)\s*[-–—|｜]\s*(?:youtube\s*music|youtube|mixerbox(?:\s*(?:oneplayer|one\s*player|player|music))?|mbplayer(?:\.com)?)\s*$").unwrap());
    let noise=NOISE.get_or_init(||regex::Regex::new(r"(?i)[\(\[（【][^\)\]）】]*(?:official|video|music\s+video|\bmv\b|m/v|\bpv\b|audio|lyric(?:s|\s+video)?|teaser|trailer|making|behind|hd|hq|4k|1080p?|60fps|1\s*hour|loop|full\s+album|performance|live(?:\s+ver(?:sion)?)?|cover|short\s+ver(?:sion)?|color\s*coded|nightcore|sped\s*up|remix|dance\s+practice|mixerbox(?:\s*(?:oneplayer|one\s*player|player|music))?|mbplayer(?:\.com)?|中字|字幕|歌詞|官方|高音質|完整版|搶先版|預告|現場|翻唱)[^\)\]）】]*[\)\]）】]").unwrap());
    let prefix=PREFIX.get_or_init(||regex::Regex::new(r"(?i)^\s*(?:\[(?:mv|m/v|官方|中字|歌詞)\]|\((?:mv|m/v|official\s+video|lyric\s+video)\))\s*").unwrap());
    let mut text=suffix.replace(title.trim(),"").into_owned();
    loop {
        let next=prefix.replace_all(&noise.replace_all(&text,""),"").trim().to_owned();
        if next==text || next.is_empty(){break;}
        text=next;
    }
    clean_title(&text)
}

fn clean_youtube_artist(artist:&str)->String {
    static TAIL:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let tail=TAIL.get_or_init(||regex::Regex::new(r"(?i)\s*(?:[-–—|｜]\s*)?(?:topic|主題|vevo|mixerbox(?:\s*(?:oneplayer|one\s*player|player|music))?|mbplayer(?:\.com)?|official(?:\s+(?:channel|music))?|官方頻道)\s*$").unwrap());
    let mut text=artist.trim().to_owned();
    loop {
        let next=tail.replace(&text,"").trim().to_owned();
        if next==text || next.is_empty() {break;}
        text=next;
    }
    if ["youtube","youtube music"].iter().any(|name|normalized(&text)==normalized(name)) {text.clear();}
    if normalized(&text).starts_with("mixerbox") || normalized(&text).starts_with("mbplayer") {text.clear();}
    text
}

fn youtube_channel_noise(artist:&str)->bool {
    let name=normalized(artist);
    ["youtube","youtubemusic","vevo","topic"].contains(&name.as_str())
        || name.starts_with("mixerbox") || name.starts_with("mbplayer")
}

fn youtube_part(text:&str)->String {
    text.trim().trim_matches(|c:char| c.is_whitespace() || "'\"‘’“”「」『』[]()（）【】-–—|｜:：".contains(c)).trim().to_owned()
}

fn youtube_parts(title:&str)->Vec<String> {
    static SEP:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let sep=SEP.get_or_init(||regex::Regex::new(r"\s*(?: - | – | — |\||｜|／|•|·)\s*").unwrap());
    let mut parts=sep.split(title).map(youtube_part).filter(|part|!part.is_empty()).collect::<Vec<_>>();
    parts.retain(|part|!["mv","officialvideo","officialmv","lyricvideo","lyrics","audio","hq","hd","4k",
        "1hour","loop","fullalbum","performance","live","cover","shortver","pv","colorcoded","nightcore"].contains(&normalized(part).as_str()));
    parts
}

fn push_hint(hints:&mut Vec<(String,String)>, seen:&mut Vec<(String,String)>, track:&str, artist:&str) {
    let (track,artist)=(youtube_part(track),youtube_part(artist));
    if track.is_empty() || artist.is_empty() || youtube_channel_noise(&artist) {return;}
    let mut variants=vec![artist.clone()];
    // 頻道常用「英文名 韓文名」並列；資料庫可能只收其中一個名字。純英文的多字藝名不拆，避免拆出 Dua／Lipa 這種單詞亂比對。
    let latin=artist.chars().any(|c|c.is_ascii_alphabetic());
    let cjk=artist.chars().any(|c|!c.is_ascii() && (crate::zh::is_han(c) || ('\u{ac00}'..='\u{d7a3}').contains(&c) || ('\u{3040}'..='\u{30ff}').contains(&c)));
    let tokens=artist.split_whitespace().filter(|token|token.chars().count()>=2).collect::<Vec<_>>();
    if latin && cjk && tokens.len()>1 {for token in tokens {let token=youtube_part(token);if token!=artist && !youtube_channel_noise(&token){variants.push(token);}}}
    for variant in variants {
        let key=(normalized(&track),normalized(&variant));
        if key.0.is_empty() || key.1.is_empty() || seen.contains(&key) {continue;}
        seen.push(key);hints.push((track.clone(),variant));
    }
}

/// 只產生少量、最可能的組合；每組仍會由歌名、歌手與長度嚴格比對，避免抓到翻唱或同歌手的別首歌。
pub(crate) fn youtube_lyric_hints(track:&str,artist:&str)->Vec<(String,String)> {
    let title=clean_youtube_title(track);
    let channel=clean_youtube_artist(artist);
    let mut hints=Vec::new();let mut seen=Vec::new();
    // 播放清單頁標題先拆成目前歌曲，不要拿整串清單名去比對。
    if let Some((song,artist))=playlist_track_identity(track) {push_hint(&mut hints,&mut seen,&song,&artist);}
    static BY:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let by=BY.get_or_init(||regex::Regex::new(r"(?i)^(.{2,90}?)\s+by\s+(.{2,60})$").unwrap());
    if let Some(caps)=by.captures(&title) {push_hint(&mut hints,&mut seen,&caps[1],&caps[2]);}
    static QUOTED:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let quoted=QUOTED.get_or_init(||regex::Regex::new(r#"(?s)^(.{2,80}?)\s*(?:[-–—|:：]\s*)?['"‘’“”『「]([^'"‘’“”』」]{2,100})['"‘’“”』」]"#).unwrap());
    if let Some(caps)=quoted.captures(&title) {
        push_hint(&mut hints,&mut seen,&caps[2],&caps[1]);
    }
    let parts=youtube_parts(&title);
    let channel_matches=|part:&str|!channel.is_empty() && normalized(part)==normalized(&channel);
    if parts.len()==1 && !channel.is_empty() {
        if let Some((left,right))=title.split_once([':','：']) {
            if channel_matches(&youtube_part(left)) {push_hint(&mut hints,&mut seen,&youtube_part(right),&youtube_part(left));}
        }
    }
    if parts.len()>=2 {
        // 常見的「歌手 - 歌名」：頻道就是左半時，歌名取右半最優先。
        if channel_matches(&parts[0]) && parts.len()>1 {push_hint(&mut hints,&mut seen,&parts[1],&parts[0]);}
        if channel_matches(&parts[1]) {push_hint(&mut hints,&mut seen,&parts[0],&parts[1]);}
        if parts.len()>=3 {push_hint(&mut hints,&mut seen,&parts[1],&parts[0]);}
        push_hint(&mut hints,&mut seen,&parts[0],&parts[1]);
        push_hint(&mut hints,&mut seen,&parts[1],&parts[0]);
        if parts.len()>=3 {
            // 「歌手｜歌名｜專輯」或「歌手 - 歌名 | 官方 MV」
            push_hint(&mut hints,&mut seen,&parts[1],&parts[2]);
            push_hint(&mut hints,&mut seen,&parts[2],&parts[1]);
        }
        if !channel.is_empty() {push_hint(&mut hints,&mut seen,&parts[1],&channel);}
    } else if !channel.is_empty() {
        push_hint(&mut hints,&mut seen,&title,&channel);
    }
    hints
}

fn browser_cache_path(track:&str,artist:&str,duration:f64)->std::path::PathBuf {
    let path=cache_path(track,artist,duration);
    let name=path.file_name().map_or_else(||"lyrics.lrc".into(),|name|name.to_os_string());
    path.parent().unwrap_or(std::path::Path::new(".")).join("browser").join(name)
}

/// 先查本機歌詞庫（鍵不含影片長度），命中就完全不必連網；抓到的每次都回寫，
/// 下次同一首歌（就算換了影片版本或來源）直接從這台電腦取。
fn fetch_browser(track:&str,artist:&str,duration:f64)->Result<Lyrics,FetchError> {
    if let Some(lyrics)=crate::lyrics_library::read(track,artist).filter(|lyrics|!wrong(track,artist,lyrics)) {
        trace(||"本機歌詞庫:命中".into());
        return Ok(lyrics);
    }
    let result=fetch_browser_sources(track,artist,duration);
    if let Ok(lyrics)=&result {if lyrics.synced && !wrong(track,artist,lyrics){crate::lyrics_library::save(track,artist,"browser",lyrics);}}
    result
}

/// 網頁播放器的搜尋身分：服務名（MixerBox／YouTube）只能當播放器，不能當歌手。
/// 清洗後歌手為空時，若原值本身就是服務名，保留空白讓來源用歌名搜尋；
/// 只有真正的歌手欄空白才回退原始字串。
fn browser_search_identity(track:&str,artist:&str)->(String,String) {
    let cleaned_track=clean_youtube_title(track);
    let search_track=if cleaned_track.trim().is_empty(){track.to_owned()}else{cleaned_track};
    let cleaned_artist=clean_youtube_artist(artist);
    let search_artist=if !cleaned_artist.trim().is_empty(){cleaned_artist}
        else if youtube_channel_noise(artist){String::new()}
        else{artist.to_owned()};
    (search_track,search_artist)
}

fn fetch_browser_sources(track:&str,artist:&str,duration:f64)->Result<Lyrics,FetchError> {
    let mut hints=youtube_lyric_hints(track,artist);
    // 頻道空白或只寫「YouTube」時，候選可能整組為空；這時不能直接判定資訊不足，
    // 仍要用清洗後的歌名本體查一輪，否則單段標題的影片會完全抓不到歌詞。
    if track.trim().is_empty() && hints.is_empty() {return Err(FetchError::IncompleteMetadata);}
    // 先用目錄正規名稱開路：YouTube 的頻道名、標題裝飾字常讓三家來源都對不上。
    if !cfg!(test) {
        if let Some((title,singer))=catalog_track(track,artist,duration) {
            if (title!=track.trim() || singer!=artist.trim()) && !hints.contains(&(title.clone(),singer.clone())) {
                trace(||format!("瀏覽器目錄正規化:{title} - {singer}"));
                hints.insert(0,(title,singer));
            }
        }
    }
    let path=browser_cache_path(track,artist,duration);
    if let Some(lyrics)=read_cache(&path).filter(|lyrics|!wrong(track,artist,lyrics)){crate::lyrics_library::save(track,artist,"browser-cache",&lyrics);trace(||"瀏覽器本機快取:命中".into());return Ok(lyrics);}
    let (search_track,search_artist)=browser_search_identity(track,artist);
    let (strict,failed)=fetch_with_sources_detail_hints(
        Some("https://music.163.com"),Some("https://c.y.qq.com"),Some("https://lrclib.net"),
        &search_track,&search_artist,duration,&hints);
    if failed {trace(||"瀏覽器:有來源失敗，結果可能不完整".into());}
    // 只有純文字先留住，後面若有同步版本就換掉。
    let mut plain:Option<Lyrics>=strict.as_ref().ok().filter(|lyrics|!lyrics.synced).cloned();
    if let Ok(lyrics)=&strict {
        if lyrics.synced && !wrong(track,artist,lyrics) {write_cache(&path,lyrics);return Ok(lyrics.clone());}
    }
    match fetch_kkbox_only(&search_track,&search_artist,duration,&hints) {
        Ok(lyrics)=>{
            trace(||format!("瀏覽器改用KKBOX:{}行",lyrics.lines.len()));
            if lyrics.synced && !wrong(track,artist,&lyrics){write_cache(&path,&lyrics);return Ok(lyrics);}
            if plain.is_none(){plain=Some(lyrics);}
        }
        Err(error)=>trace(||format!("瀏覽器KKBOX:{}",error.label())),
    }
    // YouTube 影片常有前奏、片尾或剪輯，時長和唱片版差超過門檻就整首落空。
    // 嚴格比對失敗後放寬時長再試一輪；歌名與歌手仍嚴格核對，避免抓到同歌手的別首歌。
    if duration>0.0 {
        trace(||"瀏覽器:放寬時長再比對".into());
        let (relaxed,_)=fetch_with_sources_detail_hints(
            Some("https://music.163.com"),Some("https://c.y.qq.com"),Some("https://lrclib.net"),
            &search_track,&search_artist,0.0,&hints);
        match relaxed {
            Ok(lyrics) if lyrics.synced=>{
                if !wrong(track,artist,&lyrics){write_cache(&path,&lyrics);}
                return Ok(lyrics);
            }
            Ok(lyrics)=>{if plain.is_none(){plain=Some(lyrics);}}
            Err(_)=>{}
        }
    }
    match plain {Some(lyrics)=>Ok(lyrics),None=>strict}
}

/// KKBOX：先用公開搜尋頁找到歌曲 crypt id，再從嵌入播放器取得短期 access token，
/// 最後呼叫 KKBOX 的 `/tracks/{id}/lyrics`。這條路徑不要求使用者登入，也不用自備 API 金鑰。
fn fetch_kkbox(track:&str,artist:&str,duration:f64)->Result<Lyrics,FetchError> {
    fetch_kkbox_impl(track,artist,duration,&[],true)
}

/// 只查 KKBOX、不再回頭查其他來源；給瀏覽器與其他播放器當後備用，避免重複往返。
fn fetch_kkbox_only(track:&str,artist:&str,duration:f64,hints:&[(String,String)])->Result<Lyrics,FetchError> {
    fetch_kkbox_impl(track,artist,duration,hints,false)
}

/// 公開 widget 的歌曲 id 只拿來換一顆短期權杖；權杖本身可同時查搜尋與歌詞。
/// 這樣不必先抓會被 WAF 擋下的歌曲頁，也能直接拿到 KKBOX 的正規搜尋結果。
const KKBOX_TOKEN_SEED:&str="CkBLTM6qnNz68F3iVQ";

fn kkbox_token_seed()->Option<String> {
    static CACHE:std::sync::OnceLock<std::sync::Mutex<Option<(String,u64)>>>=std::sync::OnceLock::new();
    let cache=CACHE.get_or_init(||std::sync::Mutex::new(None));
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    if let Ok(guard)=cache.lock() {
        if let Some((token,at))=guard.as_ref() {
            if now.saturating_sub(*at)<900 {return Some(token.clone());}
        }
    }
    for seed in [KKBOX_TOKEN_SEED,"8n6WTr6FMjx8RKg7R3","DX6CNUSSg_DL_T2vOY"] {
        if let Some(token)=kkbox_token(seed) {
            if let Ok(mut guard)=cache.lock() {*guard=Some((token.clone(),now));}
            return Some(token);
        }
    }
    None
}

fn fetch_kkbox_impl(track:&str,artist:&str,duration:f64,hints:&[(String,String)],allow_fallback:bool)->Result<Lyrics,FetchError> {
    let common=cache_path(track,artist,duration);
    let path=common.parent().unwrap_or(std::path::Path::new(".")).join("kkbox").join(common.file_name().unwrap());
    if let Some(lyrics)=read_cache(&path).filter(|lyrics|!wrong(track,artist,lyrics)){trace(||"KKBOX本機快取:命中".into());return Ok(lyrics);}
    if let Some(remembered)=read_negative(&path){trace(||"KKBOX近期已確認無同步歌詞".into());return remembered;}

    let mut queries=Vec::new();
    let mut seen_queries=Vec::new();
    for query in std::iter::once(format!("{} {}",track.trim(),artist.trim()))
        .chain(std::iter::once(track.trim().to_string()))
        .chain(hints.iter().flat_map(|(title,artist)|{
            title_variants(title).into_iter().map(move |variant|format!("{} {}",variant,artist.trim()))
        }))
        .chain(hints.iter().map(|(title,artist)|format!("{} {}",title.trim(),artist.trim())))
    {
        if !query.trim().is_empty() && !seen_queries.iter().any(|seen|seen==&query) {
            seen_queries.push(query.clone());
            queries.push(query);
        }
    }

    let api_token=kkbox_token_seed();
    let mut all=Vec::new();
    let mut seen_ids=Vec::new();
    if let Some(token)=api_token.as_ref() {
        for query in queries.iter().take(4) {
            let url=format!("https://api.kkbox.com/v1.1/search?q={}&type=track&territory=TW",urlencode(query));
            match request_json_auth(&url,"https://www.kkbox.com/tw/tc/",token) {
                Ok(json)=>{
                    let found=kkbox_api_candidates(&json);
                    trace(||format!("KKBOX API搜尋「{}」:{}筆",query,found.len()));
                    append_candidates(&mut all,&mut seen_ids,found);
                }
                Err(error)=>trace(||format!("KKBOX API搜尋「{}」:{}",query,error.label())),
            }
        }
    }

    // API 權杖失效或搜尋結果為空時，才退回公開搜尋頁。
    if all.is_empty() {
        for query in queries.iter().take(3) {
            let search_url=format!("https://www.kkbox.com/tw/tc/search?q={}&type=song",urlencode(query));
            match request_text(&search_url,"https://www.kkbox.com/tw/tc/") {
                Ok(html)=>{
                    let found=kkbox_candidates(&html);
                    trace(||format!("KKBOX搜尋「{}」:{}筆",query,found.len()));
                    append_candidates(&mut all,&mut seen_ids,found);
                }
                Err(error)=>trace(||format!("KKBOX搜尋「{}」:{}",query,error.label())),
            }
        }
    }

    let mut identities=title_identity_variants(track,artist);
    identities.extend(hints.iter().flat_map(|(title,artist)|title_identity_variants(title,artist)));
    identities.sort();identities.dedup();
    let candidates=kkbox_pick_for(all,&identities,track,duration);
    trace(||format!("KKBOX比對:{}筆可用",candidates.len()));
    trace(||format!("KKBOX比對:{}筆可用",candidates.len()));

    let mut last_error=None;
    for candidate in candidates.iter().take(4) {
        if !candidate.has_lyrics {continue;}
        let token=if let Some(token)=api_token.clone(){token}
            else if let Some(token)=kkbox_token(&candidate.id){token}
            else{last_error=Some(FetchError::Unavailable("KKBOX 播放器沒有提供取詞權杖".into()));continue;};
        let api=format!("https://api.kkbox.com/v1.1/tracks/{}/lyrics?territory=TW",candidate.id);
        match request_json_auth(&api,"https://www.kkbox.com/",&token) {
            Ok(json)=>{
                if let Some(lyrics)=kkbox_lyrics(&json) {
                    trace(||format!("KKBOX取詞:{}行",lyrics.lines.len()));
                    if lyrics.synced && !wrong(track,artist,&lyrics){write_cache(&path,&lyrics);}
                    return Ok(lyrics);
                }
                last_error=Some(FetchError::NotFound);
            }
            Err(error)=>{trace(||format!("KKBOX取詞:{}",error.label()));last_error=Some(error);}
        }
    }

    if !allow_fallback {
        return Err(last_error.unwrap_or(FetchError::NotFound));
    }
    // KKBOX 沒有這首歌、或權杖／API 被擋下時，仍走網易雲、QQ 音樂與 LRCLIB。
    // 用 KKBOX 自己比對到的正式歌名與署名當提示，避免在地化譯名在別家資料庫查不到。
    let mut fallback_hints=hints.to_vec();
    for candidate in candidates.iter().take(2) {
        if candidate.title.trim().is_empty(){continue;}
        let pair=(candidate.title.clone(),candidate.artist.clone());
        if !fallback_hints.contains(&pair){fallback_hints.push(pair);}
    }
    let fallback=fetch_with_sources_detail_hints(
        Some("https://music.163.com"),Some("https://c.y.qq.com"),Some("https://lrclib.net"),
        track,artist,duration,&fallback_hints).0;
    if matches!(&fallback,Err(FetchError::NotFound)){write_negative(&path,None);}
    match (&fallback,&last_error) {
        (Ok(lyrics),_)=>Ok(lyrics.clone()),
        (Err(FetchError::NotFound),Some(FetchError::Unavailable(message)))=>Err(FetchError::Unavailable(message.clone())),
        (Err(error),_)=>Err(error.clone()),
    }
}

#[derive(Clone,Debug)]
struct KkboxCandidate {
    id:String,
    title:String,
    artist:String,
    duration:f64,
    has_lyrics:bool,
}

fn kkbox_candidates(html:&str)->Vec<KkboxCandidate> {
    static BLOCK:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static ID:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static DURATION:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static HAS_LYRICS:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static TITLE:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static ARTIST:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let block=BLOCK.get_or_init(||regex::Regex::new(r"(?s)<song-li\b(.*?)</song-li>").unwrap());
    let id=ID.get_or_init(||regex::Regex::new(r#"data-id="([^"]+)""#).unwrap());
    let duration=DURATION.get_or_init(||regex::Regex::new(r#"data-duration="([^"]*)""#).unwrap());
    let has_lyrics=HAS_LYRICS.get_or_init(||regex::Regex::new(r#"data-lyrics="([^"]*)""#).unwrap());
    let title=TITLE.get_or_init(||regex::Regex::new(r#"slot="song-name"[^>]*title="([^"]*)""#).unwrap());
    let artist=ARTIST.get_or_init(||regex::Regex::new(r#"slot="artist-name"[^>]*title="([^"]*)""#).unwrap());
    block.captures_iter(html).filter_map(|row|{
        let body=&row[1];
        let id=id.captures(body).map(|c|c[1].to_string())?;
        let title=title.captures(body).map(|c|decode_html(&c[1]))?;
        let artist=artist.captures(body).map(|c|decode_html(&c[1])).unwrap_or_default();
        let duration=duration.captures(body).map(|c|kkbox_duration(&decode_html(&c[1]))).unwrap_or(0.0);
        let has_lyrics=has_lyrics.captures(body).is_some_and(|c|&c[1]=="true");
        Some(KkboxCandidate{id,title,artist,duration,has_lyrics})
    }).collect()
}

fn title_variants(title:&str)->Vec<String> {
    let cleaned=clean_title(title);
    let mut out=vec![cleaned.clone()];
    // 「歌手 ft. 合唱者 歌名」：最後一個連字號後面通常就是真正的歌名。
    let (_,guests)=split_feature(&cleaned);
    if !guests.is_empty() {
        if let Some((_,song))=guests.rsplit_once(['-','–','—']) {
            let song=song.trim();
            if song.chars().count()>=2 && song.chars().any(|c|c.is_ascii_alphabetic()) {out.push(song.to_string());}
        }
    }
    // 「愛著啊 AI CHAO A」：中文歌名後面接英文拼音，資料庫多半隻收中文那段。
    let cjk=cleaned.chars().take_while(|c|!c.is_ascii_alphabetic()).collect::<String>();
    let cjk=cjk.trim_matches(|c:char|c.is_whitespace()||"-–—|｜:：".contains(c)).trim().to_string();
    if cjk.chars().count()>=2 && cjk.chars().count()<cleaned.chars().count() {out.push(cjk);}
    out.sort();out.dedup();out
}

fn title_identity_variants(title:&str,artist:&str)->Vec<(String,Vec<String>)> {
    let mut out=Vec::new();
    for variant in title_variants(title) {
        let identity=song_identity(&variant,artist);
        if !out.contains(&identity) {out.push(identity);}
    }
    // 合唱標題把「主歌手 + 合唱者」放進歌手欄，歌名只取最後一段。
    let cleaned=clean_title(title);
    let (lead,guests)=split_feature(&cleaned);
    if !guests.is_empty() {
        if let Some((guest,song))=guests.rsplit_once(['-','–','—']) {
            if song.trim().chars().count()>=2 {
                let identity=song_identity(song.trim(),&format!("{lead}/{guest}"));
                if !out.contains(&identity) {out.push(identity);}
            }
        }
    }
    out
}

fn kkbox_pick(candidates:Vec<KkboxCandidate>,track:&str,artist:&str,duration:f64)->Vec<KkboxCandidate> {
    let identities=title_identity_variants(track,artist);
    kkbox_pick_for(candidates,&identities,track,duration)
}

fn kkbox_pick_for(candidates:Vec<KkboxCandidate>,identities:&[(String,Vec<String>)],track:&str,duration:f64)->Vec<KkboxCandidate> {
    let mut accepted=candidates.into_iter().filter_map(|candidate|{
        let diff=if duration>0.0&&candidate.duration>0.0{(candidate.duration-duration).abs()}else{0.0};
        // 台語歌、老歌與 MV 常有前奏或片尾，時長差拉到 30%／4 分鐘仍可接受；
        // 真正的防線是歌名與歌手署名，而不是秒數。
        if duration>0.0&&candidate.duration>0.0&&diff>(duration*0.30).max(240.0){return None;}
        let identity=song_identity(&candidate.title,&candidate.artist);
        let rank=identities.iter().filter_map(|played|{
            if played.1.is_empty()||played.0!=identity.0{return None;}
            if played.1==identity.1{Some(0)}
            else if credit_match(played,track,&identity,false){Some(1)}
            else if credit_match(played,track,&identity,true){Some(2)}
            else{None}
        }).min()?;
        Some((rank,diff,candidate))
    }).collect::<Vec<_>>();
    accepted.sort_by(|a,b|a.0.cmp(&b.0).then_with(||a.1.total_cmp(&b.1)));
    accepted.into_iter().map(|(_,_,candidate)|candidate).collect()
}

fn append_candidates(all:&mut Vec<KkboxCandidate>,seen:&mut Vec<String>,found:Vec<KkboxCandidate>) {
    for candidate in found {
        if !seen.iter().any(|id|id==&candidate.id) {
            seen.push(candidate.id.clone());
            all.push(candidate);
        }
    }
}

fn kkbox_api_candidates(json:&serde_json::Value)->Vec<KkboxCandidate> {
    let Some(rows)=json.pointer("/tracks/data").and_then(|value|value.as_array()) else{return Vec::new();};
    rows.iter().filter_map(|row|{
        let id=row.get("id").and_then(|value|value.as_str())?.to_string();
        let title=row.get("name").and_then(|value|value.as_str())?.to_string();
        let artist=row.pointer("/album/artist/name").and_then(|value|value.as_str())
            .or_else(||row.pointer("/artists/0/name").and_then(|value|value.as_str()))
            .unwrap_or_default().to_string();
        let duration=row.get("duration").and_then(|value|value.as_f64()).unwrap_or(0.0)/1000.0;
        Some(KkboxCandidate{id,title,artist,duration,has_lyrics:true})
    }).collect()
}

fn kkbox_duration(raw:&str)->f64 {
    let mut parts=raw.split(':');
    let (Some(minute),Some(second))=(parts.next(),parts.next()) else{return 0.0;};
    let (Ok(minute),Ok(second))=(minute.trim().parse::<f64>(),second.trim().parse::<f64>()) else{return 0.0;};
    minute*60.0+second
}

fn kkbox_token(id:&str)->Option<String> {
    let url=format!("https://widget.kkbox.com/v1/?id={id}&type=song");
    let html=request_text(&url,"https://www.kkbox.com/").ok()?;
    static TOKEN:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let token=TOKEN.get_or_init(||regex::Regex::new(r#"accessToken(?:&quot;|"):(?:&quot;|")([^"&<]+)"#).unwrap());
    token.captures(&html).map(|c|decode_html(&c[1])).filter(|token|!token.is_empty())
}

fn kkbox_lyrics(json:&serde_json::Value)->Option<Lyrics> {
    let full=json.get("full_text").and_then(|value|value.as_str())?;
    if full.trim().is_empty(){return None;}
    static LINE:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static TAG:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let line=LINE.get_or_init(||regex::Regex::new(r"^\[(\d{2}):(\d{2})\.(\d{2})[^\]]*\]").unwrap());
    let tag=TAG.get_or_init(||regex::Regex::new(r"<[^>]+>").unwrap());
    let mut lines=Vec::new();
    for raw in full.lines() {
        let Some(captures)=line.captures(raw) else{continue;};
        let (Ok(minute),Ok(second),Ok(centi))=(captures[1].parse::<u32>(),captures[2].parse::<u32>(),captures[3].parse::<u32>()) else{continue;};
        if second>=60||centi>=100{continue;}
        let text=tag.replace_all(&raw[captures.get(0).unwrap().end()..],"").trim().to_string();
        if text.is_empty() || ["作詞","作曲","編曲","演唱","原唱","製作人","監製"].iter().any(|label|text.starts_with(*label)){continue;}
        lines.push(LyricsLine{t:minute as f32*60.0+second as f32+centi as f32/100.0,text});
    }
    if lines.is_empty(){
        let plain=tag.replace_all(full,"").lines().map(str::trim).filter(|line|!line.is_empty()).collect::<Vec<_>>().join("\n");
        let lyrics=from_plain(&plain);
        return (!lyrics.lines.is_empty()).then_some(lyrics);
    }
    lines.sort_by(|a,b|a.t.total_cmp(&b.t));
    Some(Lyrics{synced:true,lines})
}

fn decode_html(raw:&str)->String {
    let mut text=raw.replace("&amp;","&").replace("&quot;","\"").replace("&#39;","'").replace("&lt;","<").replace("&gt;",">").replace("&nbsp;"," ");
    static NUM:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let num=NUM.get_or_init(||regex::Regex::new(r"&#(\d+);").unwrap());
    text=num.replace_all(&text,|c:&regex::Captures|{
        c[1].parse::<u32>().ok().and_then(char::from_u32).map(|c|c.to_string()).unwrap_or_default()
    }).to_string();
    text
}

fn request_text(url:&str,referer:&str)->Result<String,FetchError> {
    let response=ureq::get(url)
        .set("User-Agent",concat!("Kuidao/",env!("CARGO_PKG_VERSION")," (Windows)"))
        .set("Referer",referer)
        .set("Accept","text/html,application/xhtml+xml")
        .timeout(std::time::Duration::from_secs(5))
        .call()
        .map_err(|e|FetchError::Unavailable(e.to_string()))?;
    use std::io::Read;
    let mut text=String::new();
    response.into_reader().take((2*MAX_TEXT+1)as u64).read_to_string(&mut text).map_err(|e|FetchError::InvalidResponse(e.to_string()))?;
    if text.len()>2*MAX_TEXT{rejected_lyrics();return Err(FetchError::InvalidResponse("KKBOX 頁面超過大小上限".into()));}
    Ok(text)
}

fn request_json_auth(url:&str,referer:&str,token:&str)->Result<serde_json::Value,FetchError> {
    let response=ureq::get(url)
        .set("User-Agent",concat!("Kuidao/",env!("CARGO_PKG_VERSION")," (Windows)"))
        .set("Referer",referer)
        .set("Accept","application/json")
        .set("Authorization",&format!("Bearer {token}"))
        .timeout(std::time::Duration::from_secs(5))
        .call()
        .map_err(|e|FetchError::Unavailable(e.to_string()))?;
    use std::io::Read;
    let mut text=String::new();
    response.into_reader().take((2*MAX_TEXT+1)as u64).read_to_string(&mut text).map_err(|e|FetchError::InvalidResponse(e.to_string()))?;
    if text.len()>2*MAX_TEXT{rejected_lyrics();return Err(FetchError::InvalidResponse("KKBOX 歌詞響應超過大小上限".into()));}
    serde_json::from_str(&text).map_err(|e|FetchError::InvalidResponse(e.to_string()))
}

pub fn fetch(track: &str, artist: &str, duration_secs: f64) -> Result<Lyrics, FetchError> {
    fetch_online(track,artist,duration_secs,Skip::None)
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum Skip {None,Netease,QqMusic}

/// 通用在線查詢：網易雲 → QQ 音樂 → LRCLIB，任一來源有同步歌詞即返回；已查過的來源可跳過。
fn fetch_online(track:&str,artist:&str,duration_secs:f64,skip:Skip)->Result<Lyrics,FetchError> {
    fetch_online_detail(track,artist,duration_secs,skip).0
}

/// 第二個返回值：是否有來源失敗（結果可能不完整，調用方不應據此緩存「沒有歌詞」）。
fn fetch_online_detail(track:&str,artist:&str,duration_secs:f64,skip:Skip)->(Result<Lyrics,FetchError>,bool) {
    if track.trim().is_empty() || artist.trim().is_empty(){return (Err(FetchError::IncompleteMetadata),true);}
    let path=cache_path(track,artist,duration_secs);
    // 先看本機歌詞庫：同一個歌名＋歌手不分長度、不分來源，抓過一次就不再連網。
    if let Some(lyrics)=crate::lyrics_library::read(track,artist).filter(|lyrics|!wrong(track,artist,lyrics)){trace(||"本機歌詞庫:命中".into());return (Ok(lyrics),false);}
    // 舊版本可能緩存過羅馬音版本：忽略它重新查找原文。
    if let Some(lyrics)=read_cache(&path).filter(|lyrics|!wrong(track,artist,lyrics)){crate::lyrics_library::save(track,artist,"cache",&lyrics);trace(||"本機快取:命中".into());return (Ok(lyrics),false);}
    if let Some(remembered)=read_negative(&path){trace(||"近期已確認無同步歌詞".into());return (remembered,false);}
    let netease=(skip!=Skip::Netease).then_some("https://music.163.com");
    let qq=(skip!=Skip::QqMusic).then_some("https://c.y.qq.com");
    let (result,failed)=fetch_with_sources_detail(netease,qq,Some("https://lrclib.net"),track,artist,duration_secs);
    match &result {
        // 羅馬音版本照常顯示，但不緩存，下次仍嘗試找原文。
        Ok(lyrics) if lyrics.synced=>{if !wrong(track,artist,lyrics){write_cache(&path,lyrics);crate::lyrics_library::save(track,artist,"online",lyrics);}},
        // 每個來源都正常回應卻沒有同步歌詞，才記為「確認沒有」；有來源斷網或限流時下次照常重查。
        Ok(lyrics) if !failed=>write_negative(&path,Some(lyrics)),
        Err(FetchError::NotFound) if !failed=>write_negative(&path,None),
        _=>{}
    }
    (result,failed)
}

pub(crate) fn cache_path(track:&str,artist:&str,duration:f64)->std::path::PathBuf {
    let key=format!("{}|{}|{duration:.0}",normalized(track),normalized(artist));
    let hash=key.bytes().fold(14695981039346656037u64,|h,b|(h^b as u64).wrapping_mul(1099511628211));
    crate::model::config_dir().join("lyrics").join(format!("{hash:016x}.lrc"))
}

fn read_cache(path:&std::path::Path)->Option<Lyrics> {
    use std::io::Read;
    let file=std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len()>MAX_TEXT as u64{rejected_lyrics();return None;}
    let mut raw=String::new();file.take(MAX_TEXT as u64+1).read_to_string(&mut raw).ok()?;
    let lyrics=parse_lrc(&raw);
    (lyrics.synced && lyrics.lines.iter().any(|l|!l.text.is_empty())).then_some(lyrics)
}

fn write_cache(path:&std::path::Path,lyrics:&Lyrics) {
    if let Some(parent)=path.parent(){if std::fs::create_dir_all(parent).is_err(){return;}}
    let raw=lyrics.lines.iter().map(|line|format!("[{:02}:{:06.3}]{}\n",(line.t/60.0) as u32,line.t%60.0,line.text)).collect::<String>();
    let _=crate::model::atomic_write(path,raw.as_bytes());
}

#[cfg(test)]
fn fetch_with_sources(netease:Option<&str>,qq:Option<&str>,lrclib:Option<&str>,track:&str,artist:&str,duration:f64)->Result<Lyrics,FetchError> {
    fetch_with_sources_detail(netease,qq,lrclib,track,artist,duration).0
}

/// 電台、DJ、部分網頁播放器把「歌名 - 歌手」整個放進標題、歌手欄留空：拆成兩半，只拆唯一的一個分隔符。
pub(crate) fn split_title_artist(title:&str)->Option<(String,String)> {
    for separator in [" - "," – "," — "] {
        if title.matches(separator).count()!=1 {continue;}
        let (left,right)=title.split_once(separator)?;
        let (left,right)=(left.trim(),right.trim());
        if !left.is_empty() && !right.is_empty() {return Some((left.to_owned(),right.to_owned()));}
    }
    None
}

/// 去掉開頭的節目標註（【電台】、[DJ]）和結尾的版本標註（(DJ版)、（伴奏）、【現場】），只留歌名本體。
pub(crate) fn bare_title(title:&str)->String {
    static LEADING:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    static TRAILING:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let leading=LEADING.get_or_init(||regex::Regex::new(r"^\s*(?:【[^】]*】|\[[^\]]*\])\s*").unwrap());
    let trailing=TRAILING.get_or_init(||regex::Regex::new(r"\s*(?:\([^()]*\)|（[^（）]*）|\[[^\]]*\]|【[^】]*】)\s*$").unwrap());
    let mut text=title.trim().to_owned();
    loop {
        let next=trailing.replace(&leading.replace(&text,""),"").trim().to_owned();
        if next==text || next.is_empty() {return text;}
        text=next;
    }
}

/// Shazam 的搜尋索引本身走 Apple 目錄；用它把 Spotify 的譯名、縮短藝名還原成正式條目。
/// 只在候選唯一且長度幾乎相同時採用，避免把同歌手的其他作品套進來。
fn catalog_alias_from_items(items:&[serde_json::Value],track:&str,artist:&str,duration:f64)->Option<(String,String)> {
    let identity=song_identity(track,artist);
    let mut found:Vec<(String,String)>=Vec::new();
    for item in items {
        let (Some(name),Some(singer))=(item.get("trackName").and_then(|v|v.as_str()),item.get("artistName").and_then(|v|v.as_str())) else{continue;};
        let millis=item.get("trackTimeMillis").and_then(|v|v.as_f64()).unwrap_or_default();
        // 播放器沒有回報長度時仍可查目錄，但只在候選唯一時採用，避免抓到同歌手的其他版本。
        if millis<=0.0 || (duration>0.0 && (millis/1000.0-duration).abs()>1.5) {continue;}
        let candidate=song_identity(name,singer);
        if !translated_title_pair(&identity.0,&candidate.0) || !artist_alias_match(&identity,&candidate){continue;}
        found.push((name.to_owned(),singer.to_owned()));
    }
    found.sort();found.dedup();
    (found.len()==1).then(||found.remove(0))
}

fn catalog_alias(track:&str,artist:&str,duration:f64)->Option<(String,String)> {
    if track.trim().is_empty() || artist.trim().is_empty(){return None;}
    let url=format!("https://itunes.apple.com/search?term={}&entity=song&country=TW&limit=25",urlencode(&format!("{track} {artist}")));
    let result=request_json(&url,"https://itunes.apple.com").ok()?;
    catalog_alias_from_items(result.get("results")?.as_array()?,track,artist,duration)
}

/// 把播放器給的字串對回 Apple／Shazam 目錄的正式條目，當作查詞的「正規名稱」提示。
/// 與 `catalog_alias` 不同：不要求譯名成對、歌手也不要求完全一致，只要歌名對得上、
/// 時長接近、歌手互為別名即可；這樣 YouTube 頻道名、KKBOX 的「歌手／專輯」後綴、
/// Spotify 的縮寫藝名都能被還原，交給 LRCLIB 等來源精準命中。
fn catalog_track(track:&str,artist:&str,duration:f64)->Option<(String,String)> {
    if track.trim().is_empty(){return None;}
    static CACHE:std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String,Option<(String,String)>>>>=std::sync::OnceLock::new();
    let key=format!("{}|{}|{}",normalized(track),normalized(artist),(duration*10.0).round()as i64);
    let cache=CACHE.get_or_init(||std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(guard)=cache.lock() {if let Some(hit)=guard.get(&key){return hit.clone();}}
    let answer=catalog_track_lookup(track,artist,duration);
    if let Ok(mut guard)=cache.lock() {if guard.len()<200{guard.insert(key,answer.clone());}}
    answer
}

fn catalog_track_lookup(track:&str,artist:&str,duration:f64)->Option<(String,String)> {
    let term=if artist.trim().is_empty(){track.to_owned()}else{format!("{track} {artist}")};
    let url=format!("https://itunes.apple.com/search?term={}&entity=song&country=TW&limit=25",urlencode(&term));
    let result=request_json(&url,"https://itunes.apple.com").ok()?;
    catalog_track_from_items(result.get("results")?.as_array()?,track,artist,duration)
}

fn catalog_track_from_items(items:&[serde_json::Value],track:&str,artist:&str,duration:f64)->Option<(String,String)> {
    let played=song_identity(track,artist);
    let mut best:Option<(f64,String,String)>=None;
    for item in items {
        let (Some(name),Some(singer))=(item.get("trackName").and_then(|v|v.as_str()),item.get("artistName").and_then(|v|v.as_str())) else{continue;};
        let millis=item.get("trackTimeMillis").and_then(|v|v.as_f64()).unwrap_or_default();
        let candidate=song_identity(name,singer);
        if candidate.0.is_empty(){continue;}
        let title_matches=candidate.0==played.0
            || (candidate.0.chars().count()>=2 && played.0.chars().count()>=2
                && (candidate.0.contains(&played.0) || played.0.contains(&candidate.0)))
            || translated_title_pair(&played.0,&candidate.0);
        if !title_matches {continue;}
        if !played.1.is_empty() && !artist_alias_match(&played,&candidate) {
            // 目錄可能用英文名收中文歌（周杰倫→Jay Chou），這時只靠時長把關。
            let cross_script=!played.1.is_empty() && artist_script_pair(&played,&candidate)
                && duration>0.0 && millis>0.0 && (millis/1000.0-duration).abs()<=6.0;
            if !cross_script {continue;}
        }
        let delta=if duration>0.0 && millis>0.0 {(millis/1000.0-duration).abs()} else {0.0};
        // 目錄有精確秒數時要求接近，避免把同一歌手的另一首歌當成別名。
        if duration>0.0 && millis>0.0 && delta>(duration*0.05).max(6.0){continue;}
        if best.as_ref().is_none_or(|(kept,_,_)|delta<*kept) {best=Some((delta,name.to_owned(),singer.to_owned()));}
    }
    best.map(|(_,name,singer)|(name,singer))
}

/// 在線找詞：先按播放器給的歌名、歌手找；落空時再按兩種兜底各試一次——
/// 歌手為空時從標題裡拆出歌手（兩種順序），以及去掉節目 / 版本標註（只在有時長時，靠時長校驗避免套錯版本）。
/// 有來源斷網或限流時不再追加嘗試，免得一首歌放大成多倍請求。
fn fetch_with_sources_detail(netease:Option<&str>,qq:Option<&str>,lrclib:Option<&str>,track:&str,artist:&str,duration:f64)->(Result<Lyrics,FetchError>,bool) {
    fetch_with_sources_detail_hints(netease,qq,lrclib,track,artist,duration,&[])
}

fn fetch_with_sources_detail_hints(netease:Option<&str>,qq:Option<&str>,lrclib:Option<&str>,track:&str,artist:&str,duration:f64,hints:&[(String,String)])->(Result<Lyrics,FetchError>,bool) {
    let mut attempts:Vec<(String,String)>=Vec::new();
    let mut seen=Vec::new();
    for (title,singer) in hints {
        let key=(normalized(title),normalized(singer));
        if title.trim().is_empty() || singer.trim().is_empty() || seen.contains(&key) {continue;}
        seen.push(key);attempts.push((title.clone(),singer.clone()));
    }
    let base=(track.to_owned(),artist.to_owned());
    if !seen.contains(&(normalized(track),normalized(artist))) {attempts.push(base);}
    if artist.trim().is_empty() {
        if let Some((left,right))=split_title_artist(track) {attempts.push((left.clone(),right.clone()));attempts.push((right,left));}
    }
    let bare=bare_title(track);
    if duration>0.0 && bare!=track.trim() {attempts.push((bare,artist.to_owned()));}
    let mut best:Option<Result<Lyrics,FetchError>>=None;
    for (index,(title,singer)) in attempts.into_iter().enumerate() {
        if index>0 {trace(||format!("兜底:{title} - {}",if singer.is_empty(){"（無歌手）"}else{&singer}));}
        let (result,failed)=fetch_with_sources_once(netease,qq,lrclib,&title,&singer,duration);
        if failed || result.as_ref().is_ok_and(|lyrics|lyrics.synced) {return (result,failed);}
        // 純文本先留著，繼續找同步版本；都沒有時用第一份純文本。
        if best.as_ref().is_none_or(|kept|kept.is_err() && result.is_ok()) {best=Some(result);}
    }
    // 全部落空時再問一次 Shazam／Apple 目錄；測試不連外網。
    if !cfg!(test) {
        if let Some((title,singer))=catalog_alias(track,artist,duration) {
            trace(||format!("Shazam／Apple 目錄:{title} - {singer}"));
            let (result,failed)=fetch_with_sources_once(netease,qq,lrclib,&title,&singer,duration);
            if failed || result.as_ref().is_ok_and(|lyrics|lyrics.synced) {return (result,failed);}
            if best.as_ref().is_none_or(|kept|kept.is_err() && result.is_ok()) {best=Some(result);}
        }
    }
    (best.unwrap_or(Err(FetchError::NotFound)),false)
}

/// 按順序嘗試，命中同步歌詞立即停止；全部只有純文本時取第一個，網路類錯誤優先於「未找到」上報以便重試。
/// 第二個返回值表示是否有來源失敗（斷網、限流、響應異常），這時結果不能當作「確認沒有」緩存。
fn fetch_with_sources_once(netease:Option<&str>,qq:Option<&str>,lrclib:Option<&str>,track:&str,artist:&str,duration:f64)->(Result<Lyrics,FetchError>,bool) {
    let mut plain=None;
    let mut transliterated=None;
    let mut failure=None;
    let attempts:[(&str,Option<&str>,fn(&str,&str,&str,f64)->Result<Lyrics,FetchError>);3]=[("網易雲",netease,fetch_netease),("QQ音樂",qq,fetch_qqmusic),("LRCLIB",lrclib,fetch_from)];
    for (name,base,fetch) in attempts {
        let Some(base)=base else{continue;};
        let result=fetch(base,track,artist,duration);
        let off_language=result.as_ref().is_ok_and(|lyrics|lyrics.synced && wrong(track,artist,lyrics));
        let reason=result.as_ref().ok().and_then(|lyrics|crate::lyrics_lang::mismatch(track,artist,lyrics));
        trace(||format!("{name}:{}{}",outcome(&result),if off_language{format!("({})",reason.unwrap_or("非原文"))}else{String::new()}));
        match result {
            // 不是原文（羅馬拼音、中文翻譯）先留作備選，繼續向後面的來源找原文。
            Ok(lyrics) if off_language=>{if transliterated.is_none(){transliterated=Some(lyrics);}}
            Ok(lyrics) if lyrics.synced=>return (Ok(lyrics),failure.is_some()),
            Ok(lyrics)=>{if plain.is_none(){plain=Some(lyrics);}}
            Err(FetchError::NotFound)=>{}
            Err(error)=>{if failure.is_none(){failure=Some(error);}}
        }
    }
    let failed=failure.is_some();
    // 沒有原文同步歌詞時，羅馬音同步歌詞仍比純文本更有用（島上能逐句顯示）。
    if let Some(lyrics)=transliterated {return (Ok(lyrics),failed);}
    (match (plain,failure) {
        (Some(lyrics),_)=>Ok(lyrics),
        (None,Some(error))=>Err(error),
        (None,None)=>Err(FetchError::NotFound),
    },failed)
}

/// 播放器兩路來源（SMTC 與網易雲日誌）的歌名、歌手寫法可能不同：統一規範化後再比較是否同一首。
pub(crate) fn same_song(title:&str,artist:&str,other_title:&str,other_artist:&str)->bool {
    let (a,b)=(song_identity(title,artist),song_identity(other_title,other_artist));
    !a.0.is_empty() && a.0==b.0 && (a.1.is_empty() || b.1.is_empty() || a.1==b.1)
}

/// 同一會話裡前後兩次歌曲資訊的關係：`Some(true)` 同一首（歌手相同或一方為空），
/// `Some(false)` 同一首但署名有補全（如單人署名補全為合唱），`None` 不同歌曲。
pub(crate) fn song_relation(title:&str,artist:&str,other_title:&str,other_artist:&str)->Option<bool> {
    if same_song(title,artist,other_title,other_artist){return Some(true);}
    let (a,b)=(song_identity(title,artist),song_identity(other_title,other_artist));
    if a.0.is_empty() || a.0!=b.0 {return None;}
    let within=|x:&[String],y:&[String]|x.iter().all(|s|y.contains(s));
    (within(&a.1,&b.1) || within(&b.1,&a.1)).then_some(false)
}

fn normalized(text:&str)->String {
    text.chars().flat_map(char::to_lowercase).filter(|c|c.is_alphanumeric()).collect()
}

pub(super) fn artist_set(artist:&str)->Vec<String>{
    let mut parts=artist.split(['/', '、', ',', '，', '&', ';', '；', '(', '（', ')', '）']).map(normalized).filter(|s|!s.is_empty()).collect::<Vec<_>>();
    parts.sort();parts.dedup();parts
}

fn split_feature(text:&str)->(&str,&str) {
    static FEATURE:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let pattern=FEATURE.get_or_init(||regex::Regex::new(r"(?i)\b(?:feat(?:uring)?|ft)(?:\.\s*|\s+)([^()（）\[\]]+)[)）\]]?\s*$").unwrap());
    match pattern.captures(text) {
        Some(c)=>(text[..c.get(0).unwrap().start()].trim_end_matches([' ','(','（','[']),c.get(1).unwrap().as_str().trim()),
        None=>(text.trim(),""),
    }
}

/// 合唱署名可能位於歌名或歌手字段；只移動明確的署名，保留 Live、Remix 等版本資訊。
fn song_identity(title:&str,artist:&str)->(String,Vec<String>) {
    let cleaned=clean_title(title);
    let (title,guests)=split_feature(&cleaned);
    let (lead,featured)=split_feature(artist);
    let artists=if artist.trim().is_empty(){Vec::new()}else{artist_set(&format!("{lead}/{featured}/{guests}"))};
    (normalized(title),artists)
}

fn search_terms(track:&str,artist:&str)->(String,String) {
    (split_feature(&clean_title(track)).0.to_owned(),split_feature(artist).0.to_owned())
}

/// 候選的歌名和歌手是否對得上。`lead_only` 為假時要求歌手集合完全相同；
/// 為真時是嚴格匹配落空後的第二輪：播放器（如網易雲的系統媒體會話）常只上報主藝人，
/// 播放側只有一位歌手、歌名不含 feat 時，允許候選為包含這位主藝人的合唱署名（#202）。
fn credit_match(played:&(String,Vec<String>),track:&str,candidate:&(String,Vec<String>),lead_only:bool)->bool {
    if played.1.is_empty() || played.0!=candidate.0 {return false;}
    if !lead_only {return played.1==candidate.1;}
    played.1.len()==1 && split_feature(&clean_title(track)).1.is_empty() && candidate.1.contains(&played.1[0])
}

fn artist_alias_match(played:&(String,Vec<String>),candidate:&(String,Vec<String>))->bool {
    if played.1.is_empty() || candidate.1.is_empty(){return false;}
    // 播放器常只給主藝人的短名（Spotify 的「永彬」），資料庫則是完整藝名（「永彬Ryan.B」）。
    // 只在名稱互為前綴且至少兩個字時視為同一藝人，避免單字母縮寫亂配。
    played.1.iter().all(|name|name.chars().count()>=2 && candidate.1.iter().any(|other|
        name==other || other.starts_with(name.as_str()) || name.starts_with(other.as_str())))
}

fn translated_title_pair(played:&str,candidate:&str)->bool {
    let han=|text:&str|text.chars().any(crate::zh::is_han);
    let latin=|text:&str|text.chars().any(|c|c.is_ascii_alphabetic());
    han(played)!=han(candidate) && (han(played)&&latin(candidate) || latin(played)&&han(candidate))
}

/// 兩邊歌手一個是漢字名、一個是拉丁名（例如「周杰倫」與「Jay Chou」）。
/// 只拿來判斷目錄是否有另一種語言的寫法，呼叫端仍需用時長嚴格把關。
fn artist_script_pair(played:&(String,Vec<String>),candidate:&(String,Vec<String>))->bool {
    let han=|text:&str|text.chars().any(crate::zh::is_han);
    let latin=|text:&str|text.chars().any(|c|c.is_ascii_alphabetic());
    let (a,b)=(played.1.join(""),candidate.1.join(""));
    (han(&a)&&latin(&b)&&!latin(&a)) || (latin(&a)&&han(&b)&&!latin(&b))
}

fn netease_candidates(items:&[serde_json::Value],track:&str,artist:&str,duration:f64)->Vec<u64> {
    let title=normalized(track);
    let identity=song_identity(track,artist);
    let mut matches=Vec::new();
    for lead_only in [false,true] {
    if !matches.is_empty() {break;}
    for item in items {
        let Some(id)=item.get("id").and_then(|v|v.as_u64()) else{continue;};
        let name=item.get("name").and_then(|v|v.as_str()).unwrap_or_default();
        let exact=normalized(name)==title;
        let artists=item.get("artists").or_else(||item.get("ar")).and_then(|v|v.as_array());
        let Some(artists)=artists else{continue;};
        let names=artists.iter().filter_map(|a|a.get("name")?.as_str()).collect::<Vec<_>>().join("、");
        if !credit_match(&identity,track,&song_identity(name,&names),lead_only){continue;}
        let candidate_duration=item.get("duration").or_else(||item.get("dt")).and_then(|v|v.as_f64()).unwrap_or_default()/1000.0;
        let difference=if duration>0.0 {(candidate_duration-duration).abs()}else{0.0};
        if duration>0.0 && difference>(duration*0.03).max(10.0){continue;}
        matches.push((id,!exact,difference));
    }
    }
    if matches.is_empty() {
        // 部分華語歌在 Spotify 會用英文譯名（No Reason），網易雲仍是中文原名（沒有理由）。
        // 只在「歌手可辨識、長度幾乎相同、且全場只有一個候選」時採用，避免亂套同歌手的其他歌。
        // 播放器沒有回報長度時仍可比對，但同樣要求全場唯一。
        let mut translated=Vec::new();
        for item in items {
            let Some(id)=item.get("id").and_then(|v|v.as_u64()) else{continue;};
            let name=item.get("name").and_then(|v|v.as_str()).unwrap_or_default();
            let artists=item.get("artists").or_else(||item.get("ar")).and_then(|v|v.as_array());
            let Some(artists)=artists else{continue;};
            let names=artists.iter().filter_map(|a|a.get("name")?.as_str()).collect::<Vec<_>>().join("、");
            let candidate=song_identity(name,&names);
            if normalized(name)==title || !translated_title_pair(&identity.0,&candidate.0) || !artist_alias_match(&identity,&candidate){continue;}
            let candidate_duration=item.get("duration").or_else(||item.get("dt")).and_then(|v|v.as_f64()).unwrap_or_default()/1000.0;
            if duration>0.0 && (candidate_duration<=0.0 || (candidate_duration-duration).abs()>1.0) {continue;}
            translated.push(id);
        }
        translated.sort_unstable();translated.dedup();
        if translated.len()==1 {return translated;}
    }
    matches.sort_by(|a,b|a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)));
    matches.into_iter().map(|(id,_,_)|id).take(3).collect()
}

fn fetch_netease(base:&str,track:&str,artist:&str,duration:f64)->Result<Lyrics,FetchError> {
    let (query_title,query_artist)=search_terms(track,artist);
    let mut candidates=Vec::new();
    // 「歌名 歌手」搜不到時再只按歌名搜一次：多歌手、譯名歌手常讓組合關鍵詞落空，匹配仍校驗歌手和時長。
    for (i,query) in [format!("{query_title} {query_artist}"),query_title.clone()].into_iter().enumerate() {
        let url=format!("{base}/api/search/get/web?s={}&type=1&limit=30",urlencode(&query));
        let result=match request_json(&url,base){Ok(result)=>result,Err(error) if i==0=>return Err(error),Err(_)=>break};
        if result.get("code").and_then(|v|v.as_i64())!=Some(200){
            if i==0{return Err(FetchError::Unavailable("網易雲搜尋未成功".into()));}
            break;
        }
        let items=result.pointer("/result/songs").and_then(|v|v.as_array()).cloned().unwrap_or_default();
        candidates=netease_candidates(&items,track,artist,duration);
        if !candidates.is_empty(){break;}
    }
    let mut plain=None;
    let mut failure=FetchError::NotFound;
    for id in candidates {
        match fetch_netease_song(base,id){
            Ok(lyrics)if lyrics.synced=>return Ok(lyrics),
            Ok(lyrics)=>plain=Some(lyrics),
            Err(FetchError::NotFound)=>{},
            Err(error)=>failure=error,
        }
    }
    plain.ok_or(failure)
}

fn fetch_netease_song(base:&str,id:u64)->Result<Lyrics,FetchError>{
    let result=request_json(&format!("{base}/api/song/lyric?id={id}&lv=-1&kv=-1&tv=-1"),base)?;
    if result.get("code").and_then(|v|v.as_i64())!=Some(200){return Err(FetchError::Unavailable("網易雲取詞未成功".into()));}
    if result.get("nolyric").and_then(|v|v.as_bool())==Some(true) || result.get("uncollected").and_then(|v|v.as_bool())==Some(true){return Err(FetchError::NotFound);}
    let raw=result.pointer("/lrc/lyric").and_then(|v|v.as_str()).filter(|s|!s.trim().is_empty()).ok_or(FetchError::NotFound)?;
    Ok(lyrics_from_text(raw))
}

/// 署名行（作詞、作曲、製作等）不是歌詞，顯示端一律跳過；網易雲/QQ 的署名常寫成
/// 「作曲 : A/B」「作詞人Lyrics：A」「製作人Music Producer｜A」，分隔符不只冒號。
pub(crate) fn is_credit(text:&str)->bool {
    static CREDIT:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    CREDIT.get_or_init(||regex::Regex::new(r"^\s*(?:詞/曲|作詞人?|作曲人?|作詞Lyrics|作曲Composition|編曲人?|詞|曲|演唱|原唱|製作人?|監製人?|混音師?|母帶後期|母帶|和聲|吉他|貝斯|鼓|絃樂|錄音師?|出品人?|發行人?|作曲家|OP|SP|Lyrics?|Lyricist|Composer|Arranger|Producers?|Mixing|Mastering|Recording|Vocal|Guitar|Bass|Drums|Score)[A-Za-z ()/]{0,24}\s*[:：｜|]").unwrap()).is_match(text)
}

/// 網易雲「暫無自動滾動」的歌常只有作詞、作曲幾行帶時間，正文沒有時間戳；這種不能當同步歌詞，否則島上會一直停在署名行。
fn lyrics_from_text(raw:&str)->Lyrics {
    let lyrics=parse_lrc(raw);
    let body_timed=lyrics.lines.iter().any(|line|!line.text.trim().is_empty() && !is_credit(&line.text));
    if lyrics.synced && body_timed {return lyrics;}
    // 去掉行首時間標籤與網易雲的 JSON 署名行，保留可讀正文。
    let text=raw.lines().filter(|line|!line.trim_start().starts_with("{\"t\"")).map(|line|{
        let mut rest=line.trim_start();
        while rest.starts_with('[') {
            match rest.find(']') {Some(end) if parse_time(&rest[1..end]).is_some()=>rest=&rest[end+1..],_=>break}
        }
        rest
    }).collect::<Vec<_>>().join("\n");
    from_plain(&text)
}

fn qq_candidates(items:&[serde_json::Value],track:&str,artist:&str,duration:f64)->Vec<String> {
    // 統一字段後複用嚴格匹配，保留歌手、版本與時長約束。
    let candidates:Vec<_>=items.iter().enumerate().map(|(i,item)|serde_json::json!({
        "id":i,"name":item["songname"],"artists":item["singer"],
        "duration":item["interval"].as_f64().unwrap_or_default()*1000.0,
    })).collect();
    netease_candidates(&candidates,track,artist,duration).into_iter().filter_map(|i|
        items[i as usize]["songmid"].as_str().filter(|mid|!mid.is_empty() && mid.bytes().all(|b|b.is_ascii_alphanumeric())).map(str::to_owned)
    ).collect()
}

fn fetch_qqmusic(base:&str,track:&str,artist:&str,duration:f64)->Result<Lyrics,FetchError> {
    if track.trim().is_empty() || artist.trim().is_empty(){return Err(FetchError::IncompleteMetadata);}
    let (query_title,query_artist)=search_terms(track,artist);
    let query=urlencode(&format!("{query_title} {query_artist}"));
    let result=request_json_with_retry(&format!("{base}/soso/fcgi-bin/client_search_cp?w={query}&format=json&p=1&n=12"),"https://y.qq.com/",true)?;
    if result["code"].as_i64()!=Some(0){return Err(FetchError::Unavailable("QQ 音樂搜尋未成功".into()));}
    let items=result.pointer("/data/song/list").and_then(|v|v.as_array()).ok_or_else(||FetchError::InvalidResponse("QQ 音樂未返回歌曲列表".into()))?;
    let mut plain=None;
    let mut failure=FetchError::NotFound;
    for mid in qq_candidates(items,track,artist,duration) {
        let result=match request_json_with_retry(&format!("{base}/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={mid}&format=json&nobase64=1"),"https://y.qq.com/",true) {
            Ok(result)=>result,
            Err(error)=>{failure=error;continue;},
        };
        if result["code"].as_i64()!=Some(0){failure=FetchError::Unavailable("QQ 音樂取詞未成功".into());continue;}
        if let Some(raw)=result["lyric"].as_str().filter(|raw|!raw.trim().is_empty()) {
            let lyrics=lyrics_from_text(raw);
            if lyrics.synced{return Ok(lyrics);}
            if plain.is_none(){plain=Some(lyrics);}
        }
    }
    plain.ok_or(failure)
}

fn request_json(url:&str,referer:&str)->Result<serde_json::Value,FetchError> {
    request_json_with_retry(url,referer,false)
}

fn request_json_with_retry(url:&str,referer:&str,retry:bool)->Result<serde_json::Value,FetchError> {
    let request=ureq::get(url)
        .set("User-Agent",concat!("Kuidao/",env!("CARGO_PKG_VERSION")," (Windows)"))
        .set("Referer",referer)
        .set("Accept","application/json")
        .timeout(std::time::Duration::from_secs(5));
    let mut result=request.clone().call();
    // QQ 的偶發連線超時、網關錯誤只重試一次；拒絕訪問和無歌詞不重複請求。
    if retry && result.as_ref().is_err_and(|error|matches!(error,ureq::Error::Transport(_)|ureq::Error::Status(408|500|502|503|504,_))) {
        std::thread::sleep(std::time::Duration::from_millis(200));
        result=request.call();
    }
    let response=result.map_err(|e|FetchError::Unavailable(e.to_string()))?;
    use std::io::Read;
    let mut text=String::new();
    response.into_reader().take((2*MAX_TEXT+1)as u64).read_to_string(&mut text).map_err(|e|FetchError::InvalidResponse(e.to_string()))?;
    if text.len()>2*MAX_TEXT{rejected_lyrics();return Err(FetchError::InvalidResponse("歌詞響應超過大小上限".into()));}
    serde_json::from_str(&text).map_err(|e|FetchError::InvalidResponse(e.to_string()))
}

fn clean_title(track:&str)->String {
    static SUFFIX:std::sync::OnceLock<regex::Regex>=std::sync::OnceLock::new();
    let suffix=SUFFIX.get_or_init(||regex::Regex::new(r"(?i)\s*[\(\[（【]\s*(?:official(?:\s+music)?\s+(?:video|audio)|lyrics?|lyric\s+video)\s*[\)\]）】]").unwrap());
    suffix.replace_all(track,"").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fetch_from(base:&str,track:&str,artist:&str,duration_secs:f64)->Result<Lyrics,FetchError> {
    if track.trim().is_empty() {
        return Err(FetchError::NotFound);
    }
    let identity=song_identity(track,artist);
    let (query_title,query_artist)=search_terms(track,artist);
    let items=search(base,&query_title,&query_artist)?;
    lyrics_from_items(&lrclib_matches(items,track,&identity),track,duration_secs)
}

/// LRCLIB 候選：先要求歌手完全相同，沒有時再允許「播放器只報主藝人」的合唱署名。
fn lrclib_matches(items:Vec<serde_json::Value>,track:&str,identity:&(String,Vec<String>))->Vec<serde_json::Value> {
    let pick=|lead_only|items.iter().filter(|item|{
        let name=item.get("trackName").and_then(|v|v.as_str()).unwrap_or_default();
        let singer=item.get("artistName").and_then(|v|v.as_str()).unwrap_or_default();
        credit_match(identity,track,&song_identity(name,singer),lead_only)
    }).cloned().collect::<Vec<_>>();
    let strict=pick(false);
    if !strict.is_empty(){return strict;}
    let lead=pick(true);
    if !lead.is_empty(){return lead;}
    // 最後一輪：別名（「周杰倫 Official」對「周杰倫」）與跨語言藝名（「周杰倫」對「JAY CHOU」）。
    // 這一輪不再要求歌手字串相同，改由 `lyrics_from_items` 的時長容差把關。
    let identity_owned=identity.clone();
    items.into_iter().filter(|item|{
        let name=item.get("trackName").and_then(|v|v.as_str()).unwrap_or_default();
        let singer=item.get("artistName").and_then(|v|v.as_str()).unwrap_or_default();
        let candidate=song_identity(name,singer);
        let title_matches=candidate.0==identity_owned.0 || translated_title_pair(&identity_owned.0,&candidate.0);
        title_matches && (artist_alias_match(&identity_owned,&candidate) || artist_script_pair(&identity_owned,&candidate))
    }).collect()
}

fn search(base:&str,track:&str,artist:&str)->Result<Vec<serde_json::Value>,FetchError> {
    let strict=format!(
        "{base}/api/search?track_name={}&artist_name={}",
        urlencode(track),
        urlencode(artist)
    );
    // 歌手欄常和資料庫寫法不同（譯名、YouTube 頻道名、feat 署名、唱片公司後綴），
    // 精準查詢落空時改用 LRCLIB 的自由關鍵字檢索，才不會明明有詞卻回「找不到」。
    let keyword=format!("{base}/api/search?q={}",urlencode(&format!("{track} {artist}")));
    let title_only=format!("{base}/api/search?q={}",urlencode(track));
    let mut failure=None;
    let mut saw_empty=false;
    for url in [strict,keyword,title_only] {
        match request_json(&url,base) {
            Ok(arr)=>match arr.as_array() {
                Some(items) if !items.is_empty()=>return Ok(items.clone()),
                Some(_)=>{saw_empty=true;}
                None=>{failure.get_or_insert(FetchError::InvalidResponse("預期歌詞列表".into()));}
            },
            Err(error)=>{failure.get_or_insert(error);}
        }
    }
    // 後備查詢斷線不代表沒有歌詞：只要有一次查詢成功但結果為空，就照「未找到」處理，
    // 避免把可快取的缺詞變成每次重試的網路錯誤。
    if saw_empty {return Err(FetchError::NotFound);}
    match failure {Some(error)=>Err(error),None=>Err(FetchError::NotFound)}
}

fn lyrics_from_items(items:&[serde_json::Value],track:&str,duration_secs:f64)->Result<Lyrics,FetchError> {
    // LRCLIB 同一首韓文、日文歌常同時有原文和羅馬音版本：原文優先，其次時長更接近。
    let mut synced:Option<(Lyrics,(bool,f64))>=None;
    let mut plain:Option<(Lyrics,f64)>=None;
    for it in items {
        let d = it.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let score=if duration_secs>0.0{(d-duration_secs).abs()}else{0.0};
        if duration_secs>0.0 && d>0.0 && score>(duration_secs*0.03).max(10.0){continue;}
        if let Some(raw)=it.get("syncedLyrics").and_then(|v|v.as_str()) {
            let parsed=parse_lrc(raw);
            // 同一首歌常同時有原文與翻譯版：原文優先，其次才是時長接近。
            let rank=(wrong_title(track,&parsed),score);
            if !parsed.lines.is_empty() && synced.as_ref().is_none_or(|(_,s)|rank.0<s.0 || rank.0==s.0 && rank.1<s.1){synced=Some((parsed,rank));}
        }
        if let Some(raw)=it.get("plainLyrics").and_then(|v|v.as_str()).filter(|s|!s.trim().is_empty()) {
            if plain.as_ref().is_none_or(|(_,s)|score<*s){plain=Some((from_plain(raw),score));}
        }
    }
    synced.map(|(lyrics,_)|lyrics).or(plain.map(|(lyrics,_)|lyrics)).ok_or(FetchError::NotFound)
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn mixerbox_playlist_titles_yield_the_current_track(){
        assert_eq!(
            playlist_track_identity("合輯 - 《最近》李圣杰｜有些距离，连拥抱也无法弥补·Cinematic Dark R&B 女声翻唱 (Cover by RE:TUNE MUSIC) 播放清單｜MixerBox OnePlayer - 個人 - Microsoft Edge -"),
            Some(("最近".into(),"李圣杰".into()))
        );
        assert_eq!(
            playlist_track_identity("動態歌詞 | Lyrics - 合輯 - 李佳薇 - 甲乙丙丁『你我 怎麼兩清 怎麼忍心，怎麼做回甲乙丙丁。』"),
            Some(("甲乙丙丁".into(),"李佳薇".into()))
        );
        assert_eq!(playlist_track_identity("龙卷风 - 周杰伦"),None,"一般歌名不能被拆成清單");
        assert_eq!(playlist_track_identity("晴天"),None);
    }
    #[test]
    fn radio_style_titles_are_split_and_stripped_conservatively(){
        assert_eq!(split_title_artist("晴天 - 周杰倫"),Some(("晴天".into(),"周杰倫".into())));
        assert_eq!(split_title_artist("周杰倫 – 晴天"),Some(("周杰倫".into(),"晴天".into())));
        assert_eq!(split_title_artist("A - B - C"),None,"多個分隔符時不猜");
        assert_eq!(split_title_artist("Re-Make"),None,"連字元不是分隔符");
        assert_eq!(bare_title("【週末電台】晴天 (DJ版)"),"晴天");
        assert_eq!(bare_title("遙遠的她（Live）【現場】"),"遙遠的她");
        assert_eq!(bare_title("(沒有歌名)"),"(沒有歌名)","去掉後為空時保留原樣");
        assert_eq!(bare_title("晴天"),"晴天");
    }
    #[test]
    fn resource_network_and_disk_lyrics_have_input_limits(){
        let oversized="x".repeat(2*1024*1024+1);
        let (base,worker)=serve(vec![("200 OK",oversized)]);
        assert!(matches!(request_json(&base,&base),Err(FetchError::InvalidResponse(_))));worker.join().unwrap();
        let path=std::env::temp_dir().join(format!("daozai-large-lyrics-{}.lrc",std::process::id()));
        std::fs::write(&path,format!("[00:01]{}","x".repeat(MAX_TEXT))).unwrap();
        assert!(read_cache(&path).is_none());std::fs::remove_file(path).unwrap();
        assert!(from_plain(&"x\n".repeat(MAX_LINES+1)).lines.is_empty());
    }
    #[test]
    fn resource_lyrics_reject_oversized_input_and_timestamp_amplification(){
        assert!(parse_lrc(&format!("[00:01]{}","x".repeat(MAX_LINE_TEXT+1))).lines.is_empty());
        assert!(parse_lrc(&format!("[00:01]{}","字".repeat(400_000))).lines.is_empty());
        let raw=format!("{}{}","[00:01]".repeat(64),"x".repeat(64*1024));
        let lyrics=parse_lrc(&raw);
        assert!(lyrics.lines.iter().map(|line|line.text.len()).sum::<usize>()<=2*1024*1024,"重複時間戳不能成倍複製大段歌詞");
    }
    #[test]
    fn matching_unifies_featured_credits_across_sources_without_losing_versions() {
        for (title,artist,name,singers) in [
            ("Track (feat. Guest)","Artist","Track","Guest / Artist"),
            ("Track ft. Guest","Artist","Track (featuring Guest)","Artist"),
            ("Track ft.Guest","Artist","Track (feat. Guest)","Artist"),
            ("Track","Artist feat. Guest","Track","Artist、Guest"),
            ("Track (Live) [FEAT. Guest]","Artist","Track (Live)","Artist & Guest"),
        ] {
            let items=serde_json::json!([{"id":1,"name":name,"artists":[{"name":singers}],"duration":120000}]);
            assert_eq!(netease_candidates(items.as_array().unwrap(),title,artist,120.0),vec![1]);
            let rows=serde_json::json!([{"trackName":name,"artistName":singers,"duration":120,"syncedLyrics":"[00:01.00]正確歌詞"}]);
            let (base,worker)=serve(vec![("200 OK",rows.to_string())]);
            let result=fetch_from(&base,title,artist,120.0);
            worker.join().unwrap();assert!(result.unwrap().synced);
        }
        for (name,singers) in [("Track (Live)","Artist / Guest"),("Track","Cover / Guest"),("Track","Artist / Other"),("Track","Artist / Guest / Other")] {
            let items=serde_json::json!([{"id":1,"name":name,"artists":[{"name":singers}],"duration":120000}]);
            assert!(netease_candidates(items.as_array().unwrap(),"Track (feat. Guest)","Artist",120.0).is_empty());
        }
    }

    #[test]
    fn line_progress_follows_playback_position() {
        let lyrics=Lyrics{synced:true,lines:vec![
            LyricsLine{t:10.0,text:"一".into()},
            LyricsLine{t:14.0,text:"二".into()},
            LyricsLine{t:20.0,text:"三".into()},
        ]};
        assert_eq!(lyrics.line_progress(0,10.0,30.0),Some(0.0));
        assert_eq!(lyrics.line_progress(0,12.0,30.0),Some(0.5));
        assert_eq!(lyrics.line_progress(1,14.0,30.0),Some(0.0));
        assert_eq!(lyrics.line_progress(1,20.0,30.0),Some(1.0));
        // 最後一句用總時長收尾；提前跳到後面也不會超過 1。
        assert_eq!(lyrics.line_progress(2,25.0,30.0),Some(0.5));
        assert_eq!(lyrics.line_progress(2,99.0,30.0),Some(1.0));
        assert_eq!(lyrics.line_progress(9,1.0,30.0),None);
    }

    #[test]
    fn last_line_without_duration_keeps_a_four_second_window() {
        let lyrics=Lyrics{synced:true,lines:vec![LyricsLine{t:60.0,text:"尾".into()}]};
        assert_eq!(lyrics.line_span(0,0.0),Some((60.0,64.0)));
        assert_eq!(lyrics.line_progress(0,62.0,0.0),Some(0.5));
    }

    #[test]
    fn youtube_titles_are_reduced_to_song_and_artist_candidates() {
        let hints=youtube_lyric_hints("Artist - Song (Official Video) - YouTube","Artist - Topic");
        assert_eq!(hints.first().map(|(track,artist)|(track.as_str(),artist.as_str())),Some(("Song","Artist")));
        let hints=youtube_lyric_hints("TAEYEON 태연 'Weekend' MV","SMTOWN");
        assert_eq!(hints.first().map(|(track,artist)|(track.as_str(),artist.as_str())),Some(("Weekend","TAEYEON 태연")));
        let hints=youtube_lyric_hints("Song (Official Video)","Artist");
        assert_eq!(hints.first().map(|(track,artist)|(track.as_str(),artist.as_str())),Some(("Song","Artist")));
        let hints=youtube_lyric_hints("Artist | Song | Album - YouTube","Label Records");
        assert_eq!(hints.first().map(|(track,artist)|(track.as_str(),artist.as_str())),Some(("Song","Artist")));
    }

    #[test]
    fn youtube_noise_and_separators_are_handled() {
        // 長版、循環、直播、翻唱等標註不該被當成歌名的一部分。
        for (title,artist,expect) in [
            ("Artist - Song (1 Hour Loop) - YouTube","Artist - Topic",("Song","Artist")),
            ("Artist - Song [Live Performance]","YouTube",("Song","Artist")),
            ("Artist／Song｜Album - YouTube","Label Records",("Song","Artist")),
        ] {
            let hints=youtube_lyric_hints(title,artist);
            assert!(hints.iter().any(|pair|(pair.0.as_str(),pair.1.as_str())==expect),"{title} 應有 {expect:?}，實際 {hints:?}");
            // 標註詞不該殘留在歌名或歌手裡。
            assert!(hints.iter().all(|(track,artist)|{
                let text=format!("{} {}",track,artist).to_lowercase();
                !text.contains("hour") && !text.contains("loop") && !text.contains("performance") && !text.contains("official")
            }),"{title} 清洗後仍殘留標註：{hints:?}");
        }
    }

    #[test]
    fn song_by_artist_titles_are_split() {
        let hints=youtube_lyric_hints("Song by Artist","YouTube Music");
        assert_eq!(hints.first().map(|(track,artist)|(track.as_str(),artist.as_str())),Some(("Song","Artist")));
    }

    #[test]
    fn single_part_titles_still_get_a_hint_with_known_channel() {
        // 只有歌名、沒有分隔符時，頻道名就是歌手。
        let hints=youtube_lyric_hints("晴天 (Official Video)","周杰倫");
        assert_eq!(hints.first().map(|(track,artist)|(track.as_str(),artist.as_str())),Some(("晴天","周杰倫")));
    }

    #[test]
    fn mixerbox_service_names_never_become_the_search_artist() {
        for (title,artist,track) in [
            ("晴天","MixerBox OnePlayer","晴天"),
            ("晴天 - MixerBox","MixerBox","晴天"),
            ("晴天 [MixerBox OnePlayer]","MixerBox","晴天"),
            ("晴天 (Official Video)","mbplayer.com","晴天"),
        ] {
            let (search_track,search_artist)=browser_search_identity(title,artist);
            assert_eq!(search_track,track,"{title} 的歌名清洗不正確");
            assert!(search_artist.is_empty(),"{title} / {artist} 的服務名不能當歌手：{search_artist}");
            let hints=youtube_lyric_hints(title,artist);
            assert!(hints.iter().all(|(_,singer)|!singer.to_lowercase().contains("mixerbox")
                && !singer.to_lowercase().contains("mbplayer")),"{title} 的歌詞候選仍帶服務名：{hints:?}");
        }
    }

    #[test]
    fn browser_hints_are_tried_before_the_raw_title() {
        let rows=serde_json::json!([{
            "trackName":"Song","artistName":"Artist","duration":120,
            "syncedLyrics":"[00:01.00]正確歌詞"
        }]).to_string();
        let (base,worker)=serve(vec![("200 OK",rows)]);
        let (result,_)=fetch_with_sources_detail_hints(
            None,None,Some(&base),"Artist - Song - YouTube","Artist - Topic",120.0,
            &[("Song".into(),"Artist".into())]
        );
        worker.join().unwrap();
        assert!(result.unwrap().synced);
    }

    #[test]
    #[ignore]
    fn live_browser_youtube_lyrics_candidates() {
        for (title,artist,duration) in [
            ("TAEYEON 태연 'Weekend' MV","SMTOWN",201.0),
            ("周杰倫 - 晴天 (Official Video) - YouTube","周杰倫",269.0),
            ("Dua Lipa - Levitating (Official Video) - YouTube","Dua Lipa - Topic",203.0),
        ] {
            let hints = youtube_lyric_hints(title,artist);
            println!("{title} / {artist} → {hints:?}");
            match fetch_browser(title,artist,duration) {
                Ok(lyrics)=>println!("  命中 {} 行 synced={} 首行={:?}",lyrics.lines.len(),lyrics.synced,lyrics.lines.first().map(|line|line.text.as_str())),
                Err(error)=>println!("  失敗 {error:?}"),
            }
        }
    }

    #[test]
    fn online_candidates_continue_after_one_lyric_request_fails() {
        let search=serde_json::json!({"code":200,"result":{"songs":[
            {"id":1,"name":"Track","artists":[{"name":"Artist"}],"duration":120000},
            {"id":2,"name":"Track","artists":[{"name":"Artist"}],"duration":120000}
        ]}}).to_string();
        let lyric=serde_json::json!({"code":200,"lrc":{"lyric":"[00:01.00]正確歌詞"}}).to_string();
        let (base,worker)=serve(vec![("200 OK",search),("403 Forbidden",String::new()),("200 OK",lyric)]);
        let result=fetch_netease(&base,"Track","Artist",120.0);
        assert!(result.unwrap().synced);worker.join().unwrap();
        let search=serde_json::json!({"code":0,"data":{"song":{"list":[
            {"songmid":"first","songname":"Track","singer":[{"name":"Artist"}],"interval":120},
            {"songmid":"second","songname":"Track","singer":[{"name":"Artist"}],"interval":120}
        ]}}}).to_string();
        let lyric=serde_json::json!({"code":0,"lyric":"[00:01.00]正確歌詞"}).to_string();
        for failure in [("403 Forbidden",String::new()),("200 OK",r#"{"code":-1}"#.into())] {
            let (base,worker)=serve(vec![("200 OK",search.clone()),failure,("200 OK",lyric.clone())]);
            let result=fetch_qqmusic(&base,"Track","Artist",120.0);
            assert!(result.unwrap().synced);worker.join().unwrap();
        }
    }

    #[test]
    fn qq_featured_artist_in_title_completes_primary_artist_metadata() {
        let title="溯 (Reverse)feat. 馬吟吟";
        let items=serde_json::json!([
            {"songmid":"correct","songname":title,"singer":[{"name":"CORSAK胡夢周"},{"name":"馬吟吟"}],"interval":192},
            {"songmid":"cover","songname":title,"singer":[{"name":"其他歌手"},{"name":"馬吟吟"}],"interval":192},
            {"songmid":"extra","songname":title,"singer":[{"name":"CORSAK胡夢周"},{"name":"馬吟吟"},{"name":"其他歌手"}],"interval":192},
            {"songmid":"long","songname":title,"singer":[{"name":"CORSAK胡夢周"},{"name":"馬吟吟"}],"interval":230}
        ]);
        for artist in ["CORSAK胡夢周","CORSAK胡夢周 / 馬吟吟"] {
            assert_eq!(qq_candidates(items.as_array().unwrap(),title,artist,192.0),vec!["correct"]);
        }
        assert!(qq_candidates(items.as_array().unwrap(),title,"",192.0).is_empty());
        assert!(qq_candidates(items.as_array().unwrap(),"溯 (Reverse)feat. 馬吟吟 (Live)","CORSAK胡夢周",192.0).is_empty());
    }

    #[test]
    #[ignore="按需驗證使用者回饋的合唱歌曲，只輸出同步狀態和行數"]
    fn live_qq_featured_track() {
        let lyrics=fetch_qqmusic("https://c.y.qq.com","溯 (Reverse)feat. 馬吟吟","CORSAK胡夢周",192.0).unwrap();
        assert!(lyrics.synced && lyrics.lines.len()>10);
        assert!(lyrics.index_at(150.0)>lyrics.index_at(30.0));
        println!("同步歌詞 {} 行，時間軸正常",lyrics.lines.len());
    }

    #[test]
    fn qq_matching_rejects_wrong_artist_version_duration_and_invalid_id() {
        let items=serde_json::json!([
            {"songmid":"wrongartist","songname":"Track","singer":[{"name":"Cover"}],"interval":215},
            {"songmid":"live","songname":"Track (Live)","singer":[{"name":"Artist"}],"interval":215},
            {"songmid":"long","songname":"Track","singer":[{"name":"Artist"}],"interval":300},
            {"songmid":"bad&id=1","songname":"Track","singer":[{"name":"Artist"}],"interval":215},
            {"songmid":"correct","songname":"Track","singer":[{"name":"Artist"}],"interval":215}
        ]);
        assert_eq!(qq_candidates(items.as_array().unwrap(),"Track","Artist",215.0),vec!["correct"]);
    }

    #[test]
    fn qq_fetch_handles_synced_missing_and_unavailable_lyrics() {
        let search=serde_json::json!({"code":0,"data":{"song":{"list":[{"songmid":"testMID","songname":"Track","singer":[{"name":"Artist"}],"interval":215}]}}}).to_string();
        for (code,raw,expected) in [(0,"[00:01.00]第一句\n[00:05.00]第二句",0),(0,"",1),(-1,"",2)] {
            let lyric=serde_json::json!({"code":code,"lyric":raw}).to_string();
            let (base,worker)=serve(vec![("200 OK",search.clone()),("200 OK",lyric)]);
            let result=fetch_qqmusic(&base,"Track","Artist",215.0);
            match expected {0=>assert!(result.unwrap().synced),1=>assert_eq!(result.unwrap_err(),FetchError::NotFound),_=>assert!(matches!(result,Err(FetchError::Unavailable(_))))}
            worker.join().unwrap();
        }
    }

    #[test]
    #[ignore="按需驗證使用者回饋的 QQ 音樂歌曲，只輸出同步狀態和行數"]
    fn live_qq_reported_track() {
        let lyrics=fetch_for_source("QQMusic.exe","蘭香如故","葉炫清",215.0,None).unwrap();
        assert!(lyrics.synced && lyrics.lines.len()>10);
        assert!(lyrics.index_at(105.0)>lyrics.index_at(52.0));
        println!("QQ 音樂：同步歌詞 {} 行，時間軸正常",lyrics.lines.len());
    }

    #[test]
    #[ignore="繞過歌詞快取，驗證 QQ 線上搜尋及取詞"]
    fn live_qq_uncached_tracks() {
        for (track,artist,duration) in [("Gotcha","鷺卓",153.0),("不死鳥","霍尊",265.772),("蘭香如故","葉炫清",215.0)] {
            let start=std::time::Instant::now();
            let result=fetch_qqmusic("https://c.y.qq.com",track,artist,duration);
            println!("{track}: {:.2}s {:?}",start.elapsed().as_secs_f64(),result.as_ref().map(|lyrics|(lyrics.synced,lyrics.lines.len())));
            assert!(result.unwrap().synced);
        }
    }

    #[test]
    fn qq_recovers_from_a_transient_search_failure() {
        let search=serde_json::json!({"code":0,"data":{"song":{"list":[{"songmid":"testMID","songname":"Track","singer":[{"name":"Artist"}],"interval":215}]}}}).to_string();
        let lyric=serde_json::json!({"code":0,"lyric":"[00:01.00]第一句\n[00:05.00]第二句"}).to_string();
        let (base,worker)=serve(vec![("502 Bad Gateway",String::new()),("200 OK",search),("200 OK",lyric)]);
        let result=fetch_qqmusic(&base,"Track","Artist",215.0).unwrap();
        assert!(result.synced);assert_eq!(result.lines.len(),2);
        worker.join().unwrap();
    }

    #[test]
    fn qq_timeout_retries_once_and_permanent_errors_stay_errors() {
        use std::{io::{Read,Write},net::TcpListener,time::Duration};
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let url=format!("http://{}",listener.local_addr().unwrap());
        let worker=std::thread::spawn(move||{
            let (mut stalled,_)=listener.accept().unwrap();
            let mut buffer=[0;4096];stalled.read(&mut buffer).unwrap();
            // 保持第一條連線不響應，第二次請求才返回，真實覆蓋五秒讀取超時。
            let (mut recovered,_)=listener.accept().unwrap();
            recovered.read(&mut buffer).unwrap();
            write!(recovered,"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
        });
        let started=std::time::Instant::now();
        assert!(request_json_with_retry(&url,&url,true).is_ok());
        assert!(started.elapsed()<Duration::from_secs(8));worker.join().unwrap();
        for responses in [vec![("503 Service Unavailable",String::new());2],vec![("403 Forbidden",String::new())]] {
            let (base,worker)=serve(responses);
            assert!(matches!(request_json_with_retry(&base,&base,true),Err(FetchError::Unavailable(_))));
            worker.join().unwrap();
        }
    }

    #[test]
    #[ignore="需要本機酷狗已快取這兩首歌的原生歌詞，用於復現跨來源時間戳偏差"]
    fn live_kugou_uses_native_timestamps(){
        for (title,artist,duration,text,expected) in [("一生有你","水木年華",258.951,"因為夢見你離開",22.991f32),("口是心非","張雨生",292.673,"口是心非",65.434f32)]{
            let lyrics=super::fetch_for_source("kugou",title,artist,duration,None).unwrap();
            let line=lyrics.lines.iter().find(|line|line.text==text).unwrap();
            assert!((line.t-expected).abs()<0.002,"{title} 應跟隨酷狗原生時間戳：實際 {}，原生 {expected}",line.t);
            println!("{title} 原生歌詞時間戳校驗透過：{expected:.3}s");
        }
    }
    use super::*;

    #[test]
    fn soda_source_accepts_traditional_name(){
        assert!(is_soda("汽水音樂"));
        assert!(is_soda("汽水音樂"));
        assert!(is_soda("SodaMusic.exe"));
        assert!(!is_soda("spotify"));
    }

    #[test]
    #[ignore="需要本機酷狗已快取《誰伴我闖蕩》，校驗實際短停頓"]
    fn live_kugou_short_pause_stays_on_previous_line() {
        let (l,waiting)=fetch_for_display("kugou","誰伴我闖蕩","BEYOND",0.0,None,None).unwrap();
        assert!(!waiting,"應使用酷狗原生歌詞");
        for t in [28.434,29.164,29.863] {
            assert_eq!(l.lines[l.index_at(t).unwrap()].text,"前面是那方誰伴我闖蕩");
        }
        assert_eq!(l.lines[l.index_at(29.864).unwrap()].text,"沿路沒有指引若我走上");
    }

    #[test]
    fn krc_short_gaps_hold_previous_line_without_changing_timing() {
        for gap in [20,390,1037,1984,2126,2999] {
            let next=3000+gap;
            let l=parse_krc(&format!("[1000,2000]<0,2000,0>上一句\n[{next},2000]<0,2000,0>下一句"));
            let next=next as f32/1000.0;
            assert!(l.index_at(0.9).is_none());
            for t in [3.0,3.0+gap as f32/2000.0,next-0.001] {
                assert_eq!(l.lines[l.index_at(t).unwrap()].text,"上一句","{gap} 毫秒的行間空隙應保留上一句");
            }
            assert_eq!(l.lines[l.index_at(next).unwrap()].text,"下一句");
            assert_eq!(l.lines[l.index_at(next+2.0).unwrap()].text,"");
        }
        for gap in [3000,8000] {
            let l=parse_krc(&format!("[1000,2000]上一句\n[{},2000]下一句",3000+gap));
            assert_eq!(l.lines[l.index_at(3.0).unwrap()].text,"");
        }
    }

    #[test]
    fn soda_krc_preserves_real_timing_and_instrumental_gaps() {
        let l=parse_krc("[25378,4523]<0,202,0>孤<202,201,0>單\n[34938,5563]<0,202,0>身<202,201,0>邊");
        assert!(l.synced);
        assert!((l.lines[0].t-25.378).abs()<0.001);
        assert_eq!(l.lines[0].text,"孤單");
        assert_eq!(l.lines[l.index_at(30.0).unwrap()].text,"");
        assert_eq!(l.lines[l.index_at(35.0).unwrap()].text,"身邊");
        assert!(!parse_krc("[bad,10]<0,10,0>錯").synced);
        assert!(!parse_krc("純文字歌詞").synced);
        assert_eq!(parse_krc("[00:01.20]正文").lines[0].text,"正文");
    }


    #[test]
    #[ignore="需要實際訪問外部歌詞服務"]
    fn live_reference_track() {
        let result=fetch("Never Gonna Give You Up","Rick Astley",213.0);
        println!("reference: {:?}",result.as_ref().map(|l|(l.synced,l.lines.len())));
        assert!(result.is_ok());
    }

    #[test]
    #[ignore="需要實際訪問外部歌詞服務"]
    fn live_web_player_track() {
        let result=fetch("スパークル (movie ver.)","RADWIMPS",534.0);
        println!("web-player: {:?}",result.as_ref().map(|l|(l.synced,l.lines.len())));
        assert!(result.unwrap().synced);
    }

    #[test]
    #[ignore="需要實際訪問外部歌詞服務"]
    fn live_chinese_tracks() {
        for (title,artist,duration) in [("稀客","楊千嬅",190.0),("阿拉斯加海灣","藍心羽",241.0)] {
            let lyrics=fetch_with_sources(Some("https://music.163.com"),Some("https://c.y.qq.com"),Some("https://lrclib.net"),title,artist,duration).unwrap();
            assert!(lyrics.synced);
            let first=lyrics.index_at(30.0).unwrap();let later=lyrics.index_at(90.0).unwrap();
            println!("{title} / {artist}: {} 條時間戳，30 秒行號 {first}，90 秒行號 {later}",lyrics.lines.len());
            assert!(later>first,"歌詞應隨播放進度前進");
        }
    }

    #[test]
    fn netease_localized_title_uses_alias_artist_and_exact_duration() {
        // Spotify：No Reason / 永彬；網易雲：沒有理由 / 永彬Ryan.B / 215.497 秒。
        let items=serde_json::json!([
            {"id":1,"name":"沒有理由","artists":[{"name":"永彬Ryan.B"},{"name":"周延英（英子-effie）"}],"duration":215497},
            {"id":2,"name":"放個大招給你看","artists":[{"name":"永彬Ryan.B"}],"duration":178720},
            {"id":3,"name":"No Reason","artists":[{"name":"Other Artist"}],"duration":215497}
        ]);
        assert_eq!(netease_candidates(items.as_array().unwrap(),"No Reason","永彬",215.497),vec![1]);
        // 沒有播放長度時無法分辨同歌手的另一個中文譯名，寧可不配。
        assert!(netease_candidates(items.as_array().unwrap(),"No Reason","永彬",0.0).is_empty());
        let unique=serde_json::json!([
            {"id":1,"name":"沒有理由","artists":[{"name":"永彬Ryan.B"},{"name":"周延英（英子-effie）"}],"duration":215497},
            {"id":3,"name":"No Reason","artists":[{"name":"Other Artist"}],"duration":215497}
        ]);
        assert_eq!(netease_candidates(unique.as_array().unwrap(),"No Reason","永彬",0.0),vec![1],"播放器沒給長度、譯名候選唯一時仍可用");
        // 同歌手同長度但有兩個不同譯名：無法判斷是哪一首，寧可不配。
        let ambiguous=serde_json::json!([
            {"id":4,"name":"沒有理由","artists":[{"name":"永彬Ryan.B"}],"duration":215497},
            {"id":5,"name":"另一個理由","artists":[{"name":"永彬Ryan.B"}],"duration":215500}
        ]);
        assert!(netease_candidates(ambiguous.as_array().unwrap(),"No Reason","永彬",215.497).is_empty());
        // 兩邊都是英文的不同歌名，不套用跨語言規則。
        let english=serde_json::json!([
            {"id":6,"name":"Another Song","artists":[{"name":"Artist"}],"duration":215497}
        ]);
        assert!(netease_candidates(english.as_array().unwrap(),"No Reason","Art",215.497).is_empty());
    }

    #[test]
    fn shazam_apple_catalog_resolves_the_same_aliases() {
        let items=serde_json::json!([
            {"trackName":"沒有理由","artistName":"永彬Ryan.B & 周延英","trackTimeMillis":215497},
            {"trackName":"放個大招給你看","artistName":"永彬Ryan.B","trackTimeMillis":178720}
        ]);
        assert_eq!(catalog_alias_from_items(items.as_array().unwrap(),"No Reason","永彬",215.497),Some(("沒有理由".into(),"永彬Ryan.B & 周延英".into())));
        // 長度未知時，同歌手的兩個中文譯名無法分辨，不採用。
        assert_eq!(catalog_alias_from_items(items.as_array().unwrap(),"No Reason","永彬",0.0),None);
        let unique=serde_json::json!([
            {"trackName":"沒有理由","artistName":"永彬Ryan.B & 周延英","trackTimeMillis":215497}
        ]);
        assert_eq!(catalog_alias_from_items(unique.as_array().unwrap(),"No Reason","永彬",0.0),Some(("沒有理由".into(),"永彬Ryan.B & 周延英".into())),"播放器沒給長度、目錄候選唯一時仍可還原");
        // 長度不同、或同長度有兩個譯名時不猜。
        assert_eq!(catalog_alias_from_items(items.as_array().unwrap(),"No Reason","永彬",200.0),None);
        let ambiguous=serde_json::json!([
            {"trackName":"沒有理由","artistName":"永彬Ryan.B","trackTimeMillis":215000},
            {"trackName":"另一個理由","artistName":"永彬Ryan.B","trackTimeMillis":215500}
        ]);
        assert_eq!(catalog_alias_from_items(ambiguous.as_array().unwrap(),"No Reason","永彬",215.497),None);
    }

    #[test]
    fn matching_rejects_covers_wrong_titles_and_other_versions() {
        let items=serde_json::json!([
            {"id":1,"name":"Track","artists":[{"name":"Cover Artist"}],"duration":120000},
            {"id":2,"name":"Different Track","artists":[{"name":"Artist"}],"duration":120000},
            {"id":3,"name":"Track (Live)","artists":[{"name":"Artist"}],"duration":120000},
            {"id":4,"name":"Track","artists":[{"name":"Artist"}],"duration":200000},
            {"id":5,"name":"Track","artists":[{"name":"Artist"}],"duration":121000},
            {"id":6,"name":"Track","ar":[{"name":"Artist"}],"dt":122000}
        ]);
        assert_eq!(netease_candidates(items.as_array().unwrap(),"Track","Artist",120.0),vec![5,6]);
    }

    fn serve(responses:Vec<(&'static str,String)>)->(String,std::thread::JoinHandle<()>) {
        use std::{io::{Read,Write},net::TcpListener};
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let base=format!("http://{}",listener.local_addr().unwrap());
        let worker=std::thread::spawn(move||for (status,body) in responses {
            let (mut stream,_)=listener.accept().unwrap();
            let mut buf=[0;4096];let _=stream.read(&mut buf).unwrap();
            write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        });
        (base,worker)
    }

    #[test]
    fn fallback_checks_identity_even_when_wrong_recording_has_exact_duration(){
        let candidates=serde_json::json!([
            {"id":1,"name":"合唱","artists":[{"name":"甲"},{"name":"丙"}],"duration":120000},
            {"id":2,"name":"合唱","artists":[{"name":"乙"},{"name":"甲"}],"duration":120000}
        ]);
        assert_eq!(netease_candidates(candidates.as_array().unwrap(),"合唱","甲/乙",120.0),vec![2]);
        for (name,artist) in [("Other Track","Artist"),("Track (Live)","Artist"),("Track (movie ver.)","Artist"),("Track","Cover Artist"),("Track","")] {
            let rows=serde_json::json!([{"trackName":name,"artistName":artist,"duration":120,"syncedLyrics":"[00:01.00]不應採用"}]);
            let (base,worker)=serve(vec![("200 OK",rows.to_string())]);
            assert_eq!(fetch_from(&base,"Track","Artist",120.0).unwrap_err(),FetchError::NotFound);worker.join().unwrap();
        }
        let rows=serde_json::json!([{"trackName":"Track","artistName":"乙、甲","duration":120,"syncedLyrics":"[00:01.00]正確歌詞"}]);
        let (base,worker)=serve(vec![("200 OK",rows.to_string())]);
        assert_eq!(fetch_from(&base,"Track","甲/乙",120.0).unwrap().lines[0].text,"正確歌詞");worker.join().unwrap();
    }

    #[test]
    fn online_resolver_uses_a_working_source_when_the_other_is_down() {
        let search=serde_json::json!({"code":200,"result":{"songs":[{"id":5,"name":"Track","artists":[{"name":"Artist"}],"duration":120000}]}}).to_string();
        let lyric=serde_json::json!({"code":200,"lrc":{"lyric":"[00:01.00]first\n[00:05.00]second"}}).to_string();
        let (netease,worker)=serve(vec![("200 OK",search),("200 OK",lyric)]);
        // 不可達的備用地址不應影響主源正常返回。
        assert!(fetch_with_sources(Some(&netease),Some("http://127.0.0.1:1"),Some("http://127.0.0.1:1"),"Track","Artist",120.0).unwrap().synced);
        worker.join().unwrap();
        let (netease,first)=serve(vec![("503 Service Unavailable",String::new())]);
        let (lrclib,second)=serve(vec![("200 OK",r#"[{"trackName":"Track","artistName":"Artist","duration":120,"syncedLyrics":"[00:01.00]first\n[00:05.00]second"}]"#.into())]);
        assert!(fetch_with_sources(Some(&netease),Some("http://127.0.0.1:1"),Some(&lrclib),"Track","Artist",120.0).unwrap().synced);
        first.join().unwrap();second.join().unwrap();
    }

    #[test]
    fn netease_song_id_fetches_lyrics_without_a_search_request(){
        let lyric=serde_json::json!({"code":200,"lrc":{"lyric":"[00:01.00]第一句\n[00:05.00]第二句"}}).to_string();
        let (base,worker)=serve(vec![("200 OK",lyric)]);
        let lyrics=fetch_netease_song(&base,123).unwrap();
        assert!(lyrics.synced);assert_eq!(lyrics.lines.len(),2);worker.join().unwrap();
    }

    #[test]
    fn cached_lyrics_preserve_timing_and_invalid_caches_are_ignored() {
        let path=std::env::temp_dir().join(format!("daozai-lrc-cache-{}-{:?}.lrc",std::process::id(),std::thread::current().id()));
        let expected=parse_lrc("[00:01.234]first\n[00:12.567]second\n[01:03.891]third");
        write_cache(&path,&expected);
        let cached=read_cache(&path).unwrap();
        assert_eq!(cached.lines.len(),expected.lines.len());
        for (a,b) in cached.lines.iter().zip(&expected.lines) {
            assert_eq!(a.text,b.text);assert!((a.t-b.t).abs()<0.002);
        }
        std::fs::write(&path,"broken cache").unwrap();
        assert!(read_cache(&path).is_none());
        let _=std::fs::remove_file(path);
    }

    #[test]
    fn parser_keeps_fractional_colon_times_and_rejects_invalid_timing() {
        let lyrics=parse_lrc("[00:12:35]first\n[00:NaN]invalid\n[00:61.00]invalid\n[00:12:35:10]invalid");
        assert_eq!(lyrics.lines.len(),1);assert!((lyrics.lines[0].t-12.35).abs()<0.001);
    }

    #[test]
    fn parses_and_sorts_lrc() {
        let raw = "[00:12.50]second\n[00:01.00]first\n[00:20:00]third";
        let l = parse_lrc(raw);
        assert_eq!(l.lines.len(), 3);
        assert_eq!(l.lines[0].text, "first");
        assert_eq!(l.lines[1].text, "second");
        assert!((l.lines[2].t - 20.0).abs() < 1e-3);
        assert!(l.synced);
    }

    #[test]
    fn index_at_tracks_position() {
        let l = parse_lrc("[00:01.00]a\n[00:05.00]b\n[00:09.00]c");
        assert_eq!(l.index_at(0.0), None);
        assert_eq!(l.index_at(6.0), Some(1));
        assert_eq!(l.index_at(100.0), Some(2));
    }

    #[test]
    fn plain_lyrics_have_no_invented_timing() {
        let l = from_plain("one\ntwo\n\nthree");
        assert_eq!(l.lines.len(), 3);
        assert!(!l.synced);
        assert!(l.lines.iter().all(|line|line.t==0.0));
    }

    #[test]
    fn title_fallback_keeps_meaningful_versions() {
        assert_eq!(clean_title("スパークル (movie ver.)"),"スパークル (movie ver.)");
        assert_eq!(clean_title("Track (Official Music Video)"),"Track");
        assert_eq!(clean_title("Track (Live)"),"Track (Live)");
    }

    #[test]
    fn matching_prefers_synced_lyrics_and_rejects_other_versions() {
        let items=serde_json::json!([
            {"duration":534,"plainLyrics":"plain"},
            {"duration":535,"syncedLyrics":"[00:01.00]first\n[00:05.00]second"},
            {"duration":200,"syncedLyrics":"[00:01.00]wrong version"}
        ]);
        let result=lyrics_from_items(items.as_array().unwrap(),"Track",534.0).unwrap();
        assert!(result.synced);assert_eq!(result.lines[0].text,"first");
        assert_eq!(lyrics_from_items(&[items[2].clone()],"Track",534.0).unwrap_err(),FetchError::NotFound);
    }

    #[test]
    fn http_search_and_network_errors_are_distinct_from_missing_lyrics() {
        use std::{io::{Read,Write},net::TcpListener};
        for (status,body,expected) in [("200 OK",r#"[{"trackName":"Track Name","artistName":"Artist","duration":120,"syncedLyrics":"[00:01.00]first"}]"#,0),("200 OK","[]",1),("502 Bad Gateway","",2)] {
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();
            let base=format!("http://{}",listener.local_addr().unwrap());
            let worker=std::thread::spawn(move||{
                let (mut stream,_)=listener.accept().unwrap();
                let mut buf=[0;4096];let n=stream.read(&mut buf).unwrap();
                let request=String::from_utf8_lossy(&buf[..n]);
                assert!(request.contains("track_name=Track%20Name&artist_name=Artist"));
                write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            });
            let result=fetch_from(&base,"Track Name","Artist",120.0);
            worker.join().unwrap();
            match expected {0=>assert!(result.unwrap().synced),1=>assert_eq!(result.unwrap_err(),FetchError::NotFound),_=>assert!(matches!(result,Err(FetchError::Unavailable(_))))}
        }
    }

    #[test]
    fn netease_text_lyrics_with_timed_credits_are_not_treated_as_synced(){
        // 網易雲「暫無自動滾動」：只有署名帶時間，正文沒有時間戳。
        let raw="[00:00.000] 作詞 : 陳玥凝\n[00:01.000] 作曲 : 何佩欣\n第一句正文\n第二句正文\n";
        let lyrics=lyrics_from_text(raw);
        assert!(!lyrics.synced,"只有署名帶時間時不能在島上冒充同步歌詞");
        assert_eq!(lyrics.lines.iter().map(|l|l.text.as_str()).collect::<Vec<_>>(),["作詞 : 陳玥凝","作曲 : 何佩欣","第一句正文","第二句正文"]);
        let json="{\"t\":0,\"c\":[{\"tx\":\"作詞: \"},{\"tx\":\"某人\"}]}\n正文";
        assert_eq!(lyrics_from_text(json).lines.iter().map(|l|l.text.as_str()).collect::<Vec<_>>(),["正文"]);
        let synced=lyrics_from_text("[00:00.00] 作詞 : 甲\n[00:12.00]第一句\n[00:15.00]第二句");
        assert!(synced.synced && synced.lines.len()==3,"正常同步歌詞保留署名行與時間");
    }

    #[test]
    fn netease_plain_only_song_falls_back_to_other_sources_for_synced_lyrics(){
        let search=serde_json::json!({"code":200,"result":{"songs":[{"id":7,"name":"Track","artists":[{"name":"Artist"}],"duration":120000}]}}).to_string();
        let plain=serde_json::json!({"code":200,"lrc":{"lyric":"只有文字\n第二行"}}).to_string();
        let (netease,first)=serve(vec![("200 OK",search),("200 OK",plain)]);
        let rows=serde_json::json!([{"trackName":"Track","artistName":"Artist","duration":120,"syncedLyrics":"[00:01.00]同步歌詞"}]).to_string();
        let (lrclib,second)=serve(vec![("200 OK",rows)]);
        let lyrics=fetch_with_sources(Some(&netease),Some("http://127.0.0.1:1"),Some(&lrclib),"Track","Artist",120.0).unwrap();
        assert!(lyrics.synced);assert_eq!(lyrics.lines[0].text,"同步歌詞");
        first.join().unwrap();second.join().unwrap();
        // 其他來源都沒有同步歌詞時退回網易雲的文本歌詞，不報錯。
        let search=serde_json::json!({"code":200,"result":{"songs":[{"id":7,"name":"Track","artists":[{"name":"Artist"}],"duration":120000}]}}).to_string();
        let plain=serde_json::json!({"code":200,"lrc":{"lyric":"只有文字"}}).to_string();
        let (netease,worker)=serve(vec![("200 OK",search),("200 OK",plain)]);
        let lyrics=fetch_with_sources(Some(&netease),None,None,"Track","Artist",120.0).unwrap();
        assert!(!lyrics.synced);assert_eq!(lyrics.lines[0].text,"只有文字");worker.join().unwrap();
    }

    #[test]
    fn netease_search_retries_with_title_only_when_combined_query_misses(){
        let empty=serde_json::json!({"code":200,"result":{"songCount":0}}).to_string();
        let found=serde_json::json!({"code":200,"result":{"songs":[{"id":9,"name":"Track","artists":[{"name":"甲"},{"name":"乙"}],"duration":120000}]}}).to_string();
        let lyric=serde_json::json!({"code":200,"lrc":{"lyric":"[00:01.00]正確歌詞"}}).to_string();
        let (base,worker)=serve(vec![("200 OK",empty),("200 OK",found),("200 OK",lyric)]);
        assert!(fetch_netease(&base,"Track","甲 / 乙",120.0).unwrap().synced);worker.join().unwrap();
        let (base,worker)=serve(vec![("200 OK",serde_json::json!({"code":200,"nolyric":true}).to_string())]);
        assert_eq!(fetch_netease_song(&base,1).unwrap_err(),FetchError::NotFound);worker.join().unwrap();
    }

    #[test]
    fn same_song_ignores_separator_and_feature_spelling_but_not_other_tracks(){
        assert!(same_song("花見渡月","何佩欣","花見渡月","何佩欣"));
        assert!(same_song("Track","甲 / 乙","Track","乙/甲"));
        assert!(same_song("Track (feat. 乙)","甲","Track","甲、乙"));
        assert!(same_song("Track","","Track","甲"));
        assert!(!same_song("Track (Live)","甲","Track","甲"));
        assert!(!same_song("Track","甲","Track","丙"));
    }

    #[test]
    fn player_reporting_lead_artist_only_still_matches_collaboration(){
        // #202：網易雲系統會話只報「雄之助」，候選署名是「雄之助、WaMi」。
        let items=serde_json::json!([
            {"id":1822506511,"name":"Loop","artists":[{"name":"雄之助"},{"name":"WaMi"}],"duration":185000},
            {"id":1,"name":"Loop","artists":[{"name":"RHYM"}],"duration":185000},
            {"id":2,"name":"Loop (Live)","artists":[{"name":"雄之助"}],"duration":185000}
        ]);
        assert_eq!(netease_candidates(items.as_array().unwrap(),"Loop","雄之助",185.0),vec![1822506511]);
        assert!(netease_candidates(items.as_array().unwrap(),"Loop","雄之助",240.0).is_empty(),"時長約束不變");
        assert!(netease_candidates(items.as_array().unwrap(),"Loop","WaMi、別人",185.0).is_empty(),"播放側多位歌手時不放寬");
        // 有完全相同署名的候選時只用它，不混入合唱版。
        let both=serde_json::json!([
            {"id":3,"name":"Loop","artists":[{"name":"雄之助"},{"name":"WaMi"}],"duration":185000},
            {"id":4,"name":"Loop","artists":[{"name":"雄之助"}],"duration":185000}
        ]);
        assert_eq!(netease_candidates(both.as_array().unwrap(),"Loop","雄之助",185.0),vec![4]);
        // 歌名帶 feat 的嚴格用例保持拒絕。
        let strict=serde_json::json!([{"id":5,"name":"Track","artists":[{"name":"Artist"},{"name":"Guest"},{"name":"Other"}],"duration":120000}]);
        assert!(netease_candidates(strict.as_array().unwrap(),"Track (feat. Guest)","Artist",120.0).is_empty());
        // LRCLIB 同樣處理。
        let lrclib=vec![serde_json::json!({"trackName":"Loop","artistName":"雄之助, WaMi"}),serde_json::json!({"trackName":"Loop","artistName":"RHYM"})];
        let found=lrclib_matches(lrclib,"Loop",&song_identity("Loop","雄之助"));
        assert_eq!(found.len(),1);assert_eq!(found[0]["artistName"],"雄之助, WaMi");
    }

    #[test]
    #[ignore="聯網：按 #202 的播放資訊（只有主藝人）真實查詢網易雲、QQ 音樂、LRCLIB"]
    fn live_lead_artist_only_finds_collaboration_lyrics(){
        let lyrics=fetch("Loop","雄之助",0.0).expect("應能找到 Loop - 雄之助、WaMi 的歌詞");
        println!("找到 {} 行，同步={}",lyrics.lines.len(),lyrics.synced);
        assert!(lyrics.synced && !lyrics.lines.is_empty());
    }

    #[test]
    fn catalog_track_normalizes_channel_and_localized_names(){
        let items=serde_json::json!([
            {"trackName":"晴天","artistName":"周杰倫","trackTimeMillis":269000},
            {"trackName":"晴天 (Live)","artistName":"周杰倫","trackTimeMillis":300000},
            {"trackName":"晴天","artistName":"其他歌手","trackTimeMillis":269000}
        ]);
        // 播放器只給 YouTube 風格的頻道名：仍能對回正式條目。
        assert_eq!(catalog_track_from_items(items.as_array().unwrap(),"晴天【官方MV】","周杰倫 Official",270.0),Some(("晴天".into(),"周杰倫".into())));
        // 時長差太多時不採用，避免把演唱會版套進來。
        assert_eq!(catalog_track_from_items(items.as_array().unwrap(),"晴天","周杰倫",330.0),None);
        // 歌手不同不採用。
        assert_eq!(catalog_track_from_items(items.as_array().unwrap(),"晴天","五月天",270.0),None);
        // 譯名成對（中文歌名／英文藝名）也能還原。
        let translated=serde_json::json!([{"trackName":"晴天","artistName":"Jay Chou","trackTimeMillis":269000}]);
        assert_eq!(catalog_track_from_items(translated.as_array().unwrap(),"晴天","周杰倫",270.0),Some(("晴天".into(),"Jay Chou".into())));
    }

    #[test]
    fn lrclib_search_falls_back_to_keywords_when_artist_differs(){
        // 精準查詢（track_name／artist_name）沒有結果時，改用整串關鍵字才找得到。
        let items=r#"[{"trackName":"晴天","artistName":"周杰倫","duration":269,"syncedLyrics":"[00:01.00]first"}]"#;
        let (base,worker)=serve(vec![("200 OK","[]".into()),("200 OK",items.into())]);
        assert!(fetch_from(&base,"晴天","周杰倫 Official",269.0).unwrap().synced);
        worker.join().unwrap();
    }

    #[test]
    fn song_relation_separates_fill_ins_from_other_songs(){
        assert_eq!(song_relation("Track","甲","Track","甲"),Some(true));
        assert_eq!(song_relation("Track","","Track","甲"),Some(true),"歌手從空補全仍是同一首");
        assert_eq!(song_relation("Track","甲 / 乙","Track","乙、甲"),Some(true));
        assert_eq!(song_relation("有點甜","汪蘇瀧","有點甜","汪蘇瀧、BY2"),Some(false),"單人署名補全為合唱");
        assert_eq!(song_relation("有點甜","汪蘇瀧、BY2","有點甜","汪蘇瀧"),Some(false));
        assert_eq!(song_relation("Track","甲","Track","丙"),None);
        assert_eq!(song_relation("Track","甲、乙","Track","甲、丙"),None,"部分重疊不算補全");
        assert_eq!(song_relation("Track (Live)","甲","Track","甲"),None,"不同版本是不同歌曲");
        assert_eq!(song_relation("","甲","","甲"),None);
    }

    #[test]
    fn confirmed_missing_lyrics_are_remembered_for_a_week_but_failures_are_not(){
        let path=std::env::temp_dir().join(format!("daozai-negative-{}-{:?}.lrc",std::process::id(),std::thread::current().id()));
        let _=std::fs::remove_file(negative_path(&path));
        let old=path.with_extension("none2");
        let _=std::fs::write(&old,b"");
        assert!(read_negative(&path).is_none(),"舊版 none2 記錄不得再擋住查詞");
        let _=std::fs::remove_file(&old);
        assert!(read_negative(&path).is_none());
        write_negative(&path,None);
        assert_eq!(read_negative(&path).unwrap().unwrap_err(),FetchError::NotFound);
        write_negative(&path,Some(&from_plain("第一行\n第二行")));
        let plain=read_negative(&path).unwrap().unwrap();
        assert!(!plain.synced);assert_eq!(plain.lines.len(),2);
        // 超過 7 天視為過期，重新聯網查詢。
        let file=std::fs::OpenOptions::new().write(true).open(negative_path(&path)).unwrap();
        file.set_modified(std::time::SystemTime::now()-NEGATIVE_TTL-std::time::Duration::from_secs(60)).unwrap();drop(file);
        assert!(read_negative(&path).is_none());
        std::fs::remove_file(negative_path(&path)).unwrap();
        // 有來源斷網時標記失敗，調用方不會把「沒找到」緩存下來。
        let rows=serde_json::json!([]).to_string();
        let (lrclib,worker)=serve(vec![("200 OK",rows)]);
        let (result,failed)=fetch_with_sources_detail(Some("http://127.0.0.1:1"),None,Some(&lrclib),"Track","Artist",120.0);
        assert!(result.is_err());assert!(failed,"網易雲不可達時不能確認沒有歌詞");worker.join().unwrap();
        let (lrclib,worker)=serve(vec![("200 OK","[]".into())]);
        let (result,failed)=fetch_with_sources_detail(None,None,Some(&lrclib),"Track","Artist",120.0);
        assert_eq!(result.unwrap_err(),FetchError::NotFound);assert!(!failed);worker.join().unwrap();
    }

    #[test]
    fn manual_retry_skips_remembered_missing_lyrics_only_during_that_query(){
        let path=std::env::temp_dir().join(format!("daozai-manual-{}-{:?}.lrc",std::process::id(),std::thread::current().id()));
        write_negative(&path,None);
        assert!(read_negative(&path).is_some());
        {
            let _skip=SkipNegative::set(true);
            assert!(read_negative(&path).is_none(),"手動重試應跳過無歌詞記錄");
        }
        assert!(read_negative(&path).is_some(),"查詢結束後恢復使用無歌詞記錄");
        std::fs::remove_file(negative_path(&path)).unwrap();
    }

    #[test]
    fn lookup_steps_are_traced_for_the_local_diagnostic_log(){
        take_trace();
        let (lrclib,worker)=serve(vec![("200 OK","[]".into())]);
        let _=fetch_with_sources_detail(None,None,Some(&lrclib),"Track","Artist",120.0);worker.join().unwrap();
        assert_eq!(take_trace(),vec!["LRCLIB:未找到".to_string()]);
        for _ in 0..100 {trace(||"步驟".into());}
        assert_eq!(take_trace().len(),TRACE_LIMIT,"單次記錄有上限");
        assert!(take_trace().is_empty());
    }

    #[test]
    fn soda_fingerprint_is_cheap_metadata_only(){
        // 沒有汽水音樂時返回 None，輪詢照常讀取（讀取本身也會立即失敗）。
        if std::env::var_os("APPDATA").is_none(){assert!(native_fingerprint("汽水音樂").is_none());}
        assert!(native_fingerprint("kugou").is_none(),"酷狗目錄的修改時間不可靠，不做跳過");
    }

    #[test]
    fn korean_and_japanese_romanization_is_recognized_without_flagging_real_lyrics(){
        let roman=parse_lrc("[00:01.00]Hoksi ireon na ttaeme himdeureonni\n[00:04.00]Amu daedap eomneun neo\n[00:07.00]Babocheoreom wae\n[00:10.00]Neoreul jiuji mothae");
        let hangul=parse_lrc("[00:01.00]혹시 이런 나 땜에 힘들었니\n[00:04.00]아무 대답 없는 너\n[00:07.00]바보처럼 왜\n[00:10.00]너를 지우지 못해");
        let mixed=parse_lrc("[00:01.00]Baby you know 너를 지우지 못해\n[00:04.00]I just can't let you go 바보처럼 왜\n[00:07.00]Oh oh oh yeah yeah\n[00:10.00]아무 대답 없는 너");
        assert!(romanized("눈,코,입 (EYES,NOSE,LIPS)",&roman));
        assert!(!romanized("눈,코,입 (EYES,NOSE,LIPS)",&hangul));
        assert!(!romanized("눈,코,입",&mixed),"夾雜英文的韓文歌詞仍是原文");
        assert!(!romanized("Dynamite",&roman),"英文歌名的歌曲不做判斷，避免把英文歌當成音譯");
        assert!(romanized("さくらんぼ",&parse_lrc("[00:01.00]Ai shiteru no hibiki dake de\n[00:05.00]Tsuyoku nareru ki ga shita yo\n[00:09.00]Sasayaka na shiawase")));
        assert!(!romanized("눈,코,입",&parse_lrc("[00:01.00]Eyes")),"字數太少不判斷");
    }

    #[test]
    fn romanized_lyrics_are_only_a_fallback_and_never_cached(){
        let title="눈,코,입 (EYES,NOSE,LIPS)";
        let roman=r#"[{"trackName":"눈,코,입 (EYES,NOSE,LIPS)","artistName":"TAEYANG","duration":229,"syncedLyrics":"[00:01.00]Hoksi ireon na ttaeme himdeureonni\n[00:04.00]Amu daedap eomneun neo\n[00:07.00]Babocheoreom wae neoreul jiuji mothae"}]"#;
        let both=r#"[{"trackName":"눈,코,입 (EYES,NOSE,LIPS)","artistName":"TAEYANG","duration":229,"syncedLyrics":"[00:01.00]Hoksi ireon na ttaeme himdeureonni\n[00:04.00]Amu daedap eomneun neo\n[00:07.00]Babocheoreom wae neoreul jiuji mothae"},
            {"trackName":"눈,코,입 (EYES,NOSE,LIPS)","artistName":"TAEYANG","duration":235,"syncedLyrics":"[00:01.00]혹시 이런 나 땜에 힘들었니\n[00:04.00]아무 대답 없는 너"}]"#;
        // 同一來源裡原文優先，即使羅馬音版本時長更接近。
        let (base,worker)=serve(vec![("200 OK",both.into())]);
        assert_eq!(fetch_from(&base,title,"TAEYANG",229.0).unwrap().lines[0].text,"혹시 이런 나 땜에 힘들었니");worker.join().unwrap();
        // 只有羅馬音時仍可顯示，作為最後的備選。
        let (base,worker)=serve(vec![("200 OK",roman.into())]);
        let (result,_)=fetch_with_sources_detail(None,None,Some(&base),title,"TAEYANG",229.0);
        assert!(romanized(title,&result.unwrap()));worker.join().unwrap();
        // 前面的來源（網易雲）給出羅馬音時，繼續向後（QQ 音樂）找原文。
        let search=serde_json::json!({"code":200,"result":{"songs":[{"id":3,"name":title,"artists":[{"name":"TAEYANG"}],"duration":229000}]}}).to_string();
        let lyric=serde_json::json!({"code":200,"lrc":{"lyric":"[00:01.00]Hoksi ireon na ttaeme himdeureonni\n[00:04.00]Amu daedap eomneun neo\n[00:07.00]Babocheoreom wae neoreul jiuji mothae"}}).to_string();
        let (netease,first)=serve(vec![("200 OK",search),("200 OK",lyric)]);
        let search=serde_json::json!({"code":0,"data":{"song":{"list":[{"songmid":"abc","songname":title,"singer":[{"name":"TAEYANG"}],"interval":229}]}}}).to_string();
        let lyric=serde_json::json!({"code":0,"lyric":"[00:01.00]혹시 이런 나 땜에 힘들었니\n[00:04.00]아무 대답 없는 너"}).to_string();
        let (qq,second)=serve(vec![("200 OK",search),("200 OK",lyric)]);
        take_trace();
        let (result,_)=fetch_with_sources_detail(Some(&netease),Some(&qq),None,title,"TAEYANG",229.0);
        assert_eq!(result.unwrap().lines[0].text,"혹시 이런 나 땜에 힘들었니");first.join().unwrap();second.join().unwrap();
        assert!(take_trace()[0].contains("羅馬"),"診斷日誌標明羅馬拼音：{:?}",take_trace());
        // 已緩存的羅馬音版本會被忽略。
        let path=std::env::temp_dir().join(format!("daozai-roman-{}.lrc",std::process::id()));
        write_cache(&path,&parse_lrc("[00:01.00]Hoksi ireon na ttaeme himdeureonni\n[00:04.00]Amu daedap eomneun neo\n[00:07.00]Babocheoreom wae neoreul jiuji mothae"));
        assert!(read_cache(&path).filter(|lyrics|!romanized(title,lyrics)).is_none());std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn kkbox_parses_search_rows_and_timed_lyrics() {
        let html=r#"<song-li data-id="CkBLTM6qnNz68F3iVQ" data-duration="3:28" data-explicitness="false" data-lyrics="true" data-short="https://kkbox.fm/x">
            <a slot="song-name" title="NEON" href="https://www.kkbox.com/tw/tc/song/CkBLTM6qnNz68F3iVQ"><mark-text>NEON</mark-text></a>
            <a slot="album-name" title="NEON" href="/album/8svAcR"><mark-text>NEON</mark-text></a>
            <a slot="artist-name" href="/artist/PXmXt" title="A2O, A2O LITE"><mark-text>A2O, A2O LITE</mark-text></a>
        </song-li>"#;
        let rows=kkbox_candidates(html);
        assert_eq!(rows.len(),1);
        assert_eq!(rows[0].title,"NEON");
        assert_eq!(rows[0].id,"CkBLTM6qnNz68F3iVQ");
        assert!((rows[0].duration-208.0).abs()<0.1);
        assert!(rows[0].has_lyrics);
        let picked=kkbox_pick(rows,"NEON","A2O LITE",207.9);
        assert_eq!(picked.len(),1,"歌手欄是 A2O, A2O LITE，主藝人也要能匹配");
        let json=serde_json::json!({"full_text":"[00:00.00 00:00.01]<type=0>作詞 ¦ 測試\n[00:05.20 00:09.00]<type=0>第一句\n[00:10.50 00:14.00]<type=0>第二句"});
        let lyrics=kkbox_lyrics(&json).unwrap();
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines.len(),2,"作詞／作曲署名不應成為歌詞行");
        assert!((lyrics.lines[0].t-5.2).abs()<0.01);
        assert!((lyrics.lines[1].t-10.5).abs()<0.01);
    }

    #[test]
    #[ignore="聯網：用 KKBOX 公開搜尋與播放器權杖查 NEON 的同步歌詞"]
    fn live_kkbox_fetches_synced_lyrics() {
        let lyrics=fetch_kkbox("NEON","A2O LITE",207.9).expect("應抓到 KKBOX 歌詞");
        println!("KKBOX：{} 行，同步={}",lyrics.lines.len(),lyrics.synced);
        assert!(lyrics.synced && lyrics.lines.len()>3);
    }

    #[test]
    #[ignore="聯網：模擬瀏覽器 YouTube 標題，確認 KKBOX 後備能補上台語與華語歌"]
    fn live_browser_titles_fall_back_to_kkbox() {
        for (track,artist,duration) in [
            ("高爾宣OSN ft.李浩瑋 Howard Lee-Drowning (Official Music Video)","高爾宣OSN",171.0),
            ("江蕙 - 愛著啊 AI CHAO A (Official Music Video)","阿爾發音樂",0.0),
        ] {
            let lyrics=fetch_browser(track,artist,duration).unwrap_or_else(|error|panic!("{track} 抓詞失敗：{error:?}"));
            println!("瀏覽器→KKBOX：{track} / {} 行，同步={}",lyrics.lines.len(),lyrics.synced);
            assert!(lyrics.lines.len()>2,"至少要拿到歌詞行");
        }
    }

    #[test]
    fn credit_lines_with_any_separator_are_recognised() {
        for text in [
            "作曲 : Robert Williams/Billy Walsh/Austin Post",
            "作詞：24/湯米·布朗",
            "作詞人Lyrics：Juice Boy / 派偉俊",
            "作曲家Composition：Juice Boy",
            "製作人Music Producer｜王ADEN",
            "詞/曲Lyricist/Composer：RĒD°芮德/ADEN",
            "Producer: Max Martin",
            "OP：環球音樂",
        ] {assert!(is_credit(text),"{text} 應視為署名行");}
        for text in ["曲終人散","作曲家的故事","Lyrics of the night","間奏"] {
            assert!(!is_credit(text),"{text} 是正文不是署名行");
        }
    }

    #[test]
    fn urlencode_escapes_spaces_and_symbols() {
        assert_eq!(urlencode("a b&c"), "a%20b%26c");
    }
}
