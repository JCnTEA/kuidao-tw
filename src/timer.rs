//! 計時器：碼錶、倒數與指定日期倒數。
//!
//! 以前是內建 JS 插件（`tw.kuidao.countdown`），現在收進程式本體：
//! 島上多一頁「計時器」，狀態直接寫在 `%APPDATA%\Kuidao\timer.json`，
//! 不經過插件沙箱，關掉插件也不影響計時。

use std::path::PathBuf;

/// 計時模式。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Stopwatch,
    Countdown,
    Date,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Stopwatch, Mode::Countdown, Mode::Date];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Stopwatch => "碼錶",
            Mode::Countdown => "倒數",
            Mode::Date => "日期",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Mode::Stopwatch => "stopwatch",
            Mode::Countdown => "countdown",
            Mode::Date => "date",
        }
    }

    pub fn parse(text: &str) -> Mode {
        match text {
            "countdown" => Mode::Countdown,
            "date" => Mode::Date,
            _ => Mode::Stopwatch,
        }
    }
}

/// 倒數的預設長度（秒）：還沒加時間就是 00:00。
pub const DEFAULT_DURATION: f64 = 0.0;
/// 倒數最短／最長（秒）：可以歸零到 0，最長 24 小時。
pub const MIN_DURATION: f64 = 0.0;
pub const MAX_DURATION: f64 = 24.0 * 60.0 * 60.0;
/// 未指定日期時的預設距離（天）。
pub const DEFAULT_DATE_DAYS: f64 = 30.0;

pub struct Timer {
    pub mode: Mode,
    pub running: bool,
    /// 碼錶／倒數已累計的秒數。
    pub elapsed: f64,
    /// 倒數的設定長度（秒）。
    pub duration: f64,
    /// 日期模式的目標時間（Unix epoch 秒），0 表示尚未設定。
    pub target: f64,
    /// 到點時顯示的文字。
    pub end_text: String,
    /// 這一輪是否已經響過（避免同一次結束重複提醒）。
    pub finished: bool,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            mode: Mode::Stopwatch,
            running: false,
            elapsed: 0.0,
            duration: DEFAULT_DURATION,
            target: 0.0,
            end_text: "時間到".into(),
            finished: false,
        }
    }
}

/// 現在的 Unix epoch 秒（含小數）。
pub fn now_epoch() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn path() -> PathBuf {
    crate::model::config_dir().join("timer.json")
}

impl Timer {
    pub fn load() -> Self {
        let Ok(raw) = std::fs::read_to_string(path()) else {
            return Self::default();
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Self::default();
        };
        let mut timer = Self::default();
        if let Some(mode) = value.get("mode").and_then(|v| v.as_str()) {
            timer.mode = Mode::parse(mode);
        }
        timer.duration = value
            .get("duration")
            .and_then(|v| v.as_f64())
            .map(|v| v.clamp(MIN_DURATION, MAX_DURATION))
            .unwrap_or(DEFAULT_DURATION);
        timer.elapsed = value
            .get("elapsed")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(0.0);
        timer.target = value.get("target").and_then(|v| v.as_f64()).unwrap_or(0.0);
        timer.end_text = value
            .get("end_text")
            .and_then(|v| v.as_str())
            .filter(|text| !text.trim().is_empty())
            .unwrap_or("時間到")
            .chars()
            .take(24)
            .collect();
        // 重開程式後不自動續跑，避免時間跳得莫名其妙；已累計的時間仍保留。
        timer.running = false;
        let _ = value.get("running");
        timer
    }

