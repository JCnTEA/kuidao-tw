//! 即時警報：地震速報、氣象與水文、停班停課、防空演習。
//!
//! 資料來源是國家災害防救科技中心的「災害示警公開資料平台」
//! （`alerts.ncdr.nat.gov.tw`）：免金鑰的 Atom feed，逐筆再抓 CAP 檔補細節。
//! 地震用 CAP 裡的震央經緯度、深度與發震時刻，算到自己所在位置的距離，
//! 再用 S 波速度估「還有幾秒抵達」；其餘警報只取摘要與發布機關。
//!
//! 這裡只管資料與推算，畫面在 `pages::page_alerts`，推送走 `App::alert`。

use std::path::PathBuf;

/// 全部警報的 Atom feed（免金鑰）。
pub const FEED_URL: &str = "https://alerts.ncdr.nat.gov.tw/RssAtomFeed.ashx";
/// 輪詢間隔（秒）：太短會被平台擋（HTTP 429）。
pub const POLL_SECS: f64 = 60.0;
/// S 波速度（km/s），台灣地殼常用值。
pub const S_WAVE_KMS: f64 = 3.5;
/// 佇列上限：島上只留最近的幾筆。
pub const MAX_ITEMS: usize = 60;
/// 看過的 id 上限，只用來避免重複提醒。
const MAX_SEEN: usize = 240;
/// 還沒有天氣定位時的預設位置（台北車站）。
pub const DEFAULT_HOME: (f64, f64) = (25.0330, 121.5654);
/// 單次抓取的大小上限，避免異常回應把記憶體吃光。
const MAX_BODY: usize = 4 * 1024 * 1024;

/// 警報類型；決定島上的顏色、分組與有沒有地震倒數。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Quake,
    Weather,
    Hydro,
    Closure,
    School,
    Drill,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Quake,
        Kind::Weather,
        Kind::Hydro,
        Kind::Closure,
        Kind::School,
        Kind::Drill,
        Kind::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Quake => "地震",
            Kind::Weather => "氣象",
            Kind::Hydro => "水文",
            Kind::Closure => "道路",
            Kind::School => "停班停課",
            Kind::Drill => "演習",
            Kind::Other => "其他",
        }
    }

    /// 由 CAP 的 category term 判斷類型。
    pub fn from_category(term: &str) -> Kind {
        let t = term.trim();
        match t {
            "地震" | "海嘯" | "地震速報" => Kind::Quake,
            "強風" | "降雨" | "豪雨" | "低溫" | "高溫" | "颱風" | "濃霧" | "雷雨" | "冰雹" => Kind::Weather,
            "水庫放流" | "河川水位" | "土石流" | "淹水" | "水利" => Kind::Hydro,
            "道路封閉" | "交通管制" | "橋梁" => Kind::Closure,
            "停班停課" | "停班" | "停課" => Kind::School,
            "演習" | "防空" | "萬安" | "民安" | "防空演習" | "萬安演習" | "民安演習" | "全民防衛" => Kind::Drill,
            _ => {
                // 平台分類常帶地名或後綴（「地震速報」「防空演習」），用包含關係兜底。
                if t.contains("演習") || t.contains("防空") || t.contains("萬安") {
                    Kind::Drill
                } else if t.contains("地震") || t.contains("海嘯") {
                    Kind::Quake
                } else if t.contains("停班") || t.contains("停課") {
                    Kind::School
                } else if t.contains("水庫") || t.contains("河川") || t.contains("土石流") || t.contains("淹水") {
                    Kind::Hydro
                } else if t.contains("風") || t.contains("雨") || t.contains("溫") || t.contains("颱風") || t.contains("霧") {
                    Kind::Weather
                } else if t.contains("道路") || t.contains("交通") {
                    Kind::Closure
                } else {
                    Kind::Other
                }
            }
        }
    }

    /// 島上用的主色（R, G, B）。
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Kind::Quake => (255, 96, 92),
            Kind::Weather => (255, 159, 67),
            Kind::Hydro => (86, 170, 255),
            Kind::Closure => (255, 214, 102),
            Kind::School => (130, 214, 146),
            Kind::Drill => (200, 160, 255),
            Kind::Other => (170, 170, 176),
        }
    }
}

