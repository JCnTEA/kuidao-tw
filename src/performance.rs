//! 模塊開啟時獨立保留最近一分鐘的採樣，界面可見時才請求重繪。
use eframe::egui;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Metric {
    Cpu, Gpu, Ram, Vram, GpuTemp, CpuTemp, Download, Upload, Read, Write,
}

impl Metric {
    pub(crate) const ALL: [Self; 10] = [
        Self::Cpu, Self::Gpu, Self::Ram, Self::Vram, Self::GpuTemp, Self::CpuTemp,
        Self::Download, Self::Upload, Self::Read, Self::Write,
    ];
    pub(crate) const RATE_PAIRS: [[Self; 2]; 2] = [
        [Self::Download, Self::Upload],
        [Self::Read, Self::Write],
    ];
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU", Self::Gpu => "GPU", Self::Ram => "記憶體", Self::Vram => "顯存",
            Self::GpuTemp => "顯卡溫度", Self::CpuTemp => "CPU 溫度", Self::Download => "下載", Self::Upload => "上傳",
            Self::Read => "磁盤讀", Self::Write => "磁盤寫",
        }
    }
    pub(crate) fn bit(self) -> u16 { 1 << self as u16 }
    pub(crate) fn rate_label(self) -> Option<&'static str> {
        match self {
            Self::Download => Some("↓"),
            Self::Upload => Some("↑"),
            Self::Read => Some("讀"),
            Self::Write => Some("寫"),
            _ => None,
        }
    }
    fn width(self) -> f32 {
        match self {
            Self::Cpu | Self::Gpu | Self::Ram => 52.,
            Self::Vram | Self::GpuTemp | Self::CpuTemp => 68.,
            _ => BarStyle::RATE_WIDTH,
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarStyle {
    #[default]
    Gauges,
    Pulse,
    Network,
    Dashboard,
    Custom,
    Cores,
}
impl BarStyle {
    pub(crate) const RATE_WIDTH: f32 = 66.;
    pub(crate) fn value_columns(mask: u16) -> impl Iterator<Item = (Metric, Option<Metric>, f32)> {
        let mut metrics = Metric::ALL.into_iter().filter(move |m| mask & m.bit() != 0 && m.rate_label().is_none());
        let stacked = mask.count_ones() > 3;
        std::iter::from_fn(move || {
            let first = metrics.next()?;
            let second = if stacked { metrics.next() } else { None };
            let width = second.map_or(first.width(), |m| first.width().max(m.width()));
            Some((first, second, width))
        })
    }
    pub(crate) fn rate_columns(mask: u16) -> impl Iterator<Item = [Option<Metric>; 2]> {
        Metric::RATE_PAIRS.into_iter()
            .map(move |pair| pair.map(|m| (mask & m.bit() != 0).then_some(m)))
            .filter(|pair| pair.iter().any(Option::is_some))
    }
    /// 側邊停靠時佔的高度：和橫條同樣的內容豎著排。
    pub(crate) fn side_height(self, mask: u16) -> f32 {
        match self {
            Self::Custom => {
                let values = Metric::ALL.into_iter().filter(|m| mask & m.bit() != 0 && m.rate_label().is_none()).count();
                (values + Self::rate_columns(mask).count()) as f32 * 23.
            }
            Self::Gauges => 90.,
            Self::Dashboard => 158.,
            Self::Cores | Self::Pulse => 46.,
            Self::Network => 34.,
        }
    }
    pub(crate) const ALL: [Self; 6] = [Self::Custom, Self::Gauges, Self::Cores, Self::Pulse, Self::Network, Self::Dashboard];
    pub(crate) fn width(self, mask: u16) -> f32 {
        match self {
            Self::Custom => Self::value_columns(mask).map(|(_, _, w)| w).sum::<f32>()
                + Self::rate_columns(mask).count() as f32 * Self::RATE_WIDTH,
            Self::Gauges => 146.,
            Self::Pulse => 78.,
            Self::Cores => 104.,
            Self::Network => 88.,
            Self::Dashboard => 308.,
        }
    }
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Gauges => "gauges",
            Self::Pulse => "pulse",
            Self::Network => "network",
            Self::Dashboard => "dashboard",
            Self::Custom => "custom",
            Self::Cores => "cores",
        }
    }
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Gauges => "三聯環",
            Self::Pulse => "CPU 脈衝",
            Self::Network => "上下行",
            Self::Dashboard => "綜合監測",
            Self::Custom => "自由搭配",
            Self::Cores => "核心點陣",
        }
    }
    /// 設定裡樣式卡片上的一句話概括。
    pub(crate) fn summary(self) -> &'static str {
        match self {
            Self::Gauges => "CPU、顯卡、記憶體",
            Self::Pulse => "佔用率與負載曲線",
            Self::Network => "下載與上傳速度",
            Self::Dashboard => "負載、網速與磁盤",
            Self::Custom => "勾選想看的指標",
            Self::Cores => "每個邏輯處理器一列燈",
        }
    }
    pub(crate) fn parse(key: &str) -> Self {
        Self::ALL.into_iter().find(|v| v.key() == key).unwrap_or_default()
    }
}
/// 展開頁：總覽，以及五類硬件各自的詳情頁。
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    #[default]
    Overview,
    Cpu,
    Gpu,
    Memory,
    Disk,
    Network,
}
impl View {
    pub(crate) const ALL: [Self; 6] = [Self::Overview, Self::Cpu, Self::Gpu, Self::Memory, Self::Disk, Self::Network];
    /// 詳情頁（頁籤條裡的五項）。
    pub(crate) const DETAILS: [Self; 5] = [Self::Cpu, Self::Gpu, Self::Memory, Self::Disk, Self::Network];
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
            Self::Memory => "memory",
            Self::Disk => "disk",
            Self::Network => "network",
        }
    }
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Overview => "總覽",
            Self::Cpu => "CPU",
            Self::Gpu => "顯卡",
            Self::Memory => "記憶體",
            Self::Disk => "磁盤",
            Self::Network => "網路",
        }
    }
    /// 舊版的「趨勢 / 明細」等未知取值都回到總覽。
    pub(crate) fn parse(key: &str) -> Self {
        Self::ALL.into_iter().find(|v| v.key() == key).unwrap_or_default()
    }
}