    pub fn save(&self) {
        let body = serde_json::json!({
            "mode": self.mode.key(),
            "running": self.running,
            "elapsed": self.elapsed,
            "duration": self.duration,
            "target": self.target,
            "end_text": self.end_text,
        });
        if let Some(parent) = path().parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path(), body.to_string());
    }

    /// 這一輪的總長（秒）：碼錶沒有上限，回傳已用的時間。
    pub fn total(&self) -> f64 {
        match self.mode {
            Mode::Countdown => self.duration,
            _ => self.elapsed.max(1.0),
        }
    }

    /// 顯示用的主數字（秒）：碼錶是已用時間，倒數是剩餘時間。
    pub fn shown_secs(&self, now: f64) -> f64 {
        match self.mode {
            Mode::Stopwatch => self.elapsed,
            Mode::Countdown => (self.duration - self.elapsed).max(0.0),
            Mode::Date => {
                if self.target <= 0.0 {
                    0.0
                } else {
                    (self.target - now).max(0.0)
                }
            }
        }
    }

    /// 進度（0..1）：倒數是剩餘比例，碼錶是這一分鐘的比例，日期是一天內的比例。
    pub fn progress(&self, now: f64) -> f32 {
        match self.mode {
            Mode::Stopwatch => ((self.elapsed % 60.0) / 60.0) as f32,
            Mode::Countdown => {
                if self.duration <= 0.0 {
                    0.0
                } else {
                    ((self.duration - self.elapsed) / self.duration).clamp(0.0, 1.0) as f32
                }
            }
            Mode::Date => {
                if self.target <= 0.0 {
                    0.0
                } else {
                    let rest = (self.target - now).max(0.0);
                    ((rest % 86_400.0) / 86_400.0) as f32
                }
            }
        }
    }

    pub fn start_stop(&mut self) {
        if self.mode == Mode::Date {
            return;
        }
        if self.running {
            self.running = false;
        } else {
            if self.mode == Mode::Countdown && self.duration <= 0.0 {
                // 00:00 還沒有長度可倒數，先按右邊的 +1 秒／+1 分。
                return;
            }
            if self.mode == Mode::Countdown && self.elapsed >= self.duration {
                self.elapsed = 0.0;
            }
            self.running = true;
            self.finished = false;
        }
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.elapsed = 0.0;
        self.finished = false;
        // 歸零是「重新來過」，不是「這輪重跑」：倒數的長度、日期的目標一起清掉，
        // 按下去數字回到 00:00，要重新加時間／重新指定日期。
        match self.mode {
            Mode::Countdown => self.duration = DEFAULT_DURATION,
            Mode::Date => self.target = 0.0,
            Mode::Stopwatch => {}
        }
    }

    /// 往前推進 `dt` 秒；回傳這次是否剛好到點（呼叫端負責提醒）。
    pub fn advance(&mut self, dt: f64) -> bool {
        if !self.running || self.mode == Mode::Date {
            return false;
        }
        self.elapsed += dt.max(0.0);
        if self.mode == Mode::Countdown && self.elapsed >= self.duration {
            self.elapsed = self.duration;
            self.running = false;
            if !self.finished {
                self.finished = true;
                return true;
            }
        }
        false
    }

    /// 日期模式到點（或已過）時回傳一次 true。
    pub fn date_due(&mut self, now: f64) -> bool {
        if self.mode != Mode::Date || self.target <= 0.0 || self.finished {
            return false;
        }
        if now >= self.target {
            self.finished = true;
            return true;
        }
        false
    }

    /// 倒數加減分鐘（可負），夾在 10 秒～24 小時之間。
    pub fn nudge_minutes(&mut self, minutes: f64) {
        let next = (self.duration + minutes * 60.0).clamp(MIN_DURATION, MAX_DURATION);
        self.duration = next;
        if self.elapsed > next {
            self.elapsed = 0.0;
            self.running = false;
        }
        self.finished = false;
    }

    /// 倒數時長加減秒數：一分鐘以內的微調走這裡，才能設出 00:10 這種長度。
    pub fn nudge_seconds(&mut self, seconds: f64) {
        let next = (self.duration + seconds).clamp(MIN_DURATION, MAX_DURATION);
        self.duration = next;
        if self.elapsed > next {
            self.elapsed = 0.0;
            self.running = false;
        }
        self.finished = false;
    }

    /// 倒數時長加減秒數：介面固定用「−1 分／−1 秒／+1 秒／+1 分」四顆，
    /// 秒數與分鐘都走這條，才設得出 00:10、01:01 這種長度。

    /// 日期模式加減天數。
    pub fn nudge_days(&mut self, days: f64, now: f64) {
        if self.target <= 0.0 {
            self.target = now + DEFAULT_DATE_DAYS * 86_400.0;
        }
        self.target = (self.target + days * 86_400.0).max(now);
        self.finished = false;
    }

    /// 主數字：碼錶 `mm:ss`（超過一小時 `h:mm:ss`），倒數 `mm:ss`，
    /// 日期模式 `N 天 hh:mm`（不到一天只顯示 `hh:mm:ss`）。
    pub fn display(&self, now: f64) -> String {
        let secs = self.shown_secs(now);
        match self.mode {
            Mode::Date if self.target <= 0.0 => "未設定".into(),
            Mode::Date => {
                let total = secs.round() as u64;
                let days = total / 86_400;
                let rest = total % 86_400;
                let (h, m, s) = (rest / 3_600, (rest % 3_600) / 60, rest % 60);
                if days > 0 {
                    format!("{} 天 {:02}:{:02}", days, h, m)
                } else {
                    format!("{:02}:{:02}:{:02}", h, m, s)
                }
            }
            _ => {
                let total = secs.round() as u64;
                if total >= 3_600 {
                    format!("{}:{:02}:{:02}", total / 3_600, (total % 3_600) / 60, total % 60)
                } else {
                    format!("{:02}:{:02}", total / 60, total % 60)
                }
            }
        }
    }

    /// 島上收起時的小字：碼錶／倒數是 `mm:ss`，日期模式是 `N天` 或 `hh:mm`。
    pub fn compact(&self, now: f64) -> String {
        let secs = self.shown_secs(now);
        match self.mode {
            Mode::Date if self.target <= 0.0 => "--:--".into(),
            Mode::Date => {
                let total = secs.round() as u64;
                if total >= 86_400 {
                    format!("{}天", total / 86_400)
                } else {
                    format!("{:02}:{:02}", total / 3_600, (total % 3_600) / 60)
                }
            }
            _ => {
                let total = secs.round() as u64;
                if total >= 3_600 {
                    format!("{}:{:02}", total / 3_600, (total % 3_600) / 60)
                } else {
                    format!("{:02}:{:02}", total / 60, total % 60)
                }
            }
        }
    }

    /// 現在是否該在島上露出一格（收起狀態用）。
    pub fn active(&self, now: f64) -> bool {
        match self.mode {
            // 到點後仍留一格，島上才看得到「時間到」，按歸零或重新開始才收起來。
            Mode::Stopwatch | Mode::Countdown => self.running || self.finished,
            Mode::Date => {
                if self.finished {
                    return true;
                }
                self.target > 0.0 && self.target - now > 0.0 && self.target - now < 30.0 * 86_400.0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopwatch_counts_up_and_resets() {
        let mut timer = Timer::default();
        assert_eq!(timer.display(0.0), "00:00");
        timer.start_stop();
        assert!(timer.advance(65.0) == false);
        assert_eq!(timer.display(0.0), "01:05");
        timer.start_stop();
        assert!(!timer.running);
        timer.reset();
        assert_eq!(timer.display(0.0), "00:00");
    }

    #[test]
    fn countdown_finishes_once() {
        let mut timer = Timer::default();
        timer.mode = Mode::Countdown;
        timer.duration = 60.0;
        timer.start_stop();
        assert!(!timer.advance(30.0));
        assert_eq!(timer.display(0.0), "00:30");
        assert!(timer.advance(30.0));
        assert!(!timer.running);
        assert!(!timer.advance(1.0), "到點只能提醒一次");
        assert_eq!(timer.display(0.0), "00:00");
        assert!(timer.active(0.0), "到點後島上仍要留一格顯示到點文字");
        timer.reset();
        assert!(!timer.active(0.0), "歸零後收起");
    }

    #[test]
    fn date_mode_shows_days_and_bits() {
        let mut timer = Timer::default();
        timer.mode = Mode::Date;
        timer.target = 3.0 * 86_400.0 + 4.0 * 3_600.0 + 5.0 * 60.0 + 6.0;
        assert_eq!(timer.display(0.0), "3 天 04:05");
        assert_eq!(timer.compact(0.0), "3天");
        timer.target = 3_600.0 * 2.0 + 60.0 * 7.0 + 8.0;
        assert_eq!(timer.display(0.0), "02:07:08");
        assert_eq!(timer.compact(0.0), "02:07");
        assert!(!timer.date_due(0.0));
        assert!(timer.date_due(timer.target + 1.0));
        assert!(!timer.date_due(timer.target + 2.0), "同一次到點只提醒一次");
    }

    #[test]
    fn nudge_minutes_keeps_duration_in_range() {
        let mut timer = Timer::default();
        timer.duration = 60.0;
        timer.nudge_minutes(-5.0);
        assert_eq!(timer.duration, MIN_DURATION);
        timer.duration = MAX_DURATION - 30.0;
        timer.nudge_minutes(5.0);
        assert_eq!(timer.duration, MAX_DURATION);
        timer.nudge_minutes(-1.0);
        assert_eq!(timer.duration, MAX_DURATION - 60.0);
    }

    #[test]
    fn nudge_seconds_sets_short_countdowns() {
        let mut timer = Timer::default();
        timer.mode = Mode::Countdown;
        timer.duration = 60.0;
        timer.nudge_seconds(-10.0);
        assert_eq!(timer.duration, 50.0);
        assert_eq!(timer.display(0.0), "00:50");
        timer.nudge_seconds(-100.0);
        assert_eq!(timer.duration, MIN_DURATION, "最短可以歸零到 0 秒");
        timer.nudge_seconds(10.0);
        assert_eq!(timer.display(0.0), "00:10", "從 0 秒加 10 秒就是 00:10");
        // 固定步幅：秒鍵一次一秒，分鍵一次一分，兩者可以交錯按。
        timer.duration = 60.0;
        timer.nudge_seconds(-1.0);
        assert_eq!(timer.display(0.0), "00:59", "−1 秒要能設出 59 秒");
        timer.nudge_seconds(1.0);
        timer.nudge_seconds(1.0);
        assert_eq!(timer.display(0.0), "01:01", "+1 秒可以讓整分變成 1 分 1 秒");
        timer.nudge_minutes(1.0);
        assert_eq!(timer.display(0.0), "02:01", "+1 分只動分鐘，保留秒數");
        timer.nudge_minutes(-2.0);
        assert_eq!(timer.display(0.0), "00:01", "分鍵往下扣到 0 秒為止，這裡剩 1 秒");
    }

    #[test]
    fn mode_round_trips_through_key() {
        for mode in Mode::ALL {
            assert_eq!(Mode::parse(mode.key()), mode);
        }
    }

    #[test]
    fn reset_clears_the_countdown_length_back_to_zero() {
        let mut timer = Timer::default();
        timer.mode = Mode::Countdown;
        timer.duration = 10.0;
        timer.elapsed = 4.0;
        timer.running = true;
        timer.reset();
        assert!(!timer.running);
        assert_eq!(timer.duration, 0.0, "歸零要把倒數長度清掉");
        assert_eq!(timer.display(0.0), "00:00", "歸零後主數字回到 00:00");
        // 00:00 按開始不會偷偷倒數，要先加時間。
        timer.start_stop();
        assert!(!timer.running, "沒有長度就不啟動");
        timer.nudge_seconds(1.0);
        assert_eq!(timer.display(0.0), "00:01", "加一秒就從零開始算");
        timer.start_stop();
        assert!(timer.running);
        timer.reset();
        assert_eq!(timer.display(0.0), "00:00");
    }

    #[test]
    fn date_reset_forgets_the_target() {
        let mut timer = Timer::default();
        timer.mode = Mode::Date;
        timer.target = 1_000.0;
        timer.finished = true;
        timer.reset();
        assert_eq!(timer.target, 0.0, "歸零後回到未指定日期");
        assert_eq!(timer.display(0.0), "未設定");
    }

}