/// 地震專屬資訊：CAP 檔裡的震央、深度、規模與最大震度。
#[derive(Clone, Debug, PartialEq)]
pub struct Quake {
    /// 發震時刻（Unix epoch 秒）。
    pub origin: f64,
    pub lat: f64,
    pub lon: f64,
    /// 震源深度（公里）。
    pub depth_km: f64,
    pub magnitude: f64,
    /// 震央地名，例如「花蓮縣近海」。
    pub place: String,
    /// 最大震度字串，例如「4級」。
    pub max_intensity: String,
}

/// 一筆警報。
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub id: String,
    pub kind: Kind,
    /// 發布機關，例如「中央氣象署」。
    pub org: String,
    /// 標題，例如「地震」「水庫放流」。
    pub title: String,
    /// 摘要／說明。
    pub summary: String,
    /// CAP 分類字串，原始值。
    pub category: String,
    /// 發布時刻（Unix epoch 秒）。
    pub sent: f64,
    /// 詳細的 CAP 檔網址（可能為空）。
    pub cap: String,
    /// 給人看的頁面。
    pub web: String,
    /// 影響範圍（沒有就空字串）。
    pub area: String,
    /// 地震才有。
    pub quake: Option<Quake>,
}

impl Alert {
    /// 通知用的一行摘要。
    pub fn line(&self, home: (f64, f64), now: f64) -> String {
        match &self.quake {
            Some(q) => quake_line(q, home, now),
            None => {
                let text = if self.summary.is_empty() { self.title.clone() } else { self.summary.clone() };
                // 通知也要講清楚在哪：區域不在摘要裡就補在最前面。
                if !self.area.is_empty() && !text.contains(&self.area) {
                    clip(&format!("{} · {}", self.area, text), 34)
                } else {
                    clip(&text, 34)
                }
            }
        }
    }
}

/// 地震的一行摘要：「M4.1 花蓮縣近海 · 距 116 km · S 波 33 秒後抵達」。
pub fn quake_line(q: &Quake, home: (f64, f64), now: f64) -> String {
    let km = q.epicentral_km(home);
    let rest = q.arrival(home) - now;
    let arrival = if rest > 0.5 {
        format!("S 波 {:.0} 秒後抵達", rest)
    } else {
        format!("S 波已到 {:.0} 秒", -rest)
    };
    format!("M{:.1} {} · 距 {:.0} km · {}", q.magnitude, q.place, km, arrival)
}

/// 截斷過長的文字，避免島上排版爆掉。
pub fn clip(text: &str, limit: usize) -> String {
    let flat = text.replace(['\n', '\r'], " ").replace("  ", " ");
    let flat = flat.trim();
    if flat.chars().count() <= limit {
        return flat.to_string();
    }
    let mut out: String = flat.chars().take(limit).collect();
    out.push('…');
    out
}

/// 兩點間的大圓距離（公里）。
pub fn haversine_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lon1) = (a.0.to_radians(), a.1.to_radians());
    let (lat2, lon2) = (b.0.to_radians(), b.1.to_radians());
    let dlat = lat2 - lat1;
    let dlon = lon2 - lon1;
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    2.0 * 6371.0 * h.sqrt().clamp(0.0, 1.0).asin()
}

impl Quake {
    /// 震央到自己（地表）的距離。
    pub fn epicentral_km(&self, home: (f64, f64)) -> f64 {
        haversine_km(home, (self.lat, self.lon))
    }

    /// 震源到自己（斜距）：S 波實際走的是這段。
    pub fn hypocentral_km(&self, home: (f64, f64)) -> f64 {
        let d = self.epicentral_km(home);
        (d * d + self.depth_km * self.depth_km).sqrt()
    }

    /// S 波抵達自己位置的時刻（Unix epoch 秒）。
    pub fn arrival(&self, home: (f64, f64)) -> f64 {
        self.origin + self.hypocentral_km(home) / S_WAVE_KMS
    }

    /// 還有幾秒抵達；負值表示已經過去了。
    pub fn countdown(&self, home: (f64, f64), now: f64) -> f64 {
        self.arrival(home) - now
    }
}

/// 解析 ISO 8601 時間（`2026-12-27T23:08:40+08:00`）為 epoch 秒。
pub fn parse_time(text: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|t| t.timestamp() as f64)
}