/// 一個程序（同名進程合併）在最近一秒的處理器佔用和私有內存。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Process {
    pub name: String,
    pub cpu: f32,
    pub memory: u64,
    /// 最近一秒的讀寫字節數（檔案、管道等全部讀寫，不只磁盤）。
    pub io: f32,
    /// 同名進程裡內存最多的那個進程號，用來找程序檔案取圖標。
    pub pid: usize,
    /// 程序圖標（32 px），取不到時為空，界面畫首字母。
    pub icon: Option<std::sync::Arc<eframe::egui::ColorImage>>,
}

impl Process {
    /// 榜單與列表顯示的名稱：去掉結尾的 .exe，其餘照取樣原樣保留（含大小寫）。
    pub(crate) fn display_name(&self) -> &str {
        let name = self.name.as_str();
        match name.len().checked_sub(4) {
            Some(end) if name.get(end..).is_some_and(|ext| ext.eq_ignore_ascii_case(".exe")) => &name[..end],
            _ => name,
        }
    }
}
/// 一個本機固定磁盤分區的容量。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Volume {
    pub letter: char,
    pub used: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Reading {
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub memory: Option<(u64, u64)>,
    pub gpu_name: String,
    pub gpu_temp: Option<f32>,
    /// CPU 溫度（攝氏）；沒有可讀的感測器時為空。
    pub cpu_temp: Option<f32>,
    pub video_memory: Option<(u64, u64)>,
    /// 共享顯存（顯卡借用的系統內存）的已用和上限；核顯主要用它。
    pub shared_memory: Option<(u64, u64)>,
    /// 各類顯卡引擎（3D、影片解碼……）的佔用率，同類取最忙的那個。
    pub gpu_engines: Vec<(&'static str, f32)>,
    pub network: [Option<f32>; 2],
    pub disk: [Option<f32>; 2],
    /// 處理器時間裡內核態所佔的百分比（相對全部邏輯處理器）。
    pub cpu_kernel: Option<f32>,
    /// 每個邏輯處理器的佔用率。
    pub cores: Vec<f32>,
    pub cpu_mhz: Option<f32>,
    /// 內存構成：系統緩存與內核常駐（非分頁池）字節數。
    pub memory_cache: Option<u64>,
    pub memory_kernel: Option<u64>,
    /// 真正空著的內存（空閒 + 已清零頁）。可用 = 備用緩存 + 它。
    pub memory_free: Option<u64>,
    /// 磁盤活動時間百分比。
    pub disk_active: Option<f32>,
    /// 當前網卡的鏈路速率（比特每秒）與網卡啟用以來的累計收發字節。
    pub link_speed: Option<u64>,
    pub net_total: Option<[u64; 2]>,
    /// 展開頁打開時才統計的程序排行。
    pub by_cpu: Vec<Process>,
    pub by_memory: Vec<Process>,
    pub by_io: Vec<Process>,
    pub volumes: Vec<Volume>,
}
/// 詳情列表最多列幾名程序：總覽只看前四，CPU、內存詳情可以滾動看完這些。
pub(crate) const LIST_LEN: usize = 10;

impl Reading {
    /// 程序排行、內存構成和分區只在展開頁顯示時才統計。島收起後、或剛展開還沒算出新一輪時，
    /// 沿用上一次的結果，展開時列表直接就在，下一秒再換成新的，不會每次從空白載入。
    pub fn keep_lists(&mut self, previous: Reading) {
        if self.by_memory.is_empty() {
            self.by_memory = previous.by_memory;
            self.by_cpu = previous.by_cpu;
            self.by_io = previous.by_io;
            self.memory_cache = self.memory_cache.or(previous.memory_cache);
            self.memory_kernel = self.memory_kernel.or(previous.memory_kernel);
            if self.volumes.is_empty() {
                self.volumes = previous.volumes;
            }
        } else if self.by_cpu.is_empty() && self.by_io.is_empty() {
            // 剛開始統計的第一秒只有內存，CPU 和讀寫要兩次採樣才算得出。
            self.by_cpu = previous.by_cpu;
            self.by_io = previous.by_io;
        }
    }

    pub fn ram(&self) -> Option<f32> {
        self.memory
            .filter(|&(_, total)| total > 0)
            .map(|(used, total)| 100. * used as f32 / total as f32)
    }
}

#[derive(Default)]
pub(crate) struct Monitor {
    pub latest: Reading,
    pub history: VecDeque<(Instant, Reading)>,
    /// 島內正在看的頁面；切到別的頁面或點常駐指標時清空，下次展開回到設定裡選的頁面。
    pub view: Option<View>,
    /// 最近看過的詳情頁，退回總覽的過渡裡繼續畫它。
    pub last_detail: View,
    /// CPU、內存詳情的程序列表滾過了幾名；`list_view` 記著是哪一頁的，換頁時回到頂部。
    pub list_first: usize,
    pub list_view: View,
    /// 省電節奏：未展開詳情時把效能量測放慢，避免 i3／筆電每秒輪詢。
    eco: bool,
    #[cfg(windows)]
    worker: Option<Worker>,
}

#[cfg(windows)]
struct Worker {
    stop: std::sync::mpsc::Sender<()>,
    visible: std::sync::Arc<std::sync::atomic::AtomicBool>,
    detail: std::sync::Arc<std::sync::atomic::AtomicBool>,
    temperature: std::sync::Arc<std::sync::atomic::AtomicBool>,
    eco: std::sync::Arc<std::sync::atomic::AtomicBool>,
    samples: std::sync::Arc<std::sync::Mutex<VecDeque<(Instant, Reading)>>>,
}
#[cfg(windows)]
impl Worker {
    fn start(ctx: egui::Context, visible: bool, temperature: bool, eco: bool) -> Self {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            mpsc, Arc, Mutex,
        };
        let (stop, stopped) = mpsc::channel();
        let samples = Arc::new(Mutex::new(VecDeque::with_capacity(60)));
        let output = Arc::clone(&samples);
        let visible = Arc::new(AtomicBool::new(visible));
        let repaint = Arc::clone(&visible);
        let detail = Arc::new(AtomicBool::new(false));
        let wants_detail = Arc::clone(&detail);
        let temperature = Arc::new(AtomicBool::new(temperature));
        let wants_temperature = Arc::clone(&temperature);
        let eco = Arc::new(AtomicBool::new(eco));
        let wants_eco = Arc::clone(&eco);
        std::thread::spawn(move || {
            let mut sampler = windows::Sampler::default();
            loop {
                let at = Instant::now();
                let reading = sampler.read(at, wants_detail.load(Ordering::Relaxed), wants_temperature.load(Ordering::Relaxed));
                {
                    let mut queue = output.lock().unwrap();
                    if queue.len() == 60 {
                        queue.pop_front();
                    }
                    queue.push_back((at, reading));
                }
                if repaint.load(Ordering::Relaxed) {
                    ctx.request_repaint();
                }
                let interval = if wants_eco.load(Ordering::Relaxed) && !wants_detail.load(Ordering::Relaxed) {
                    Duration::from_secs(3)
                } else {
                    Duration::from_secs(1)
                };
                let wait = interval.saturating_sub(at.elapsed());
                if !matches!(stopped.recv_timeout(wait), Err(mpsc::RecvTimeoutError::Timeout)) {
                    break;
                }
            }
        });
        Self { stop, visible, detail, temperature, eco, samples }
    }
}
#[cfg(windows)]
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

