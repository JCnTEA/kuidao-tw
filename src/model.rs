//! 持久化與狀態模型。
//!
//! 檔案佈局與原工具同名同結構（原工具字符串中可見的路徑與鍵名），但預設目錄
//! 用獨立的 `%APPDATA%\Kuidao`，避免與原工具的 `%APPDATA%\Nusa` 互相覆蓋：
//!   %APPDATA%\Kuidao\settings.txt   -> pet=0/1, minimal=0/1
//!   %APPDATA%\Kuidao\todo.txt
//!   %APPDATA%\Kuidao\water.txt      -> bottle=<ml> / goal=<ml> / start=YYYY-MM-DD
//!   %APPDATA%\Kuidao\shelf.txt      -> 置物清單（每行一個絕對路徑）
//!
//! 設定環境變量 `KUIDAO_DATA_DIR` 可把以上目錄整體改到別處（用於與已安裝的
//! 原工具並存、或跑測試時不碰真實數據）。

use std::fs;
use std::path::{Path, PathBuf};

fn env_dir(key: &str) -> PathBuf {
    PathBuf::from(std::env::var(key).unwrap_or_else(|_| ".".into()))
}

pub fn config_dir() -> PathBuf {
    for key in ["KUIDAO_DATA_DIR", "DAOZAI_DATA_DIR"] {
        if let Ok(root) = std::env::var(key) { return PathBuf::from(root); }
    }
    env_dir("APPDATA").join("Kuidao")
}

fn read_kv(path: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(text) = fs::read_to_string(path) {
        for line in text.trim_start_matches('\u{feff}').lines() {
            if let Some((k, v)) = line.split_once('=') {
                out.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    out
}

/// 給其他模組（例如藍牙最後已知電量）重用的鍵值讀取，回傳 `(鍵, 值)` 清單。
pub fn read_key_value(path: &Path) -> Vec<(String, String)> {
    read_kv(path)
}

/// 給其他模組重用的原子鍵值寫入。
pub fn write_key_value(path: &Path, pairs: &[(String, String)]) -> std::io::Result<()> {
    write_kv(path, pairs)
}

fn write_kv(path: &Path, pairs: &[(String, String)]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body: String = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}\n"))
        .collect();
    atomic_write(path, body.as_bytes())
}

pub(crate) fn load_health_pending()->[bool;2] {
    let mut pending=[false;2];
    for (key,value) in read_kv(&config_dir().join("health-pending.txt")) {
        match key.as_str() {"water"=>pending[0]=value=="1","sit"=>pending[1]=value=="1",_=>{}}
    }
    pending
}

pub(crate) fn save_health_pending(pending:[bool;2]) {
    let _=write_kv(&config_dir().join("health-pending.txt"),&[
        ("water".into(),u8::from(pending[0]).to_string()),
        ("sit".into(),u8::from(pending[1]).to_string()),
    ]);
}

pub(crate) fn atomic_write(path:&Path,body:&[u8])->std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64,Ordering};
    static SERIAL:AtomicU64=AtomicU64::new(0);
    let (tmp,mut file)=loop {
        let mut name=path.file_name().ok_or_else(||std::io::Error::other("缺少檔名"))?.to_os_string();
        name.push(format!(".{}-{}.tmp",std::process::id(),SERIAL.fetch_add(1,Ordering::Relaxed)));
        let tmp=path.with_file_name(name);
        match fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file)=>break (tmp,file),
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>continue,
            Err(e)=>return Err(e),
        }
    };
    let result=file.write_all(body).and_then(|_|file.sync_all());
    drop(file);
    let result=result.and_then(|_|replace_file(&tmp,path));
    if result.is_err(){let _=fs::remove_file(&tmp);}
    result
}

pub(crate) fn replace_file(tmp:&Path,path:&Path)->std::io::Result<()> {
    let result=fs::rename(tmp,path);
    #[cfg(windows)]
    if result.as_ref().is_err_and(|e|e.kind()==std::io::ErrorKind::CrossesDevices) {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{MoveFileExW,MOVEFILE_COPY_ALLOWED,MOVEFILE_REPLACE_EXISTING,MOVEFILE_WRITE_THROUGH};
        // Windows 目錄映射可能將同目錄替換報告為跨卷，交給系統複製並替換。
        let source:Vec<u16>=tmp.as_os_str().encode_wide().chain(Some(0)).collect();
        let target:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
        return unsafe{MoveFileExW(PCWSTR(source.as_ptr()),PCWSTR(target.as_ptr()),MOVEFILE_REPLACE_EXISTING|MOVEFILE_COPY_ALLOWED|MOVEFILE_WRITE_THROUGH)}.map_err(std::io::Error::other);
    }
    result
}

/// 島體配色皮膚（與形狀獨立，可任意組合）。
/// - 經典：純黑；奶油：暖白底深棕字、橙色強調（參考 Oyen）；
/// - 毛玻璃·淺 / 毛玻璃·深：系統實時模糊 + 淺色或深色玻璃。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Skin {
    #[default]
    Classic,
    Cream,
    GlassLight,
    GlassDark,
    Fluid,
    /// 漸層系列：固定色停由上而下鋪滿島體。
    GradAurora,
    GradAbyss,
    GradNeon,
    GradSunset,
    GradPink,
    GradViolet,
    GradMeadow,
    /// 上游 v0.6.76 的動態皮膚：墨黑底落微光星塵。
    StarRain,
    /// 上游 v0.6.76：藍紫薄霧與氣泡緩慢浮動。
    DeepSea,
    /// 上游 v0.6.80：落雪，雪積在下沿、冷白光從內側進來。
    Snow,
    /// 上游 v0.6.80：細雨，雨絲落到下沿的水面。
    Rain,
    /// 秋風：暖橙底色上吹落楓葉。
    Autumn,
    /// 夏日：暖金嫩綠底色上微風光斑與青綠小葉輕飄。
    Summer,
    /// 跨年：夜色島體上不定時綻放金紅與冷色煙火。
    NewYear,
}

impl Skin {
        pub const ALL: [Skin; 19] = [Skin::Classic, Skin::Cream, Skin::GlassLight, Skin::GlassDark, Skin::Fluid, Skin::GradAurora, Skin::GradAbyss, Skin::GradNeon, Skin::GradSunset, Skin::GradPink, Skin::GradViolet, Skin::GradMeadow, Skin::StarRain, Self::DeepSea, Self::Rain, Self::Summer, Self::Autumn, Self::Snow, Self::NewYear];
    /// 皮膚選單的分組：基本、動態、四季主題、漸層。
    pub const BASIC: &'static [Skin] = &[Skin::Classic, Skin::Fluid, Skin::Cream, Skin::GlassLight, Skin::GlassDark];
    pub const MOTION: &'static [Skin] = &[Skin::StarRain, Skin::DeepSea, Skin::NewYear];
    /// 四季：春雨、夏日、秋風、落雪；跨年煙火不屬於季節，只在跨年窗口自動出現。
    pub const SEASONS: &'static [Skin] = &[Skin::Rain, Skin::Summer, Skin::Autumn, Skin::Snow];
    pub const GRADIENTS: &'static [Skin] = &[Skin::GradAurora, Skin::GradAbyss, Skin::GradNeon, Skin::GradSunset, Skin::GradPink, Skin::GradViolet, Skin::GradMeadow];
    /// 選單順序：基本 → 動態 → 四季主題 → 漸層。
    pub fn groups() -> [(&'static str, &'static [Skin]); 4] {
        [("基本", Self::BASIC), ("動態", Self::MOTION), ("四季主題", Self::SEASONS), ("漸層", Self::GRADIENTS)]
    }
    pub fn key(self) -> &'static str {
        match self { Self::Classic => "classic", Self::Fluid => "fluid", Self::Cream => "cream", Self::GlassLight => "glass_light", Self::GlassDark => "glass", Self::GradAurora => "grad_aurora", Self::GradAbyss => "grad_abyss", Self::GradNeon => "grad_neon", Self::GradSunset => "grad_sunset", Self::GradPink => "grad_pink", Self::GradViolet => "grad_violet", Self::GradMeadow => "grad_meadow", Self::StarRain => "star_rain", Self::DeepSea => "deep_sea", Self::Snow => "snow", Self::Rain => "rain", Self::Summer => "summer", Self::Autumn => "autumn", Self::NewYear => "new_year" }
    }
    pub fn parse(value: &str) -> Self {
        match value { "fluid" => Self::Fluid, "cream" => Self::Cream, "glass_light" => Self::GlassLight, "glass" | "glass_dark" => Self::GlassDark, "grad_aurora" => Self::GradAurora, "grad_abyss" => Self::GradAbyss, "grad_neon" => Self::GradNeon, "grad_sunset" => Self::GradSunset, "grad_pink" => Self::GradPink, "grad_violet" => Self::GradViolet, "grad_meadow" => Self::GradMeadow, "star_rain" => Self::StarRain, "deep_sea" => Self::DeepSea, "snow" | "daylight" => Self::Snow, "rain" => Self::Rain, "summer" => Self::Summer, "autumn" | "fall" => Self::Autumn, "new_year" => Self::NewYear, _ => Self::Classic }
    }
    pub fn label(self) -> &'static str {
        match self { Self::Classic => "經典", Self::Fluid => "雲", Self::Cream => "奶油", Self::GlassLight => "毛玻璃·淺", Self::GlassDark => "毛玻璃·深", Self::GradAurora => "紫霞", Self::GradAbyss => "深海", Self::GradNeon => "霓虹", Self::GradSunset => "夕陽", Self::GradPink => "糖粉", Self::GradViolet => "藍紫", Self::GradMeadow => "碧野", Self::StarRain => "星雨", Self::DeepSea => "海霧", Self::Rain => "細雨", Self::Summer => "夏日", Self::Autumn => "秋風", Self::Snow => "落雪", Self::NewYear => "煙花" }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Classic => "純黑島體，與螢幕劉海融為一體，資源佔用最低。",
            Self::Fluid => "半透明灰底隨音樂封面換色，光暈跟隨滑鼠，播放進度帶有漸隱光尾。主題作者：啵（@hanhb123）。",
            Self::Cream => "暖白底色配深棕文字和橙色強調，柔和明亮。",
            Self::GlassLight => "淺色磨砂玻璃，透出身後桌面的顏色，文字為深色；按背景明暗自動調整，保證清晰。",
            Self::GlassDark => "深色磨砂玻璃，透出身後桌面的顏色，文字為白色；按背景明暗自動調整，保證清晰。",
            Self::GradAurora => "紫轉洋紅的縱向漸層，白字壓在深色中段，像限時動態的底色。",
            Self::GradAbyss => "上淺藍下深藍的單色漸層，安靜沉穩，接近夜間海面。",
            Self::GradNeon => "綠黃轉橙再轉紫的彩虹漸層，顏色最跳，適合當桌面上的視覺焦點。",
            Self::GradSunset => "紅轉橘再轉金的暖色漸層，像傍晚的太陽餘暉。",
            Self::GradPink => "紫轉粉再轉洋紅，柔和的糖霜感，白字依然清楚。",
            Self::GradViolet => "藍轉紫再轉洋紅，冷色轉暖色的斜向感，界於霓虹與深海之間。",
            Self::GradMeadow => "藍轉綠再轉黃，像晴天草原的遠景，清爽不刺眼。",
            Self::StarRain => "墨黑底上微光星塵由上往下落，安靜但會動。",
            Self::DeepSea => "藍紫薄霧中，遠處微光與近處氣泡緩慢浮動。",
            Self::Rain => "春天的細雨斜斜落下，滴到島下沿的水面，水面跟著泛起薄霧；停靠哪一邊都一樣。",
            Self::Summer => "夏日暖金與嫩綠交織的底色，微風托起青綠小葉和柔光光斑緩緩飄動，清爽明亮；停靠哪一邊都一樣。",
            Self::Autumn => "秋風裡楓葉一片片吹落、堆在島的下沿，暖橙底色透著傍晚的陽光；停靠哪一邊都一樣。",
            Self::Snow => "冷白的光從內側照進來，雪片慢慢落下、積在島的下沿；停靠哪一邊都一樣。",
            Self::NewYear => "夜色島體上空多發煙火交替綻放，跨年倒數氣氛；只在跨年窗口自動出現。",
        }
    }
    pub fn is_glass(self) -> bool { matches!(self, Self::GlassLight | Self::GlassDark) }
    /// 會自己動的皮膚：繪製後要持續排程重繪。
    pub(crate) fn has_animated_surface(self) -> bool { matches!(self, Self::StarRain | Self::DeepSea | Self::Snow | Self::Rain | Self::Summer | Self::Autumn | Self::NewYear) }
    /// 漸層系列：底色由色停鋪滿，文字固定白色。
    pub fn is_gradient(self) -> bool { matches!(self, Self::GradAurora | Self::GradAbyss | Self::GradNeon | Self::GradSunset | Self::GradPink | Self::GradViolet | Self::GradMeadow) }
    /// 純色底（非玻璃、非動態）主題，底色直接取調色盤的紙色。
    pub fn is_solid(self) -> bool { matches!(self, Self::Cream) }
}