/// 解析 feed 裡的地震摘要，補不到座標時回傳 None（只用摘要顯示）。
fn parse_cap_quake(xml: &str) -> Option<(Quake, String, String)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let mut lat = None;
    let mut lon = None;
    let mut depth = None;
    let mut origin = None;
    let mut magnitude = None;
    let mut place = None;
    let mut intensity = String::new();
    let mut web = String::new();
    let mut description = String::new();

    for node in doc.descendants().filter(|n| n.is_element()) {
        match node.tag_name().name() {
            "parameter" => {
                let value = |name: &str| {
                    node.children()
                        .find(|c| c.is_element() && c.tag_name().name() == name)
                        .and_then(|c| c.text())
                        .map(|t| t.trim().to_string())
                };
                let (Some(key), Some(value)) = (value("valueName"), value("value")) else {
                    continue;
                };
                match key.as_str() {
                    "EventLatLon" => {
                        // 「24.250,121.784 0.000」：緯度、經度、深度
                        let mut parts = value.split_whitespace();
                        if let Some(pair) = parts.next() {
                            let mut it = pair.split(',');
                            lat = it.next().and_then(|v| v.parse::<f64>().ok());
                            lon = it.next().and_then(|v| v.parse::<f64>().ok());
                        }
                    }
                    "EventDepth" => depth = value.trim_end_matches('公').trim_end_matches('里').parse::<f64>().ok(),
                    "EventOriginTime" => origin = parse_time(&value),
                    "EventLocationName" => place = Some(value),
                    "EventMagnitudeDescription" => {
                        magnitude = value
                            .rsplit(|c: char| !(c.is_ascii_digit() || c == '.'))
                            .next()
                            .and_then(|v| v.parse::<f64>().ok());
                    }
                    "LocalMaxIntensity" if intensity.is_empty() => {
                        intensity = value.split(';').next().unwrap_or("").trim().to_string();
                    }
                    _ => {}
                }
            }
            "web" => {
                if web.is_empty() {
                    web = node.text().unwrap_or("").trim().to_string();
                }
            }
            "description" => {
                if description.is_empty() {
                    description = node.text().unwrap_or("").trim().to_string();
                }
            }
            _ => {}
        }
    }

    let quake = Quake {
        origin: origin?,
        lat: lat?,
        lon: lon?,
        depth_km: depth.unwrap_or(0.0).max(0.0),
        magnitude: magnitude.unwrap_or(0.0),
        place: place.unwrap_or_else(|| "震央不明".into()),
        max_intensity: intensity,
    };
    Some((quake, web, description))
}

/// 從摘要裡拆出影響範圍：feed 的摘要常寫成「…，影響範圍:新竹縣，寶山鄉」。
pub fn area_from_summary(summary: &str) -> String {
    for key in ["影響範圍", "警戒區域", "影響地區", "示警區域"] {
        if let Some(at) = summary.find(key) {
            let rest = summary[at + key.len()..].trim_start_matches([':', '：', ' ', '\u{3000}', '．']);
            let stop = rest.find(['。', '；', ';', '\n']).unwrap_or(rest.len());
            let area = rest[..stop].trim().trim_end_matches(['，', '、', ',']).trim();
            if !area.is_empty() {
                return clip(area, 60);
            }
        }
    }
    String::new()
}

/// 解析 Atom feed；抓不到任何 entry 視為失敗（多半是被平台限流）。
pub fn parse_feed(xml: &str) -> Result<Vec<Alert>, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("feed 解析失敗：{e}"))?;
    let mut out = Vec::new();
    for entry in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "entry")
    {
        let child = |name: &str| {
            entry
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == name)
        };
        let text = |name: &str| child(name).and_then(|c| c.text()).map(|t| t.trim().to_string());
        let id = text("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let category = child("category")
            .and_then(|c| c.attribute("term"))
            .or_else(|| child("event").and_then(|c| c.text()))
            .unwrap_or("")
            .trim()
            .to_string();
        let cap = entry
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "link")
            .filter_map(|c| c.attribute("href"))
            .find(|href| href.ends_with(".cap"))
            .unwrap_or("")
            .to_string();
        let summary = strip_html(&text("summary").unwrap_or_default());
        let area = area_from_summary(&summary);
        out.push(Alert {
            kind: Kind::from_category(&category),
            org: child("author")
                .and_then(|a| {
                    a.children()
                        .find(|c| c.is_element() && c.tag_name().name() == "name")
                })
                .and_then(|n| n.text())
                .map(|t| t.trim().to_string())
                .unwrap_or_default(),
            title: text("title").unwrap_or_else(|| category.clone()),
            summary,
            category,
            sent: text("updated").and_then(|t| parse_time(&t)).unwrap_or(0.0),
            cap,
            web: String::new(),
            area,
            quake: None,
            id,
        });
    }
    if out.is_empty() {
        return Err("feed 沒有內容".into());
    }
    Ok(out)
}