impl Monitor {
    /// 由界面每幀同步；只影響背景取樣間隔，不改變已顯示的數據。
    pub fn set_eco(&mut self, eco: bool) {
        self.eco = eco;
        #[cfg(windows)]
        if let Some(worker) = &self.worker {
            worker.eco.store(eco, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// `detail`：展開頁正在顯示，需要逐核、程序排行等較重的統計。
    pub fn tick(&mut self, enabled: bool, visible: bool, detail: bool, temperature: bool, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            if !enabled {
                if self.worker.take().is_some() {
                    self.latest = Reading::default();
                    self.history.clear();
                }
                return;
            }
            let eco = self.eco;
            let worker = self.worker.get_or_insert_with(|| Worker::start(ctx.clone(), visible, temperature, eco));
            worker.visible.store(visible, std::sync::atomic::Ordering::Relaxed);
            worker.detail.store(detail, std::sync::atomic::Ordering::Relaxed);
            worker.temperature.store(temperature, std::sync::atomic::Ordering::Relaxed);
            worker.eco.store(eco, std::sync::atomic::Ordering::Relaxed);
            let mut queue = worker.samples.lock().unwrap();
            let Some((_, last)) = queue.back() else {
                return;
            };
            let previous = std::mem::replace(&mut self.latest, last.clone());
            self.latest.keep_lists(previous);
            let now = Instant::now();
            self.history.extend(queue.drain(..));
            while self
                .history
                .front()
                .is_some_and(|(at, _)| self.history.len() > 60 || now.duration_since(*at) >= Duration::from_secs(60))
            {
                self.history.pop_front();
            }
        }
        #[cfg(not(windows))]
        let _ = (enabled, visible, detail, temperature, ctx);
    }
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;
    use ::windows::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };

    fn cpu_seconds() -> f64 {
        let (mut created, mut ended, mut kernel, mut user) = Default::default();
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut ended, &mut kernel, &mut user) }.unwrap();
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        (ticks(kernel) + ticks(user)) as f64 / 1e7
    }

    #[test]
    fn collapsed_readings_keep_the_last_program_lists() {
        let program = |name: &str| Process { name: name.into(), cpu: 1., memory: 1, ..Default::default() };
        let open = Reading { by_cpu: vec![program("a")], by_memory: vec![program("b")], memory_cache: Some(5), ..Default::default() };
        let mut collapsed = Reading::default();
        collapsed.keep_lists(open.clone());
        assert_eq!((collapsed.by_cpu.clone(), collapsed.by_memory.clone(), collapsed.memory_cache), (open.by_cpu.clone(), open.by_memory.clone(), Some(5)));
        let mut warming = Reading { by_memory: vec![program("c")], ..Default::default() };
        warming.keep_lists(open.clone());
        assert_eq!((warming.by_memory[0].name.as_str(), warming.by_cpu.clone()), ("c", open.by_cpu.clone()));
        let mut fresh = Reading { by_memory: vec![program("c")], by_cpu: vec![program("d")], ..Default::default() };
        fresh.keep_lists(open);
        assert_eq!(fresh.by_cpu[0].name, "d");
    }

    #[test]
    #[ignore = "單獨運行以測量實際系統採樣的 CPU 時間"]
    fn continuous_sampling_cost() {
        let ctx = egui::Context::default();
        let mut monitor = Monitor::default();
        monitor.tick(true, false, false, false, &ctx);
        std::thread::sleep(Duration::from_secs(3));
        monitor.tick(true, false, false, false, &ctx);
        let wall = Instant::now();
        let cpu = cpu_seconds();
        std::thread::sleep(Duration::from_secs(45));
        monitor.tick(true, true, true, false, &ctx);
        let elapsed = wall.elapsed().as_secs_f64();
        let used = cpu_seconds() - cpu;
        let count = monitor.history.iter().filter(|(t, _)| *t >= wall).count();
        println!(
            "elapsed={elapsed:.3} cpu_seconds={used:.4} one_core_pct={:.3} samples={count}",
            100. * used / elapsed
        );
        assert!((43..=46).contains(&count));
        assert!(monitor.latest.cpu.is_some() && monitor.latest.memory.is_some());
    }
}