/// 島體形狀：貼著螢幕頂邊的劉海，或懸浮在頂邊下方的膠囊。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IslandShape {
    #[default]
    Notch,
    Pill,
}

impl IslandShape {
    pub const ALL: [IslandShape; 2] = [IslandShape::Notch, IslandShape::Pill];
    pub fn key(self) -> &'static str {
        match self { Self::Notch => "notch", Self::Pill => "pill" }
    }
    pub fn parse(value: &str) -> Self {
        match value { "pill" => Self::Pill, _ => Self::Notch }
    }
    pub fn label(self) -> &'static str {
        match self { Self::Notch => "劉海", Self::Pill => "膠囊" }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Notch => "貼著螢幕頂邊，頂部兩側向外柔和過渡，像螢幕劉海。",
            Self::Pill => "懸浮在螢幕頂邊下方，四角圓潤，收起時是完整的膠囊。",
        }
    }
}

/// 島體停靠的螢幕邊緣：上下為橫向劉海 / 膠囊，左右兩側為豎向排列。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dock {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Dock {
    pub const ALL: [Dock; 4] = [Dock::Top, Dock::Bottom, Dock::Left, Dock::Right];
    pub fn key(self) -> &'static str {
        match self { Self::Top => "top", Self::Bottom => "bottom", Self::Left => "left", Self::Right => "right" }
    }
    pub fn parse(value: &str) -> Self {
        match value { "bottom" => Self::Bottom, "left" => Self::Left, "right" => Self::Right, _ => Self::Top }
    }
    pub fn label(self) -> &'static str {
        match self { Self::Top => "頂部", Self::Bottom => "底部", Self::Left => "左側", Self::Right => "右側" }
    }
    pub fn is_side(self) -> bool { matches!(self, Self::Left | Self::Right) }
}

/// 島體大小（百分比）的範圍與步進。
pub const ISLAND_SIZE_MIN: u32 = 80;
pub const ISLAND_SIZE_MAX: u32 = 200;
pub const ISLAND_SIZE_STEP: u32 = 5;
/// 建議大小：多數螢幕在 80% 時字與圖示仍清楚，且不會擋住兩側。
pub const ISLAND_SIZE_DEFAULT: u32 = 80;
/// 水平位置：-100 = 最左，0 = 居中，100 = 最右（按可移動範圍的百分比）。
pub const ISLAND_OFFSET_MAX: i32 = 100;