/// 去掉摘要裡少數的 HTML 標籤與實體。
fn strip_html(text: &str) -> String {
    static TAGS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let tags = TAGS.get_or_init(|| regex::Regex::new(r"<[^>]+>").unwrap());
    let flat = tags.replace_all(text, " ");
    flat.replace("&nbsp;", " ")        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 島上保存的警報狀態；存在 `%APPDATA%\Kuidao\alerts.json`。
#[derive(Clone, Debug)]
pub struct State {
    pub items: Vec<Alert>,
    /// 已經提醒過的 id（跨次啟動都記得，避免重開程式又吵一次）。
    pub seen: Vec<String>,
    /// 上次成功抓取的時間（Unix epoch 秒）。
    pub fetched: f64,
    /// 上次抓取的錯誤訊息；成功就清空。
    pub error: Option<String>,
    pub enabled: bool,
    /// 自己所在位置；沒有天氣定位時為 None，改用 `DEFAULT_HOME`。
    pub home: Option<(f64, f64)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            seen: Vec::new(),
            fetched: 0.0,
            error: None,
            enabled: true,
            home: None,
        }
    }
}

fn path() -> PathBuf {
    crate::model::config_dir().join("alerts.json")
}

impl State {
    pub fn load() -> Self {
        let Ok(raw) = std::fs::read_to_string(path()) else {
            return Self::default();
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Self::default();
        };
        let mut state = Self::default();
        state.enabled = value.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
        state.seen = value
            .get("seen")
            .and_then(|v| v.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let lat = value.get("home_lat").and_then(|v| v.as_f64());
        let lon = value.get("home_lon").and_then(|v| v.as_f64());
        if let (Some(lat), Some(lon)) = (lat, lon) {
            if lat.abs() <= 90.0 && lon.abs() <= 180.0 {
                state.home = Some((lat, lon));
            }
        }
        state
    }

    pub fn save(&self) {
        let (lat, lon) = self.home.unwrap_or(DEFAULT_HOME);
        let body = serde_json::json!({
            "enabled": self.enabled,
            "home_lat": lat,
            "home_lon": lon,
            "seen": self.seen,
        });
        if let Some(parent) = path().parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path(), body.to_string());
    }

    /// 自己所在位置：優先用天氣頁的定位，其次用存下來的座標，最後才回台北。
    pub fn home(&self) -> (f64, f64) {
        self.home.unwrap_or(DEFAULT_HOME)
    }

    /// 併入新抓到的清單；回傳「這次第一次看到」的警報（呼叫端據此提醒）。
    pub fn accept(&mut self, fresh: Vec<Alert>, now: f64) -> Vec<Alert> {
        let mut new_ones = Vec::new();
        // 第一次啟動只建立基準，不把當下幾十筆既有警報一次全推播。
        let quiet = self.seen.is_empty();
        for alert in fresh {
            if let Some(slot) = self.items.iter_mut().find(|a| a.id == alert.id) {
                *slot = alert;
                continue;
            }
            if !self.seen.iter().any(|id| id == &alert.id) {
                new_ones.push(alert.clone());
                self.seen.push(alert.id.clone());
            }
            self.items.push(alert);
        }
        self.items
            .sort_by(|a, b| b.sent.partial_cmp(&a.sent).unwrap_or(std::cmp::Ordering::Equal));
        self.items.truncate(MAX_ITEMS);
        if self.seen.len() > MAX_SEEN {
            let drop = self.seen.len() - MAX_SEEN;
            self.seen.drain(0..drop);
        }
        self.fetched = now;
        self.error = None;
        // 只提醒真的有用的事件：太久以前的舊聞不吵。
        new_ones.retain(|a| now - a.sent < 6.0 * 3600.0);
        if quiet {
            new_ones.clear();
        }
        new_ones
    }