pub fn island_size_value(value: u32) -> u32 {
    let value = value.clamp(ISLAND_SIZE_MIN, ISLAND_SIZE_MAX);
    (value + ISLAND_SIZE_STEP / 2) / ISLAND_SIZE_STEP * ISLAND_SIZE_STEP
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResidentDate {
    #[default]
    Off,
    Gregorian,
    LunarOnly,
    Lunar,
}

impl ResidentDate {
    fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Gregorian => "gregorian",
            Self::LunarOnly => "lunar-only",
            Self::Lunar => "lunar",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "gregorian" => Self::Gregorian,
            "lunar-only" => Self::LunarOnly,
            "lunar" => Self::Lunar,
            _ => Self::Off,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub display_id: String,
    /// 介面語言：auto 代表跟隨系統，其餘是 crate::language 清單裡的代碼。
    pub language: String,
    /// 島體皮膚、毛玻璃是否使用系統模糊、大小百分比、水平位置。
    pub skin: Skin,
    pub island_shape: IslandShape,
    pub glass_blur: bool,
    /// 漸層亮度的百分比（60–100）；只影響漸層色停，不改文字與圖示。
    pub gradient_brightness: u32,
    /// 漸層亮度調整開關；關閉時漸層維持原始亮度（100%）。
    pub gradient_brightness_on: bool,
    pub island_size: u32,
    pub island_offset: i32,
    /// OLED 像素偏移：島體收起靜止時沿停靠邊緩慢移動幾個像素，減輕 OLED 靜態顯示留下的痕跡。
    /// 預設關閉，開啟後也不改動 `island_offset`。
    pub oled_shift: bool,
    /// 停靠邊緣；左右停靠時 `island_offset` 表示上下位置。
    pub dock: Dock,
    pub settings_theme: crate::settings_theme::SettingsTheme,
    pub pet: bool,
    pub minimal: bool,
    /// 聽歌辨識：瀏覽器播放時直接聽系統音訊認歌（預設開啟，關閉則完全不錄音）。
    pub listen_id: bool,
    pub browser_minimal: bool,
    pub avoid_browsers: bool,
    pub avoid_apps: Vec<(String,String)>,
    pub visible_pages: [bool; 16],
    pub page_order: [usize; 16],
    pub show_page_shortcuts: bool,
    pub show_clock: bool,
    pub resident_date: ResidentDate,
    pub show_battery: bool,
    pub show_weather: bool,
    pub show_performance: bool,
    pub performance_bar: crate::performance::BarStyle,
    pub performance_metrics: u16,
    pub performance_view: crate::performance::View,
    pub clock_12h: bool,
    pub clock_period: u8,
    pub clock_seconds: bool,
    pub resident_order: Vec<usize>,
    pub system_hud: bool,
    pub bluetooth_notifications: bool,
    pub show_bluetooth: bool,
    /// 自定義常駐的裝置；常駐條放不下時先顯示其中電量低的。
    pub bluetooth_pinned: Vec<String>,
    /// 常駐樣式：0 環 + 數字，1 只顯示環（偏低或充電時才顯示數字）。
    pub bluetooth_resident_style: u8,
    /// false 自動挑電量最低的裝置常駐；true 只在 bluetooth_pinned 裡挑。
    pub bluetooth_resident_custom: bool,
    /// 接上電源、充滿、電量偏低時在島上提示。
    pub bluetooth_battery_notifications: bool,
    /// 使用者手動移除的無線裝置；即使還連著也不列在無線頁，可在無線設定恢復。
    pub bluetooth_hidden: Vec<String>,
    /// 無線頁是否保留已離線的裝置；預設關閉，斷線後直接從清單消失。
    pub bluetooth_show_offline: bool,
    pub read_notifications:bool,
    pub wechat_notifications:bool,
    pub wecom_notifications:bool,
    pub feishu_notifications:bool,
    pub dingtalk_notifications:bool,
    /// 微信縮在託盤時，點提醒通過系統託盤按鈕喚起微信（預設關閉）。
    pub wechat_tray_open:bool,
    pub qq_only:bool,
    pub notification_preview:bool,
    pub notifications: bool,
    /// 島上提醒的同時發一條 Windows 系統通知（預設開啟）；關閉後只在島上提醒。
    pub system_notify: bool,
    /// 地震速報要不要推到島上；關掉只是不推播，警報頁照樣更新。
    pub alert_quake_notify: bool,
    /// 其他警報（氣象水文、道路、停班停課、演習）要不要推到島上。
    pub alert_other_notify: bool,
    /// 系統通知的提示音；島上提醒本身不發聲。
    pub sound: bool,
    /// 計時器（倒數、指定日期）到點的短鈴；與系統通知音分開，預設開啟。
    pub timer_sound: bool,
    pub lyrics_enabled:bool,
    /// 吉祥物形象（固定島虎，其餘形象已隱藏）。
    pub mascot:crate::mascot::Mascot,
    /// 社群圖示在島上的顯示順序；越左邊越優先。存 key，例如 line,phonelink。
    pub social_order:Vec<String>,
    /// LINE Login Channel ID（數字）；Channel Secret 存在 Windows 憑據管理器。
    pub line_channel_id:String,
    /// 本機回呼網址，必須與 Console 的 Callback URL 完全一致。
    pub line_redirect_uri:String,
    pub island_lyrics:bool,
    pub lyric_delay_ms:i32,
    /// 非中文歌詞自動翻成繁體中文（預設關閉；中文歌只做繁體化，不翻譯）。
    pub lyrics_translate:bool,
    /// 歌詞改用漸層色（預設關閉，關閉時維持單色）。
    pub lyric_gradient:bool,
    /// 漸層色盤序號（0..10，預設 7：灰中性＋紫）。
    pub lyric_gradient_preset:usize,
    /// 漸層相位（0..1），拖曳拉桿連續捲動漸層。
    pub lyric_gradient_shift:f32,
    pub lyric_gradient_angle:f32,
    pub lyric_gradient_outline:bool,
    /// 首次使用漸層時顯示一次拖曳引導，互動後轉為 false。
    pub lyric_gradient_hint:bool,
    /// 歌詞改用固定單色（預設關閉）；開啟時蓋過漸層。
    pub lyric_solid:bool,
    /// 固定單色的 `0xRRGGBB`（預設琥珀黃）。
    pub lyric_solid_rgb:u32,
    /// 歌詞導唱外掛：跟播放進度逐字亮起（外掛形式，預設關閉，可單獨開啟）。
    pub lyric_karaoke:bool,
    /// 導唱樣式名稱；`內建` 表示沿用上面的色盤與相位，其餘對應外掛樣式包。
    pub lyric_karaoke_style:String,
    pub hide_fullscreen: bool,
    pub exclude_from_capture: bool,
    /// 啟用頂欄適配，按顯示方式避讓頂欄或保持島體在頂欄上方。
    pub avoid_top_bar: bool,
    pub top_bar_on_top: bool,
    pub focus_minutes: u32,
    pub rest_minutes: u32,
    pub water_minutes: u32,
    pub serving_ml: u32,
    pub water_start: u32,
    pub water_end: u32,
    /// 久坐提醒：連續使用電腦達到 sit_minutes 分鐘後提醒起身；與喝水共用提醒時段。
    pub sit_remind: bool,
    pub sit_minutes: u32,
    /// 午休免打擾：lunch_start..lunch_end（一天中的分鐘數）內喝水和久坐都不提醒。
    pub lunch_rest: bool,
    pub lunch_start: u32,
    pub lunch_end: u32,
    /// v0.5.5 郵件提醒：總開關、驗證碼高亮、輪詢間隔（秒）、會議提前量（分鐘）。
    pub mail_enabled: bool,
    pub mail_sync_operations:bool,
    pub mail_code_only_notifications: bool,
    pub mail_code: bool,
    pub mail_code_popup: bool,
    pub mail_code_hide_seconds:u32,
    pub mail_interval: u32,
    pub mail_ics: u32,
    pub ignored_mail_events: Vec<String>,
    /// v0.5.6 行程：還沒配置時在島上給一次「接入飛書行事曆」的提示；
    /// 使用者點開設定或關掉後置 false，不再彈。
    pub calendar_prompt: bool,
    pub calendar_auto_sync: bool,
    /// 記錄最近複製的文字（最近記錄與固定條目均在本機儲存）。
    pub clipboard_history: bool,
    /// 天氣頁要看的城市；留空表示按網路出口自動定位。
    pub weather_city: String,
    /// 使用者確認的具體地點；重新整理時直接使用座標，避免同名城市重新匹配。
    pub weather_position: Option<crate::weather::Position>,
    /// 已儲存、可在島上下拉切換的城市（不含自動定位），最多 `weather::MAX_CITIES` 個。
    pub weather_saved: Vec<crate::weather::Position>,
    /// 天氣入口的顯示版本：0 基本版（天氣頁），1 時光版（時光島）。預設基本版。
    pub weather_view: u8,
    /// 開發版專用的跨年預覽：0 正常跟即時時間，1 倒數預覽，2 煙火慶祝預覽。正式版不讀這個欄位。
    pub holiday_preview: u8,
    /// 四季自動切換：開啟後依當前月份自動換春雨／夏日／秋風／落雪，關閉時維持手動選的皮膚。
    pub season_auto: bool,
    /// 開發版專用的節日慶祝覆蓋層預覽：0 正常，1 跨年，2 春節，3 端午，4 中秋。正式版不讀這個欄位。
    pub festival_preview: u8,
    /// 排定時間更新：到這個時刻就自動檢查並重啟（本地時間，格式 `YYYY-MM-DD HH:MM`）。空字串表示沒排。
    pub update_at: String,
    /// 相容渲染：用 Direct3D 12 代替 OpenGL（部分顯卡的 OpenGL 驅動會崩潰或畫面錯亂）。重啟後生效。
    pub render_compat: bool,
    /// 自動切換到相容渲染的原因；手動開啟時為空。
    pub render_compat_reason: String,
    /// 效能節奏：自動（i3／筆電省電）、完整效能、省電優先。
    pub power_mode: crate::power::PowerMode,
    /// 時光島底部的快捷入口；`None` 表示隱藏。
    pub time_island_shortcut: Option<usize>,
    /// 開發版「NEW」標記：第一次打開設定時記下時間，一小時內在設定頁標示新版的地方。
    pub new_badge_stamp: String,
    pub new_badge_since: i64,
    /// 開機啟動的勾選意圖。重裝或換版後照著它把登入排程修回來，不會被靜默取消。
    pub autostart: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { display_id: String::new(), language: "auto".into(), skin: Skin::Classic, island_shape: IslandShape::Notch, glass_blur: true, island_size: 100, island_offset: 0, oled_shift: false, dock: Dock::Top, settings_theme: Default::default(), pet: true, minimal: false, browser_minimal: false, avoid_browsers: true, avoid_apps: Vec::new(), visible_pages: [true,true,true,true,true,true,true,true,true,true,true,false,true,true,true,true], page_order: [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15], show_page_shortcuts: true, show_clock: true, resident_date: ResidentDate::Off, show_battery: true, show_weather: true, show_performance: true, performance_bar: Default::default(), performance_metrics: 7, performance_view: Default::default(), clock_12h: false, clock_period: 0, clock_seconds: false, resident_order: Vec::new(), system_hud: true, bluetooth_notifications: true, show_bluetooth:true, bluetooth_pinned:Vec::new(), bluetooth_resident_style:0, bluetooth_resident_custom:false, bluetooth_battery_notifications:true, bluetooth_hidden:Vec::new(), bluetooth_show_offline:false, read_notifications:false, wechat_notifications:false, wecom_notifications:false, feishu_notifications:false, dingtalk_notifications:false, wechat_tray_open:false, qq_only:false, notification_preview:false, notifications: true, system_notify: true, alert_quake_notify: true, alert_other_notify: true, sound: false, timer_sound: true, lyrics_enabled:true, island_lyrics:false, lyric_delay_ms:-350, hide_fullscreen: true, exclude_from_capture: false, avoid_top_bar: true, top_bar_on_top: false, focus_minutes: 25, rest_minutes: 5, water_minutes: 45, serving_ml: 250, water_start: 9, water_end: 22, sit_remind: true, sit_minutes: 60, lunch_rest: true, lunch_start: 720, lunch_end: 810, mail_enabled: true, mail_sync_operations:false, mail_code_only_notifications: false, mail_code: true, mail_code_popup: false, mail_code_hide_seconds:60, mail_interval: 120, mail_ics: 15, ignored_mail_events: Vec::new(), calendar_prompt: true, calendar_auto_sync: true, clipboard_history: true, weather_city: String::new(), weather_position: None, weather_saved: Vec::new(), weather_view: 0, holiday_preview: 0, season_auto: false, festival_preview: 0, update_at: String::new(), render_compat: false, render_compat_reason: String::new(), power_mode: crate::power::PowerMode::Auto, gradient_brightness: 80, gradient_brightness_on: true, listen_id: true, mascot: crate::mascot::Mascot::default(), social_order: crate::social::Social::default_order(), line_channel_id: String::new(), line_redirect_uri: crate::line_login::DEFAULT_REDIRECT.into(), lyrics_translate: false, lyric_gradient: false, lyric_gradient_preset: 0, lyric_gradient_shift: 0.0, lyric_gradient_angle: 0.0, lyric_gradient_outline: true, lyric_gradient_hint: true, lyric_solid: false, lyric_solid_rgb: 0xFFC94A, lyric_karaoke: false, lyric_karaoke_style: crate::lyric_karaoke::BUILTIN.into(), time_island_shortcut: Some(crate::app::FOCUS_PAGE), new_badge_stamp: String::new(), new_badge_since: 0, autostart: false }
    }
}

impl Settings {
    pub fn avoids_top_bar(&self) -> bool { self.avoid_top_bar && !self.top_bar_on_top }

    /// 主窗口（靈動島）的界面縮放倍率。
    pub fn island_scale(&self) -> f32 {
        island_size_value(self.island_size) as f32 / 100.0
    }

    /// 水平位置，-1..=1。
    pub fn island_offset_ratio(&self) -> f32 {
        self.island_offset.clamp(-ISLAND_OFFSET_MAX, ISLAND_OFFSET_MAX) as f32 / ISLAND_OFFSET_MAX as f32
    }

    pub fn clock_text(&self, clock: &str) -> String {
        use chrono::Timelike;
        let Ok(time) = chrono::NaiveTime::parse_from_str(clock, "%H:%M:%S").or_else(|_|chrono::NaiveTime::parse_from_str(clock,"%H:%M")) else { return if self.clock_seconds {"--:--:--"}else{"--:--"}.into(); };
        let (pm, hour) = time.hour12();
        let mut digits=if self.clock_12h {format!("{}:{:02}",hour,time.minute())}else{time.format("%H:%M").to_string()};
        if self.clock_seconds {digits.push_str(&format!(":{:02}",time.second()));}
        let period=match self.clock_period {
            1=>if pm {"下午"}else{"上午"},
            2=>match time.hour() {0..=5=>"凌晨",6..=10=>"上午",11..=12=>"中午",13..=16=>"下午",17..=18=>"傍晚",_=>"晚上"},
            _=>return digits,
        };
        format!("{period} {digits}")
    }

    pub fn load() -> Self {
        let mut s = Self::default();
        let mut resident_custom_seen=false;
        let mut hide_fullscreen_seen=false;
        let mut exclude_from_capture_seen=false;
        for (k, v) in read_kv(&config_dir().join("settings.txt")) {
            match k.as_str() {
                "settings_theme" => s.settings_theme=crate::settings_theme::SettingsTheme::parse(&v),
                "display_id" => s.display_id = v,
                "language" => s.language = v,
                "skin" => {
                    // 早期測試版把膠囊當作皮膚儲存。
                    if v == "pill" { s.island_shape = IslandShape::Pill; }
                    s.skin = Skin::parse(&v);
                }
                "island_shape" => s.island_shape = IslandShape::parse(&v),
                "dock" => s.dock = Dock::parse(&v),
                "glass_blur" => s.glass_blur = v != "0",
                "gradient_brightness" => s.gradient_brightness = v.parse::<u32>().unwrap_or(80).clamp(60,100),
                "gradient_brightness_on" => s.gradient_brightness_on = v != "0",
                "island_size" => s.island_size = island_size_value(v.parse::<u32>().unwrap_or(ISLAND_SIZE_DEFAULT)),
                "island_offset" => s.island_offset = v.parse::<i32>().unwrap_or(0).clamp(-ISLAND_OFFSET_MAX, ISLAND_OFFSET_MAX),
                "oled_shift" => s.oled_shift = v != "0",
                "pet" => s.pet = v == "1" || v.eq_ignore_ascii_case("true"),
                "minimal" => s.minimal = v == "1" || v.eq_ignore_ascii_case("true"),
                "browser_minimal" => s.browser_minimal = v == "1",
                "listen_id" => s.listen_id = v != "0",
                "avoid_browsers" => s.avoid_browsers = v != "0",
                "avoid_apps" => s.avoid_apps = crate::avoidance::merge_saved_apps(serde_json::from_str(&v).unwrap_or_default()),
                "resident_order" => {
                    let mut order:Vec<usize>=v.split(',').filter_map(|n|n.parse().ok()).collect();
                    if order.len()==6 && !order.contains(&crate::bar_layout::WEATHER) {
                        if let Some(clock)=order.iter().position(|slot|*slot==crate::bar_layout::CLOCK){order.insert(clock+1,crate::bar_layout::WEATHER);}
                    }
                    if order.len()==7 && !order.contains(&crate::bar_layout::PERFORMANCE) {order.push(crate::bar_layout::PERFORMANCE);}
                    if crate::bar_layout::valid_order(&order){s.resident_order=order;}
                }
                "show_page_shortcuts" => s.show_page_shortcuts = v == "1",
                "page_order" => {
                    if let Ok(order)=v.split(',').map(str::parse::<usize>).collect::<Result<Vec<_>,_>>() {
                        if (8..=s.page_order.len()).contains(&order.len()) && (0..order.len()).all(|page|order.contains(&page)) {
                            s.page_order[..order.len()].copy_from_slice(&order);
                        }
                    }
                }
                "clock_period" => s.clock_period = v.parse::<u8>().ok().filter(|v|*v<=2).unwrap_or(0),
                "clock_12h" => s.clock_12h = v == "1",
                "clock_seconds" => s.clock_seconds = v == "1",
                "show_battery" => s.show_battery = v != "0",
                "show_clock" => s.show_clock = v != "0",
                "resident_date" => s.resident_date = ResidentDate::parse(&v),
                "show_weather" => s.show_weather = v != "0",
                "show_performance" => s.show_performance = v != "0",
                "performance_bar" => s.performance_bar = crate::performance::BarStyle::parse(&v),
                "performance_metrics" => s.performance_metrics = v.parse::<u16>().unwrap_or(s.performance_metrics) & 0x3ff,
                "performance_view" => s.performance_view = crate::performance::View::parse(&v),
                "visible_pages" if (6..=16).contains(&v.len()) && v.bytes().all(|b| b==b'0' || b==b'1') => {
                    for (enabled,value) in s.visible_pages.iter_mut().zip(v.bytes()) { *enabled=value==b'1'; }
                    for enabled in s.visible_pages[..11].iter_mut().skip(v.len()){*enabled=v.bytes().any(|b|b==b'1');}
                }
                "read_notifications" => s.read_notifications=v=="1",
                // 台灣版：微信／企業微信／飛書／釘釘 一律不啟用，舊設定檔即使寫了 1 也忽略
                "wechat_notifications" | "wecom_notifications" | "feishu_notifications" | "dingtalk_notifications" | "wechat_tray_open" => {},
                "qq_only" => s.qq_only=v=="1",
                "notification_preview" => s.notification_preview=v=="1",
                "system_hud" => s.system_hud = v != "0",
                "bluetooth_notifications" => s.bluetooth_notifications = v != "0",
                "show_bluetooth" => s.show_bluetooth=v!="0",
                "bluetooth_pinned" => {
                    s.bluetooth_pinned=serde_json::from_str::<Vec<String>>(&v).unwrap_or_default();
                    // 舊版只有“固定”這一種方式：固定過裝置的沿用為自定義。
                    if !resident_custom_seen {s.bluetooth_resident_custom=!s.bluetooth_pinned.is_empty();}
                }
                "bluetooth_resident_style" => s.bluetooth_resident_style=v.parse::<u8>().unwrap_or(0).min(1),
                "bluetooth_resident_custom" => {resident_custom_seen=true;s.bluetooth_resident_custom=v=="1";}
                "bluetooth_battery_notifications" => s.bluetooth_battery_notifications=v!="0",
                "bluetooth_hidden" => s.bluetooth_hidden=serde_json::from_str::<Vec<String>>(&v).unwrap_or_default(),
                "bluetooth_show_offline" => s.bluetooth_show_offline=v=="1",
                "notifications" => s.notifications = v != "0",
                "system_notify" => s.system_notify = v != "0",
                "alert_quake_notify" => s.alert_quake_notify = v != "0",
                "alert_other_notify" => s.alert_other_notify = v != "0",
                "sound" => s.sound = v == "1",
                "timer_sound" => s.timer_sound = v == "1",
                "lyrics_enabled" => s.lyrics_enabled=v!="0",
                "mascot" => s.mascot=crate::mascot::Mascot::from_key(&v),
                "social_order" => s.social_order=crate::social::Social::parse_order(&v),
                "line_channel_id" => s.line_channel_id=v,
                "line_redirect_uri" => {if !v.trim().is_empty(){s.line_redirect_uri=v;}}
                "island_lyrics" => s.island_lyrics=v=="1",
                "lyric_delay_ms" => s.lyric_delay_ms=v.parse::<i32>().unwrap_or(-350).clamp(-5000,5000),
                "lyrics_translate" => s.lyrics_translate=v=="1",
                "lyric_gradient" => s.lyric_gradient=v=="1",
                "lyric_gradient_preset" => s.lyric_gradient_preset=v.parse::<usize>().map(crate::lyric_gradient::clamp_preset).unwrap_or(0),
                "lyric_gradient_shift" => s.lyric_gradient_shift=v.parse::<f32>().map(|x|x.rem_euclid(1.0)).unwrap_or(0.0),
                "lyric_gradient_angle" => s.lyric_gradient_angle=v.parse::<f32>().map(crate::lyric_gradient::clamp_angle).unwrap_or(0.0),
                "lyric_gradient_outline" => s.lyric_gradient_outline=v!="0",
                "lyric_gradient_hint" => s.lyric_gradient_hint=v!="0",
                "lyric_solid" => s.lyric_solid=v=="1",
                "lyric_solid_rgb" => s.lyric_solid_rgb=v.trim_start_matches("0x").parse::<u32>().map(|x|x&0xFFFFFF).unwrap_or(0xFFC94A),
                "lyric_karaoke" => s.lyric_karaoke=v=="1",
                "lyric_karaoke_style" => s.lyric_karaoke_style=v,
                "hide_fullscreen" => {hide_fullscreen_seen=true;s.hide_fullscreen = v != "0";}
                "exclude_from_capture" => {exclude_from_capture_seen=true;s.exclude_from_capture = v == "1";}
                "avoid_top_bar" => s.avoid_top_bar = v != "0",
                "top_bar_on_top" => s.top_bar_on_top = v == "1",
                "focus_minutes" => s.focus_minutes = v.parse::<u32>().unwrap_or(25).clamp(1, 180),
                "rest_minutes" | "short_minutes" => s.rest_minutes = v.parse::<u32>().unwrap_or(5).clamp(1, 60),
                "water_minutes" => s.water_minutes = v.parse::<u32>().unwrap_or(45).clamp(5, 180),
                "serving_ml" => s.serving_ml = v.parse::<u32>().unwrap_or(250).clamp(50, 1000),
                "water_start" => s.water_start = v.parse::<u32>().unwrap_or(9).min(23),
                "water_end" => s.water_end = v.parse::<u32>().unwrap_or(22).min(24),
                "sit_remind" => s.sit_remind = v != "0",
                "sit_minutes" => s.sit_minutes = v.parse::<u32>().unwrap_or(60).clamp(15, 180),
                "lunch_rest" => s.lunch_rest = v != "0",
                "lunch_start" => s.lunch_start = v.parse::<u32>().unwrap_or(720).min(1439),
                "lunch_end" => s.lunch_end = v.parse::<u32>().unwrap_or(810).min(1439),
                "mail_enabled" => s.mail_enabled = v != "0",
                "mail_sync_operations" => s.mail_sync_operations=v=="1",
                "mail_code_only_notifications" => s.mail_code_only_notifications = v == "1",
                "mail_code" => s.mail_code = v != "0",
                "mail_code_popup" => s.mail_code_popup = v == "1",
                "mail_code_hide_seconds" => s.mail_code_hide_seconds=v.parse::<u32>().unwrap_or(60).clamp(15,300),
                "mail_interval" => s.mail_interval = match v.parse::<u32>().unwrap_or(120) { 60 => 60, 300 => 300, _ => 120 },
                "ignored_mail_events" => s.ignored_mail_events = serde_json::from_str(&v).unwrap_or_default(),
                "mail_ics" => s.mail_ics = match v.parse::<u32>().unwrap_or(15) { 5 => 5, 30 => 30, _ => 15 },
                "calendar_prompt" => s.calendar_prompt = v != "0",
                "calendar_auto_sync" => s.calendar_auto_sync = v != "0",
                "clipboard_history" => s.clipboard_history = v != "0",
                "weather_city" => s.weather_city = v.trim().to_string(),
                "weather_position" => s.weather_position=serde_json::from_str::<Option<crate::weather::Position>>(&v).ok().flatten().filter(|p|p.valid()).map(|mut p|{p.tidy();p}),
                "weather_saved" => s.weather_saved=serde_json::from_str::<Vec<crate::weather::Position>>(&v).unwrap_or_default().into_iter().filter(|p|p.valid()).map(|mut p|{p.tidy();p}).collect(),
                "weather_view" => s.weather_view = u8::from(v.trim()=="1"),
                "holiday_preview" => s.holiday_preview = v.trim().parse().unwrap_or(0).clamp(0,2),
                "season_auto" => s.season_auto = v != "0",
                "festival_preview" => s.festival_preview = v.trim().parse().unwrap_or(0).clamp(0,4),
                "update_at" => s.update_at = crate::updates::normalize_schedule(v.trim()),
                "render_compat" => s.render_compat = v == "1",
                "render_compat_reason" => s.render_compat_reason = v.chars().filter(|c| !c.is_control()).take(200).collect(),
                "power_mode" => s.power_mode = crate::power::PowerMode::parse(&v),
                "time_island_shortcut" if v == "none" => s.time_island_shortcut = None,
                "time_island_shortcut" => {
                    if let Some(page) = crate::app::PAGE_SHORTCUT_KEYS.iter().position(|&key| key == v).filter(|&p| p != crate::app::TIME_ISLAND_PAGE) {
                        s.time_island_shortcut = Some(page);
                    }
                }
                "new_badge_stamp" => s.new_badge_stamp = v.chars().filter(|c| !c.is_control()).take(32).collect(),
                "new_badge_since" => s.new_badge_since = v.trim().parse().unwrap_or(0),
                "autostart" => s.autostart = v == "1",
                _ => {}
            }
        }
        // 舊版只有「全螢幕時隱藏」；沒有新欄位時沿用舊設定，避免升級後畫面突然被擷取。
        if hide_fullscreen_seen && !exclude_from_capture_seen {
            s.exclude_from_capture = !s.hide_fullscreen;
            s.hide_fullscreen = false;
        }
        if !s.visible_pages.contains(&true) { s.visible_pages[0]=true; }
        // 舊版只有一個指定城市：遷移進已儲存列表，升級後下拉框裡能直接看到它。
        if let Some(position)=s.weather_position.clone().filter(|p|p.label==s.weather_city) {
            if !s.weather_saved.contains(&position) {s.weather_saved.insert(0,position);}
        }
        s.weather_saved.dedup();s.weather_saved.truncate(crate::weather::MAX_CITIES);
        s
    }