    /// 最近的地震（`within` 秒內才算「剛剛」）。
    pub fn latest_quake(&self, now: f64, within: f64) -> Option<&Alert> {
        self.items
            .iter()
            .find(|a| a.kind == Kind::Quake && now - a.sent < within)
    }

    /// 非地震的警報，依時間新到舊。
    pub fn others(&self, limit: usize) -> Vec<&Alert> {
        self.items
            .iter()
            .filter(|a| a.kind != Kind::Quake)
            .take(limit)
            .collect()
    }

    /// 頂欄與卡片共用：「12:34 更新」或錯誤提示。
    pub fn status_text(&self) -> String {
        if let Some(error) = &self.error {
            return clip(error, 20);
        }
        if self.fetched <= 0.0 {
            return "尚未取得".into();
        }
        chrono::DateTime::from_timestamp(self.fetched as i64, 0)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%H:%M 更新")
                    .to_string()
            })
            .unwrap_or_else(|| "已更新".into())
    }
}

/// CAP 裡的影響範圍（`<areaDesc>`），沒有就空字串。
fn cap_area(xml: &str) -> String {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return String::new();
    };
    doc.descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "areaDesc")
        .filter_map(|n| n.text())
        .map(|t| t.trim().to_string())
        .find(|t| !t.is_empty())
        .map(|t| clip(&t, 60))
        .unwrap_or_default()
}

/// 抓一次 feed（含地震的 CAP 細節）；在背景執行緒呼叫。
pub fn fetch_all() -> Result<Vec<Alert>, String> {
    let feed = request(FEED_URL)?;
    let mut items = parse_feed(&feed)?;
    // 地震只補最近三筆的 CAP，減少請求數；平台會限流。
    let quake_ids: Vec<String> = items
        .iter()
        .filter(|a| a.kind == Kind::Quake && !a.cap.is_empty())
        .take(3)
        .map(|a| a.id.clone())
        .collect();
    for id in quake_ids {
        let Some(index) = items.iter().position(|a| a.id == id) else {
            continue;
        };
        let url = items[index].cap.clone();
        let Ok(cap) = request(&url) else { continue };
        if items[index].area.is_empty() {
            items[index].area = cap_area(&cap);
        }
        if let Some((quake, web, description)) = parse_cap_quake(&cap) {
            if items[index].summary.is_empty() {
                items[index].summary = description;
            }
            items[index].web = web;
            items[index].quake = Some(quake);
        }
    }
    items.sort_by(|a, b| b.sent.partial_cmp(&a.sent).unwrap_or(std::cmp::Ordering::Equal));
    items.truncate(MAX_ITEMS);
    Ok(items)
}

fn request(url: &str) -> Result<String, String> {
    use std::io::Read;
    let response = ureq::get(url)
        .set(
            "User-Agent",
            concat!("Kuidao/", env!("CARGO_PKG_VERSION"), " (Windows)"),
        )
        .set("Accept", "application/xml,text/xml,*/*")
        .timeout(std::time::Duration::from_secs(12))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("HTTP {code}"),
            other => other.to_string(),
        })?;
    let mut body = String::new();
    response
        .into_reader()
        .take(MAX_BODY as u64)
        .read_to_string(&mut body)
        .map_err(|e| e.to_string())?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:cap="urn:oasis:names:tc:emergency:cap:1.1">
  <entry>
    <id>WRA_ReservoirWarn_1</id>
    <title>水庫放流</title>
    <updated>2026-12-27T23:08:40+08:00</updated>
    <author><name>水利署</name></author>
    <link rel="alternate" href="https://alerts.ncdr.nat.gov.tw/a.cap" />
    <summary type="html">寶山第二水庫放水，影響範圍:新竹縣，寶山鄉</summary>
    <category term="水庫放流" />
  </entry>
  <entry>
    <id>CWA-EQ115083</id>
    <title>地震</title>
    <updated>2026-12-21T17:27:42+08:00</updated>
    <author><name>中央氣象署</name></author>
    <link rel="alternate" href="https://alerts.ncdr.nat.gov.tw/b.cap" />
    <summary type="html">12/21 17:23 花蓮縣近海規模 4.1</summary>
    <category term="地震" />
  </entry>