    /// 實際套用到漸層的亮度；開關關閉時固定 100。
    pub fn gradient_percent(&self)->u32 {
        if self.gradient_brightness_on {self.gradient_brightness.clamp(60,100)} else {100}
    }

    /// 這一幀是否採用省電節奏；筆電只要有電池就自動套用。
    pub fn eco_active(&self, laptop: bool) -> bool {
        self.power_mode.eco(laptop)
    }

    pub fn save(&self) {
        let _ = write_kv(
            &config_dir().join("settings.txt"),
            &[
                ("display_id".into(),self.display_id.clone()),
                ("language".into(),self.language.clone()),
                ("skin".into(),self.skin.key().into()),
                ("island_shape".into(),self.island_shape.key().into()),
                ("dock".into(),self.dock.key().into()),
                ("glass_blur".into(),(self.glass_blur as u8).to_string()),
                ("gradient_brightness".into(),self.gradient_brightness.clamp(60,100).to_string()),
                ("gradient_brightness_on".into(),(self.gradient_brightness_on as u8).to_string()),
                ("island_size".into(),island_size_value(self.island_size).to_string()),
                ("island_offset".into(),self.island_offset.clamp(-ISLAND_OFFSET_MAX,ISLAND_OFFSET_MAX).to_string()),
                ("oled_shift".into(),(self.oled_shift as u8).to_string()),
                ("settings_theme".into(),self.settings_theme.key().into()),
                ("pet".into(), if self.pet { "1".to_string() } else { "0".to_string() }),
                ("minimal".into(), if self.minimal { "1".to_string() } else { "0".to_string() }),
                ("browser_minimal".into(), (self.browser_minimal as u8).to_string()),
                ("listen_id".into(), (self.listen_id as u8).to_string()),
                ("avoid_browsers".into(), (self.avoid_browsers as u8).to_string()),
                ("avoid_apps".into(), serde_json::to_string(&self.avoid_apps).unwrap_or_default()),
                ("visible_pages".into(), self.visible_pages.iter().map(|enabled|if *enabled {'1'}else{'0'}).collect()),
                ("page_order".into(),self.page_order.iter().map(usize::to_string).collect::<Vec<_>>().join(",")),
                ("show_page_shortcuts".into(), (self.show_page_shortcuts as u8).to_string()),
                ("show_performance".into(),u8::from(self.show_performance).to_string()),
                ("performance_bar".into(),self.performance_bar.key().into()),
                ("performance_metrics".into(),self.performance_metrics.to_string()),
                ("performance_view".into(),self.performance_view.key().into()),
                ("resident_order".into(),self.resident_order.iter().map(usize::to_string).collect::<Vec<_>>().join(",")),
                ("clock_period".into(), self.clock_period.to_string()),
                ("clock_12h".into(), (self.clock_12h as u8).to_string()),
                ("clock_seconds".into(), (self.clock_seconds as u8).to_string()),
                ("show_battery".into(), (self.show_battery as u8).to_string()),
                ("show_clock".into(), (self.show_clock as u8).to_string()),
                ("resident_date".into(), self.resident_date.key().into()),
                ("show_weather".into(), (self.show_weather as u8).to_string()),
                ("read_notifications".into(),(self.read_notifications as u8).to_string()),
                ("wechat_notifications".into(),(self.wechat_notifications as u8).to_string()),
                ("wecom_notifications".into(),(self.wecom_notifications as u8).to_string()),
                ("feishu_notifications".into(),(self.feishu_notifications as u8).to_string()),
                ("dingtalk_notifications".into(),(self.dingtalk_notifications as u8).to_string()),
                ("wechat_tray_open".into(),(self.wechat_tray_open as u8).to_string()),
                ("qq_only".into(),(self.qq_only as u8).to_string()),
                ("notification_preview".into(),(self.notification_preview as u8).to_string()),
                ("system_hud".into(), (self.system_hud as u8).to_string()),
                ("bluetooth_notifications".into(), (self.bluetooth_notifications as u8).to_string()),
                ("show_bluetooth".into(),(self.show_bluetooth as u8).to_string()),
                ("bluetooth_resident_custom".into(),(self.bluetooth_resident_custom as u8).to_string()),
                ("bluetooth_pinned".into(),serde_json::to_string(&self.bluetooth_pinned).unwrap_or_default()),
                ("bluetooth_resident_style".into(),self.bluetooth_resident_style.to_string()),
                ("bluetooth_battery_notifications".into(),(self.bluetooth_battery_notifications as u8).to_string()),
                ("bluetooth_hidden".into(),serde_json::to_string(&self.bluetooth_hidden).unwrap_or_default()),
                ("bluetooth_show_offline".into(),(self.bluetooth_show_offline as u8).to_string()),
                ("notifications".into(), (self.notifications as u8).to_string()),
                ("system_notify".into(), (self.system_notify as u8).to_string()),
                ("alert_quake_notify".into(), (self.alert_quake_notify as u8).to_string()),
                ("alert_other_notify".into(), (self.alert_other_notify as u8).to_string()),
                ("sound".into(), (self.sound as u8).to_string()),
                ("timer_sound".into(), (self.timer_sound as u8).to_string()),
                ("lyrics_enabled".into(),(self.lyrics_enabled as u8).to_string()),
                ("mascot".into(),self.mascot.key().into()),
                ("social_order".into(),self.social_order.join(",")),
                ("line_channel_id".into(),self.line_channel_id.clone()),
                ("line_redirect_uri".into(),self.line_redirect_uri.clone()),
                ("island_lyrics".into(),(self.island_lyrics as u8).to_string()),
                ("lyric_delay_ms".into(),self.lyric_delay_ms.to_string()),
                ("lyrics_translate".into(),(self.lyrics_translate as u8).to_string()),
                ("lyric_gradient".into(),(self.lyric_gradient as u8).to_string()),
                ("lyric_gradient_preset".into(),crate::lyric_gradient::clamp_preset(self.lyric_gradient_preset).to_string()),
                ("lyric_gradient_shift".into(),self.lyric_gradient_shift.rem_euclid(1.0).to_string()),
                ("lyric_gradient_angle".into(),crate::lyric_gradient::clamp_angle(self.lyric_gradient_angle).to_string()),
                ("lyric_gradient_outline".into(),(self.lyric_gradient_outline as u8).to_string()),
                ("lyric_gradient_hint".into(),(self.lyric_gradient_hint as u8).to_string()),
                ("lyric_solid".into(),(self.lyric_solid as u8).to_string()),
                ("lyric_solid_rgb".into(),format!("0x{:06X}",self.lyric_solid_rgb&0xFFFFFF)),
                ("lyric_karaoke".into(),(self.lyric_karaoke as u8).to_string()),
                ("lyric_karaoke_style".into(),self.lyric_karaoke_style.clone()),
                ("hide_fullscreen".into(), (self.hide_fullscreen as u8).to_string()),
                ("exclude_from_capture".into(), (self.exclude_from_capture as u8).to_string()),
                ("avoid_top_bar".into(), (self.avoid_top_bar as u8).to_string()),
                ("top_bar_on_top".into(), (self.top_bar_on_top as u8).to_string()),
                ("focus_minutes".into(), self.focus_minutes.to_string()),
                ("rest_minutes".into(), self.rest_minutes.to_string()),
                ("water_minutes".into(), self.water_minutes.to_string()),
                ("serving_ml".into(), self.serving_ml.to_string()),
                ("water_start".into(), self.water_start.to_string()),
                ("water_end".into(), self.water_end.to_string()),
                ("sit_remind".into(), (self.sit_remind as u8).to_string()),
                ("sit_minutes".into(), self.sit_minutes.to_string()),
                ("lunch_rest".into(), (self.lunch_rest as u8).to_string()),
                ("lunch_start".into(), self.lunch_start.to_string()),
                ("lunch_end".into(), self.lunch_end.to_string()),
                ("mail_enabled".into(), (self.mail_enabled as u8).to_string()),
                ("mail_sync_operations".into(),(self.mail_sync_operations as u8).to_string()),
                ("mail_code_only_notifications".into(), (self.mail_code_only_notifications as u8).to_string()),
                ("mail_code".into(), (self.mail_code as u8).to_string()),
                ("mail_code_popup".into(), (self.mail_code_popup as u8).to_string()),
                ("mail_code_hide_seconds".into(), self.mail_code_hide_seconds.to_string()),
                ("mail_interval".into(), self.mail_interval.to_string()),
                ("mail_ics".into(), self.mail_ics.to_string()),
                ("ignored_mail_events".into(), serde_json::to_string(&self.ignored_mail_events).unwrap()),
                ("calendar_prompt".into(), (self.calendar_prompt as u8).to_string()),
                ("calendar_auto_sync".into(), (self.calendar_auto_sync as u8).to_string()),
                ("clipboard_history".into(), (self.clipboard_history as u8).to_string()),
                ("weather_city".into(), self.weather_city.clone()),
                ("weather_position".into(), serde_json::to_string(&self.weather_position).unwrap()),
                ("weather_saved".into(), serde_json::to_string(&self.weather_saved).unwrap()),
                ("weather_view".into(), self.weather_view.to_string()),
                ("holiday_preview".into(), self.holiday_preview.to_string()),
                ("season_auto".into(), (self.season_auto as u8).to_string()),
                ("festival_preview".into(), self.festival_preview.to_string()),
                ("update_at".into(), self.update_at.clone()),
                ("render_compat".into(), (self.render_compat as u8).to_string()),
                ("render_compat_reason".into(), self.render_compat_reason.clone()),
                ("power_mode".into(), self.power_mode.key().into()),
                ("time_island_shortcut".into(), self.time_island_shortcut
                    .filter(|&page| page != crate::app::TIME_ISLAND_PAGE)
                    .and_then(|page| crate::app::PAGE_SHORTCUT_KEYS.get(page).copied())
                    .unwrap_or("none").into()),
                ("new_badge_stamp".into(), self.new_badge_stamp.clone()),
                ("new_badge_since".into(), self.new_badge_since.to_string()),
                ("autostart".into(), (self.autostart as u8).to_string()),
            ],
        );
    }
}

#[derive(Clone, Debug, Default)]
pub struct TodoItem {
    pub text: String,
    /// 一次性待辦：完成日期；每週重複：最近一次完成的日期（只算當天）。YYYY-MM-DD
    pub done_on: Option<String>,
    /// 本機日期與時間：YYYY-MM-DD HH:MM；每週重複只用其中的時間。
    pub due: Option<String>,
    pub reminded: bool,
    /// 每週重複：bit0 = 週一 … bit6 = 週日；0 = 不重複（一次性待辦）。
    pub repeat: u8,
    /// 每週重複：當天已提醒的日期，第二天自動重新提醒。
    pub reminded_on: Option<String>,
}

pub const WEEKDAY_NAMES: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
pub const REPEAT_ALL: u8 = 0b111_1111;
pub const REPEAT_WORKDAYS: u8 = 0b001_1111;
pub const REPEAT_WEEKEND: u8 = 0b110_0000;

fn weekday_bit(date: &str) -> Option<u8> {
    use chrono::Datelike;
    let day = chrono::NaiveDate::parse_from_str(date.get(..10)?, "%Y-%m-%d").ok()?;
    Some(1 << day.weekday().num_days_from_monday())
}

/// 「每天」「工作日」「週末」「每週一、三、五」。
pub fn repeat_label(mask: u8) -> String {
    match mask & REPEAT_ALL {
        0 => "不重複".into(),
        REPEAT_ALL => "每天".into(),
        REPEAT_WORKDAYS => "工作日".into(),
        REPEAT_WEEKEND => "週末".into(),
        mask => {
            let days: Vec<&str> = (0..7).filter(|i| mask & (1 << i) != 0).map(|i| WEEKDAY_NAMES[i]).collect();
            format!("每週{}", days.join("、"))
        }
    }
}

/// 列表裡的短標籤：「每天」「工作日」「週末」「週一三五」。
pub fn repeat_tag(mask: u8) -> String {
    match mask & REPEAT_ALL {
        0 => String::new(),
        REPEAT_ALL => "每天".into(),
        REPEAT_WORKDAYS => "工作日".into(),
        REPEAT_WEEKEND => "週末".into(),
        mask => format!("週{}", (0..7).filter(|i| mask & (1 << i) != 0).map(|i| WEEKDAY_NAMES[i]).collect::<String>()),
    }
}

impl TodoItem {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn is_repeating(&self) -> bool { self.repeat & REPEAT_ALL != 0 }

    /// 這一天是否要做：一次性待辦每天都顯示；重複待辦只在選中的星期幾顯示。
    pub fn scheduled_on(&self, today: &str) -> bool {
        !self.is_repeating() || weekday_bit(today).is_some_and(|bit| self.repeat & bit != 0)
    }

    /// 今天是否已完成：重複待辦第二天自動變回未完成。
    pub fn done_for(&self, today: &str) -> bool {
        if self.is_repeating() { self.done_on.as_deref() == Some(today) } else { self.done_on.is_some() }
    }

    /// 勾選 / 取消勾選。
    pub fn toggle(&mut self, today: &str) {
        self.done_on = if self.done_for(today) { None } else { Some(today.to_string()) };
    }

    /// `now` 為 `YYYY-MM-DD HH:MM`。一次性待辦按完整時間提醒一次；
    /// 重複待辦在每個選中的日子到點提醒一次。
    pub fn reminder_due(&self, now: &str) -> bool {
        let Some(due) = self.due.as_deref() else { return false; };
        let today = now.get(..10).unwrap_or("");
        if self.done_for(today) { return false; }
        if !self.is_repeating() { return !self.reminded && due <= now; }
        let (Some(at), Some(clock)) = (due.get(11..16), now.get(11..16)) else { return false; };
        self.scheduled_on(today) && self.reminded_on.as_deref() != Some(today) && at <= clock
    }

    pub fn mark_reminded(&mut self, now: &str) {
        if self.is_repeating() { self.reminded_on = now.get(..10).map(str::to_string); } else { self.reminded = true; }
    }

    /// 懸停提示裡的提醒說明。
    pub fn reminder_text(&self) -> Option<String> {
        let due = self.due.as_deref()?;
        Some(if self.is_repeating() { format!("{} {}", repeat_label(self.repeat), due.get(11..16).unwrap_or(due)) } else { due.to_string() })
    }
}

#[derive(Clone, Debug, Default)]
pub struct TodoList {
    pub items: Vec<TodoItem>,
}

impl TodoList {
    pub fn load() -> Self {
        fs::read_to_string(config_dir().join("todo.txt")).map(|text| Self::parse(&text)).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut list = Self::default();
        {
            for line in text.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                // 格式：<x 或 o>|<完成日期或 ->|正文；也接受純文本行（視為未完成）
                if !line.contains('|') {
                    list.items.push(TodoItem::new(line.trim()));
                    continue;
                }
                // 每週重複的標記寫成 `r<星期位>`（舊版本讀到會當作未完成的普通待辦）。
                let mut parts = line.splitn(3, '|');
                let flag = parts.next().unwrap_or("o");
                let when = parts.next().unwrap_or("-");
                let raw = parts.next().unwrap_or("").trim();
                let repeat = flag.strip_prefix('r').and_then(|bits| bits.parse::<u8>().ok()).unwrap_or(0) & REPEAT_ALL;
                let (due, reminded_field, text) = if let Some(rest) = raw.strip_prefix("@due:") {
                    let mut fields = rest.splitn(3, '|');
                    let due = fields.next().unwrap_or("").to_string();
                    let reminded = fields.next().unwrap_or("0").to_string();
                    (Some(due), reminded, fields.next().unwrap_or("").to_string())
                } else { (None, "0".to_string(), raw.to_string()) };
                if text.is_empty() {
                    continue;
                }
                let done = (flag == "x" || repeat != 0) && when != "-";
                list.items.push(TodoItem {
                    text, due, repeat,
                    reminded: repeat == 0 && reminded_field == "1",
                    reminded_on: (repeat != 0 && reminded_field.len() == 10).then_some(reminded_field),
                    done_on: done.then(|| when.to_string()),
                });
            }
        }
        list
    }

    pub fn save(&self) {
        let body = self.serialize();
        let path = config_dir().join("todo.txt");
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = atomic_write(&path, body.as_bytes());
    }

    pub fn serialize(&self) -> String {
        self
            .items
            .iter()
            .map(|i| {
                let state = if i.is_repeating() {
                    format!("r{}|{}", i.repeat & REPEAT_ALL, i.done_on.as_deref().unwrap_or("-"))
                } else {
                    i.done_on.as_ref().map(|d| format!("x|{d}")).unwrap_or_else(|| "o|-".into())
                };
                let text = i.text.replace(['\n', '\r'], " ");
                let reminded = if i.is_repeating() { i.reminded_on.clone().unwrap_or_else(|| "0".into()) } else { (i.reminded as u8).to_string() };
                match &i.due {
                    Some(due) => format!("{state}|@due:{due}|{reminded}|{text}\n"),
                    None => format!("{state}|{text}\n"),
                }
            })
            .collect()
    }

    pub fn done_today(&self, today: &str) -> usize {
        self.items
            .iter()
            .filter(|i| i.done_on.as_deref() == Some(today))
            .count()
    }

    /// 今天要做的待辦（不在今天的重複待辦除外）中，(已完成, 總數)。
    pub fn progress(&self, today: &str) -> (usize, usize) {
        let scheduled = self.items.iter().filter(|i| i.scheduled_on(today));
        let (mut done, mut total) = (0, 0);
        for item in scheduled { total += 1; if item.done_for(today) { done += 1; } }
        (done, total)
    }

    /// 今天未完成在前，其他日期的未完成其次，已完成沉底；原始存儲順序不變。
    pub fn display_order(&self, today: &str) -> Vec<usize> {
        let mut order:Vec<_>=(0..self.items.len()).collect();
        order.sort_by_key(|&i|{let item=&self.items[i];(item.done_for(today),!item.scheduled_on(today))});
        order
    }
}