</feed>"#;

    #[test]
    fn feed_parses_entries_and_kinds() {
        let items = parse_feed(FEED).expect("feed 應可解析");
        assert_eq!(items.len(), 2);
        let quake = items.iter().find(|a| a.kind == Kind::Quake).expect("要有地震");
        assert_eq!(quake.org, "中央氣象署");
        assert_eq!(quake.cap, "https://alerts.ncdr.nat.gov.tw/b.cap");
        assert!(quake.sent > 0.0);
        let hydro = items.iter().find(|a| a.kind == Kind::Hydro).expect("要有水庫");
        assert!(hydro.summary.starts_with("寶山第二水庫"));
        assert!(!hydro.summary.contains('<'), "摘要要去掉標籤");
        assert_eq!(hydro.area, "新竹縣，寶山鄉", "摘要裡的影響範圍要拆出來");
    }

    #[test]
    fn area_is_read_from_summary_variants() {
        assert_eq!(area_from_summary("低溫特報，影響範圍:新竹縣、苗栗縣"), "新竹縣、苗栗縣");
        assert_eq!(area_from_summary("陸上強風特報 影響範圍：桃園市、新竹市。請注意"), "桃園市、新竹市");
        assert_eq!(area_from_summary("示警區域 基隆市；其他"), "基隆市");
        assert_eq!(area_from_summary("沒有寫範圍的說明"), "");
        assert!(area_from_summary(&format!("影響範圍:{}", "臺北市".repeat(40))).chars().count() <= 61);
    }

    #[test]
    fn empty_feed_is_an_error() {
        assert!(parse_feed("<feed xmlns=\"http://www.w3.org/2005/Atom\"></feed>").is_err());
        assert!(parse_feed("not xml").is_err());
    }

    #[test]
    fn distance_and_arrival_match_known_geometry() {
        let taipei = (25.0330, 121.5654);
        let hualien = (23.9910, 121.6010);
        let km = haversine_km(taipei, hualien);
        assert!((km - 115.8).abs() < 2.0, "台北到花蓮約 116 km，實得 {km}");
        assert!(haversine_km(taipei, taipei) < 0.001);

        let quake = Quake {
            origin: 1_000.0,
            lat: hualien.0,
            lon: hualien.1,
            depth_km: 14.9,
            magnitude: 4.1,
            place: "花蓮縣近海".into(),
            max_intensity: "4級".into(),
        };
        // 斜距比地表距離長，所以抵達時間一定比純地表估算晚。
        assert!(quake.hypocentral_km(taipei) > quake.epicentral_km(taipei));
        let arrival = quake.arrival(taipei);
        let expect = 1_000.0 + quake.hypocentral_km(taipei) / S_WAVE_KMS;
        assert!((arrival - expect).abs() < 1e-6);
        assert!(quake.countdown(taipei, 1_000.0) > 25.0, "橫波至少要跑 30 秒上下");
        assert!(quake.countdown(taipei, arrival + 5.0) < 0.0, "過了就轉負");
        let line = quake_line(&quake, taipei, 1_000.0);
        assert!(line.contains("M4.1") && line.contains("花蓮縣近海") && line.contains("km"));
    }

    #[test]
    fn category_mapping_covers_all_four_families() {
        assert_eq!(Kind::from_category("地震"), Kind::Quake);
        assert_eq!(Kind::from_category("強風"), Kind::Weather);
        assert_eq!(Kind::from_category("豪雨"), Kind::Weather);
        assert_eq!(Kind::from_category("水庫放流"), Kind::Hydro);
        assert_eq!(Kind::from_category("土石流"), Kind::Hydro);
        assert_eq!(Kind::from_category("停班停課"), Kind::School);
        assert_eq!(Kind::from_category("防空演習"), Kind::Drill);
        assert_eq!(Kind::from_category("道路封閉"), Kind::Closure);
        assert_eq!(Kind::from_category("不認識"), Kind::Other);
    }
}