#[derive(Clone, Debug)]
pub struct Water {
    pub bottle_ml: u32,
    pub goal_ml: u32,
    pub start_day: String,
    pub drunk_ml: u32,
    pub refills: u32,
    /// 每小時飲水量（ml），給飲水頁的柱狀圖用。
    pub hours: [u32; 24],
    /// 定時提醒開關。
    pub remind: bool,
}

impl Default for Water {
    fn default() -> Self {
        Self { bottle_ml: 2000, goal_ml: 2000, start_day: String::new(), drunk_ml: 0, refills: 0, hours: [0; 24], remind: true }
    }
}

impl Water {
    /// `water.txt` 只寫原工具已知的三個鍵；復刻版新增的進度鍵寫到 `water-extra.txt`，
    /// 避免給原工具的檔案引入未知鍵。
    pub fn load(today: &str) -> Self {
        let mut w = Self::default();
        for (k, v) in read_kv(&config_dir().join("water.txt")) {
            match k.as_str() {
                "bottle" => w.bottle_ml = v.parse::<f32>().map(|x| x as u32).unwrap_or(2000),
                "goal" => w.goal_ml = v.parse().unwrap_or(2000),
                "start" => w.start_day = v,
                _ => {}
            }
        }
        for (k, v) in read_kv(&config_dir().join("water-extra.txt")) {
            match k.as_str() {
                "drunk" => w.drunk_ml = v.parse().unwrap_or(0),
                "refills" => w.refills = v.parse().unwrap_or(0),
                "remind" => w.remind = v != "0",
                "hours" => {
                    for (i, x) in v.split(',').take(24).enumerate() {
                        w.hours[i] = x.trim().parse().unwrap_or(0);
                    }
                }
                _ => {}
            }
        }
        w.goal_ml=w.goal_ml.clamp(500,6000);
        w.bottle_ml=w.bottle_ml.clamp(50,6000);
        if w.start_day != today {
            // 跨天重設，與原工具 start= 字段語義一致
            w.start_day = today.to_string();
            w.drunk_ml = 0;
            w.refills = 0;
            w.hours = [0; 24];
            w.save();
        }
        w
    }

    pub fn save(&self) {
        let _ = write_kv(
            &config_dir().join("water.txt"),
            &[
                ("bottle".into(), self.bottle_ml.to_string()),
                ("goal".into(), self.goal_ml.to_string()),
                ("start".into(), self.start_day.clone()),
            ],
        );
        let _ = write_kv(
            &config_dir().join("water-extra.txt"),
            &[
                ("drunk".into(), self.drunk_ml.to_string()),
                ("refills".into(), self.refills.to_string()),
                ("remind".into(), if self.remind { "1".into() } else { "0".into() }),
                (
                    "hours".into(),
                    self.hours.iter().map(|h| h.to_string()).collect::<Vec<_>>().join(","),
                ),
            ],
        );
    }

    /// 喝一口：計入總量與當前小時。
    pub fn drink(&mut self, ml: u32, hour: usize) {
        let total=self.drunk_ml.saturating_add(ml).min(self.goal_ml.max(ml).saturating_mul(4));
        let added=total.saturating_sub(self.drunk_ml);
        self.drunk_ml=total;
        self.hours[hour.min(23)]=self.hours[hour.min(23)].saturating_add(added);
        self.save();
    }

    pub fn percent(&self) -> f32 {
        if self.goal_ml == 0 {
            0.0
        } else {
            (self.drunk_ml as f32 / self.goal_ml as f32 * 100.0).min(100.0)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Shelf {
    pub items: Vec<PathBuf>,
}

impl Shelf {
    pub fn load() -> Self {
        let mut s = Self::default();
        if let Ok(text) = fs::read_to_string(config_dir().join("shelf.txt")) {
            for line in text.lines() {
                let p = PathBuf::from(line.trim());
                if !line.trim().is_empty() && !s.items.contains(&p) {
                    s.items.push(p);
                }
            }
        }
        s
    }

    pub fn save(&self) {
        let body: String = self
            .items
            .iter()
            .map(|p| format!("{}\n", p.display()))
            .collect();
        let path = config_dir().join("shelf.txt");
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = atomic_write(&path, body.as_bytes());
    }

    /// 原工具的做法：記錄檔案所在位置，不復制檔案本體（官網說明
    /// "the shelf remembers where your files live"）。
    pub fn add(&mut self, src: &Path) -> std::io::Result<()> {
        if !src.exists() { return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "檔案不存在")); }
        if !self.items.iter().any(|p| p == src) {
            self.items.push(src.to_path_buf());
            self.save();
        }
        Ok(())
    }

    pub fn remove(&mut self, p: &Path) {
        self.items.retain(|item| item != p);
        self.save();
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.save();
    }
}

pub fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KB * KB * KB {
        format!("{:.1} GB", b / (KB * KB * KB))
    } else if b >= KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_exclusion_defaults_to_disabled_and_round_trips() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("daozai-capture-settings-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("settings.txt");
        fs::write(&path, b"hide_fullscreen=0\n").unwrap();

        let previous = std::env::var_os("DAOZAI_DATA_DIR");
        std::env::set_var("DAOZAI_DATA_DIR", &dir);
        let mut settings = Settings::load();
        let legacy_disabled = settings.exclude_from_capture && !settings.hide_fullscreen;
        settings.exclude_from_capture = true;
        settings.save();
        let enabled = Settings::load();
        settings.exclude_from_capture = false;
        settings.save();
        let disabled = Settings::load();
        match previous {
            Some(previous) => std::env::set_var("DAOZAI_DATA_DIR", previous),
            None => std::env::remove_var("DAOZAI_DATA_DIR"),
        }
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();

        assert!(!Settings::default().exclude_from_capture);
        assert!(legacy_disabled);
        assert!(enabled.exclude_from_capture && !enabled.hide_fullscreen);
        assert!(!disabled.exclude_from_capture && !disabled.hide_fullscreen);
    }

    #[test]
    fn language_defaults_to_auto_and_round_trips() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("daozai-language-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();

        let previous = std::env::var_os("DAOZAI_DATA_DIR");
        std::env::set_var("DAOZAI_DATA_DIR", &dir);
        assert_eq!(Settings::default().language,"auto","介面語言預設要跟隨系統");
        let mut settings = Settings::load();
        settings.language = "ja".into();
        settings.save();
        let reloaded = Settings::load();
        match previous {
            Some(previous) => std::env::set_var("DAOZAI_DATA_DIR", previous),
            None => std::env::remove_var("DAOZAI_DATA_DIR"),
        }
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(reloaded.language,"ja","選過的語言要存得下來");
        assert_eq!(crate::language::resolve(&reloaded.language).code,"ja");
    }

    #[test]
    fn timer_sound_defaults_on_and_round_trips() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("daozai-timer-sound-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();

        let previous = std::env::var_os("DAOZAI_DATA_DIR");
        std::env::set_var("DAOZAI_DATA_DIR", &dir);
        assert!(Settings::default().timer_sound, "倒數到點預設要響鈴");
        let mut settings = Settings::load();
        settings.timer_sound = false;
        settings.save();
        let reloaded = Settings::load();
        match previous {
            Some(previous) => std::env::set_var("DAOZAI_DATA_DIR", previous),
            None => std::env::remove_var("DAOZAI_DATA_DIR"),
        }
        fs::remove_dir_all(&dir).unwrap();

        assert!(!reloaded.timer_sound, "關掉響鈴要存得下來");
    }

    #[test]
    fn island_appearance_values_are_normalized() {
        assert_eq!(island_size_value(100), 100);
        assert_eq!(island_size_value(10), ISLAND_SIZE_MIN);
        assert_eq!(island_size_value(999), ISLAND_SIZE_MAX);
        assert_eq!(island_size_value(199), 200);
        assert_eq!(island_size_value(113), 115);
        assert_eq!(island_size_value(112), 110);
        assert_eq!(island_size_value(ISLAND_SIZE_DEFAULT), ISLAND_SIZE_DEFAULT);
        for skin in Skin::ALL { assert_eq!(Skin::parse(skin.key()), skin); }
        assert_eq!(Skin::parse("unknown"), Skin::Classic);
        assert_eq!(Skin::parse("glass"), Skin::GlassDark, "舊版本儲存的毛玻璃即深色毛玻璃");
        for shape in IslandShape::ALL { assert_eq!(IslandShape::parse(shape.key()), shape); }
        assert_eq!(Settings::default().island_shape, IslandShape::Notch);
        let mut s = Settings::default();
        assert_eq!((s.skin, s.glass_blur, s.island_scale(), s.island_offset_ratio()), (Skin::Classic, true, 1.0, 0.0));
        s.island_size = 125; s.island_offset = -250;
        assert_eq!((s.island_scale(), s.island_offset_ratio()), (1.25, -1.0));
    }

    #[test]
    fn quality_save_preserves_neighbor_and_cleans_failed_writes() {
        let dir=std::env::temp_dir().join(format!("daozai-quality-save-{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path=dir.join("settings.txt");let neighbor=dir.join("settings.tmp");
        fs::write(&neighbor,b"other data").unwrap();
        let saved=atomic_write(&path,b"settings");
        let untouched=fs::read(&neighbor).ok()==Some(b"other data".to_vec());
        let blocked=dir.join("blocked.txt");fs::create_dir_all(&blocked).unwrap();
        assert!(atomic_write(&blocked,b"cannot replace directory").is_err());
        let leftovers=fs::read_dir(&dir).unwrap().flatten().filter(|e|e.path()!=path && e.path()!=neighbor && e.path()!=blocked).count();
        let failed_tmp=blocked.with_extension("tmp").exists();
        for entry in fs::read_dir(&dir).unwrap().flatten(){if entry.file_type().unwrap().is_file(){fs::remove_file(entry.path()).unwrap();}}
        fs::remove_dir(blocked).unwrap();fs::remove_dir(dir).unwrap();
        assert!(saved.is_ok() && untouched,"儲存不能覆蓋或移走同名 .tmp 檔案");
        assert!(!failed_tmp && leftovers==0,"失敗的儲存應清除本次臨時檔案");
    }

    #[test]
    fn atomic_write_replaces_existing_settings() {
        let dir=std::env::temp_dir().join(format!("daozai-save-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&dir).unwrap();
        let path=dir.join("settings.txt");
        atomic_write(&path,b"focus_minutes=25\n").unwrap();
        atomic_write(&path,b"focus_minutes=26\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(),b"focus_minutes=26\n");
        assert!(!path.with_extension("tmp").exists(),"儲存後不應遺留臨時配置");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn quality_concurrent_saves_publish_one_complete_value() {
        let dir=std::env::temp_dir().join(format!("daozai-quality-concurrent-{}",std::process::id()));fs::create_dir_all(&dir).unwrap();
        let path=dir.join("cache.lrc");let gate=std::sync::Arc::new(std::sync::Barrier::new(4));
        let workers:Vec<_>=(0..4u8).map(|byte|{let path=path.clone();let gate=gate.clone();std::thread::spawn(move||{gate.wait();atomic_write(&path,&vec![byte;128*1024])})}).collect();
        for worker in workers{worker.join().unwrap().unwrap();}
        let content=fs::read(&path).unwrap();assert_eq!(content.len(),128*1024);assert!(content.iter().all(|b|*b==content[0]));
        assert_eq!(fs::read_dir(&dir).unwrap().count(),1);fs::remove_file(path).unwrap();fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn weekly_todos_round_trip_and_reset_each_day() {
        // 2026-11-02 是週一。
        let mut weekly = TodoItem::new("週會 | 準備材料");
        weekly.repeat = 0b000_0101; // 週一、週三
        weekly.due = Some("2026-11-02 09:30".into());
        weekly.toggle("2026-11-02");
        weekly.reminded_on = Some("2026-11-02".into());
        let once = TodoItem { done_on: Some("2026-11-01".into()), reminded: true, due: Some("2026-11-01 08:00".into()), ..TodoItem::new("一次性") };
        let list = TodoList { items: vec![weekly.clone(), once.clone()] };
        let loaded = TodoList::parse(&list.serialize());
        assert_eq!(loaded.items.len(), 2);
        let w = &loaded.items[0];
        assert_eq!((w.text.as_str(), w.repeat, w.done_on.as_deref(), w.reminded_on.as_deref()), ("週會 | 準備材料", 0b101, Some("2026-11-02"), Some("2026-11-02")));
        assert!(w.done_for("2026-11-02") && !w.done_for("2026-11-04"), "重複待辦第二天自動變回未完成");
        assert!(w.scheduled_on("2026-11-04") && !w.scheduled_on("2026-11-03"));
        assert!(!w.reminder_due("2026-11-02 10:00"), "當天已提醒");
        assert!(!w.reminder_due("2026-11-04 09:00") && w.reminder_due("2026-11-04 09:30"));
        assert!(!w.reminder_due("2026-11-03 10:00"), "不在選取的星期幾不提醒");
        let o = &loaded.items[1];
        assert_eq!((o.repeat, o.reminded, o.done_on.as_deref()), (0, true, Some("2026-11-01")));
        assert!(o.done_for("2026-11-09") && o.scheduled_on("2026-11-03"));
        assert_eq!(loaded.progress("2026-11-03"), (1, 1));
        assert_eq!(loaded.progress("2026-11-04"), (1, 2));
        assert_eq!(loaded.display_order("2026-11-03"), vec![0, 1],"已完成事項應排在其他日期的未完成事項後面");
        assert_eq!(repeat_label(REPEAT_WORKDAYS), "工作日");
        assert_eq!(repeat_label(0b101_0101), "每週一、三、五、日");
        assert_eq!(repeat_tag(0b001_0101), "週一三五");
    }

    #[test]
    fn human_size_formats_units() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1024), "1.0 KB");
        assert_eq!(human_size(1536 * 1024), "1.5 MB");
        assert_eq!(human_size(2 * 1024 * 1024 * 1024), "2.0 GB");
    }

    #[test]
    fn water_percent_clamps_at_100() {
        let w = Water { drunk_ml: 1000, ..Water::default() };
        assert!((w.percent() - 50.0).abs() < 0.01);
        let w = Water { drunk_ml: 5000, ..w };
        assert!((w.percent() - 100.0).abs() < 0.01);
    }
}

/// 僅儲存應用標識與開關，不儲存通知內容。
#[derive(Clone,Debug,Default)]
pub struct NotificationApps {pub items:Vec<(String,String,bool)>}
impl NotificationApps {
    pub fn load()->Self {
        let path=config_dir().join("notification-apps.json");
        let Ok(raw)=fs::read(path) else{return Self::default()};
        let Ok(json)=serde_json::from_slice::<serde_json::Value>(&raw) else{return Self::default()};
        let items=json.as_array().into_iter().flatten().filter_map(|a|Some((a.get("id")?.as_str()?.to_owned(),a.get("name")?.as_str()?.to_owned(),a.get("enabled")?.as_bool()?))).collect();Self{items}
    }
    pub fn save(&self){
        let list:Vec<_>=self.items.iter().map(|(id,name,enabled)|serde_json::json!({"id":id,"name":name,"enabled":enabled})).collect();
        let path=config_dir().join("notification-apps.json");if let Some(parent)=path.parent(){let _=fs::create_dir_all(parent);}if let Ok(data)=serde_json::to_vec(&list){let _=atomic_write(&path,&data);}
    }
    pub fn observe(&mut self,id:&str,name:&str)->bool{
        if let Some(item)=self.items.iter().find(|a|a.0==id){return item.2;}
        let enabled=true;
        self.items.push((id.to_string(),name.to_string(),enabled));self.save();enabled
    }
}

#[cfg(test)]
mod weather_skin_tests {
    use super::Skin;

    #[test]
    fn snowfall_and_rainfall_round_trip_through_the_settings_key() {
        for skin in [Skin::Snow, Skin::Rain] {
            assert_eq!(Skin::parse(skin.key()), skin, "{} 應能從設定檔讀回", skin.key());
            assert!(skin.has_animated_surface(), "{} 要持續重繪", skin.label());
            assert!(!skin.is_glass() && !skin.is_gradient() && !skin.is_solid());
        }
        assert_eq!(Skin::parse("daylight"), Skin::Snow, "舊名 daylight 也要對到落雪");
        assert_eq!(Skin::ALL.len(), 19, "皮膚表要含細雨、夏日、秋風、落雪與煙花");
        assert!(Skin::ALL.contains(&Skin::Snow) && Skin::ALL.contains(&Skin::Rain));
    }
}

#[cfg(test)]
mod skin_catalog_tests {
    use super::Skin;

    #[test]
    fn every_skin_appears_in_exactly_one_group() {
        let mut seen = Vec::new();
        for (title, list) in Skin::groups() {
            assert!(!list.is_empty(), "{title} 分組不能是空的");
            for skin in list {
                assert!(!seen.contains(skin), "{} 同時出現在兩組", skin.label());
                seen.push(*skin);
            }
        }
        assert_eq!(seen.len(), Skin::ALL.len(), "分組要覆蓋全部皮膚");
        for skin in Skin::ALL {
            assert!(seen.contains(&skin), "{} 沒放進任何分組", skin.label());
        }
    }

    #[test]
    fn autumn_is_the_fourth_season_skin() {
        assert_eq!(Skin::parse("autumn"), Skin::Autumn);
        assert_eq!(Skin::parse("fall"), Skin::Autumn);
        assert_eq!(Skin::Autumn.key(), "autumn");
        assert!(Skin::Autumn.has_animated_surface(), "秋風落葉要持續重繪");
        assert!(Skin::SEASONS.contains(&Skin::Autumn));
        assert_eq!(Skin::SEASONS, &[Skin::Rain, Skin::Summer, Skin::Autumn, Skin::Snow]);
        assert_eq!(Skin::parse("summer"), Skin::Summer);
        assert!(Skin::Summer.has_animated_surface(), "夏日要持續重繪");
        assert!(!Skin::SEASONS.contains(&Skin::NewYear), "煙花不屬於四季");
    }

    #[test]
    fn skin_names_are_unique_and_have_no_floating_prefix() {
        let mut labels = Vec::new();
        for skin in Skin::ALL {
            let label = skin.label();
            assert!(!label.contains("懸浮"), "{label} 還帶著「懸浮」字樣");
            assert!(!labels.contains(&label), "{label} 與其他皮膚撞名");
            labels.push(label);
        }
    }
}
