//! 自動檢查正式版更新；使用者按「檢查更新」時直接開更新視窗並自動下載。
use eframe::egui;
use std::{io::{Read, Write}, path::{Path, PathBuf}, sync::{mpsc::{self, Receiver}, Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

const REPOSITORY: &str = "https://github.com/JCnTEA/kuidao-tw";
const API: &str = "https://api.github.com/repos/JCnTEA/kuidao-tw/releases/latest";
/// 開發版發布線：每次建置都出一個 `v<版本>-tw-dev`，程式內按檢查更新時從這裡挑最新。
const API_DEV: &str = "https://api.github.com/repos/JCnTEA/kuidao-tw/releases?per_page=20";
const RELEASES: &str = "https://github.com/JCnTEA/kuidao-tw/releases/latest";
const STARTUP_WINDOW: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 3600);
const RETRY_INTERVAL: Duration = Duration::from_secs(3600);
const MANUAL_INTERVAL: Duration = Duration::from_secs(30);
#[cfg(windows)]
const INSTALL_PREPARE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
struct Release { version: String, notes: String, page: String, package: Option<Package> }
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct NotesRecord { pub version: String, pub notes: String, pub page: String, pub checked_unix: i64 }
#[derive(Clone, Debug)]
struct Package { url: String, size: u64, hash: String }
enum Event { Checked(Result<Option<Release>, String>), Progress(f32), Ready(PathBuf), Installed, Failed(String) }

#[derive(Default)]
pub(crate) struct State {
    rx: Option<Receiver<Event>>,
    result: Option<Result<Option<Release>, String>>,
    cancel: Option<Arc<AtomicBool>>,
    progress: f32,
    message: String,
    dialog_open: bool,
    focus_requested: bool,
    logo: Option<egui::TextureHandle>,
    startup_check_until: Option<Instant>,
    manual_check_after: Option<Instant>,
    automatic_check_until: Option<Instant>,
    notified_version: Option<String>,
    history_path: Option<PathBuf>,
    latest_notes: Option<NotesRecord>,
    /// 使用者手動按下「檢查更新」：查到有安裝包就直接下載安裝、自動重啟。
    auto_download: bool,
    /// 對話框開啟時立刻開始下載，不必再按「立即更新」。
    auto_start: bool,
    /// 排定時間到了：這輪檢查不論差幾版都直接下載並重啟。
    force_next: bool,
}

/// 排定時間更新：使用者填的時刻會先規整成 `YYYY-MM-DD HH:MM`，讀不懂就當沒排。
/// 只填 `23:30` 就是今天那個時刻（已經過了就排明天），`01-01 00:10` 補上今年。
pub(crate) fn normalize_schedule(text: &str) -> String {
    schedule_at(text).map(|at| at.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

/// 排定時刻（本地時間）；解析不到回 `None`。
pub(crate) fn schedule_at(text: &str) -> Option<chrono::DateTime<chrono::Local>> {
    let text = text.trim();
    if text.is_empty() { return None; }
    let now = chrono::Local::now();
    for format in ["%Y-%m-%d %H:%M", "%Y/%m/%d %H:%M"] {
        if let Ok(at) = chrono::NaiveDateTime::parse_from_str(text, format) {
            return Some(at.and_local_timezone(chrono::Local).single().unwrap_or(now));
        }
    }
    // 只寫月日＋時刻（01-01 00:10）：補上今年。整段解析缺年份會失敗，所以拆開各自解析。
    if let Some((date_part,time_part)) = text.split_once(' ') {
        if date_part.len() == 5 {
            let with_year = format!("{}-{date_part}", now.format("%Y"));
            if let (Ok(date),Ok(time)) = (chrono::NaiveDate::parse_from_str(&with_year,"%Y-%m-%d"),chrono::NaiveTime::parse_from_str(time_part,"%H:%M")) {
                let at = date.and_time(time);
                return Some(at.and_local_timezone(chrono::Local).single().unwrap_or(now));
            }
        }
    }
    if let Ok(time) = chrono::NaiveTime::parse_from_str(text, "%H:%M") {
        let today = now.date_naive().and_time(time);
        let at = if today <= now.naive_local() { today + chrono::Duration::days(1) } else { today };
        return Some(at.and_local_timezone(chrono::Local).single().unwrap_or(now));
    }
    None
}

/// 開發版（建置時帶 KUIDAO_CHANNEL=dev）：更新由同資料夾的開發版啟動器統一套用整包。
fn dev_channel() -> bool { matches!(option_env!("KUIDAO_CHANNEL"), Some("dev")) }


impl Drop for State {
    fn drop(&mut self) { if let Some(cancel) = &self.cancel { cancel.store(true, Ordering::Relaxed); } }
}

impl State {
    pub(crate) fn load(path: PathBuf) -> Self {
        let mut state = Self::default();
        let (next, notified_version) = std::fs::read(&path).ok()
            .and_then(|bytes| serde_json::from_slice::<(i64, Option<String>)>(&bytes).ok())
            .unwrap_or_default();
        if option_env!("DAOZAI_TEST_BUILD").is_none() && next <= chrono::Utc::now().timestamp() {
            state.startup_check_until = Some(Instant::now() + STARTUP_WINDOW);
        }
        state.notified_version = notified_version;
        state.history_path = Some(path);
        state.refresh_latest_notes();
        state
    }

    pub(crate) fn latest_notes(&self) -> Option<&NotesRecord> {
        self.latest_notes.as_ref().filter(|record| !record.notes.trim().is_empty())
    }

    fn refresh_latest_notes(&mut self) {
        let Some(path) = self.history_path.as_ref().and_then(|path| path.parent()).map(|parent| parent.join("update-notes.json")) else { return };
        self.latest_notes = std::fs::read(path).ok()
            .and_then(|bytes| serde_json::from_slice::<NotesRecord>(&bytes).ok())
            .filter(|record| !record.notes.trim().is_empty());
    }

    fn remember_check(&self, delay: Duration) {
        let Some(path) = &self.history_path else { return };
        let next = chrono::Utc::now().timestamp() + delay.as_secs() as i64;
        if let Some(parent) = path.parent() {
            if std::fs::create_dir_all(parent).is_err() { return; }
        }
        if let Ok(bytes) = serde_json::to_vec(&(next, &self.notified_version)) {
            let _ = crate::model::atomic_write(path, &bytes);
        }
    }

    fn take_startup_check(&mut self, now: Instant) -> Option<Instant> {
        self.startup_check_until.take().filter(|until| now < *until)
    }

    fn manual_wait(&self) -> Duration {
        self.manual_check_after.map(|t| t.saturating_duration_since(Instant::now())).unwrap_or_default()
    }

    fn begin_check(&mut self, ctx: &egui::Context, automatic_until: Option<Instant>, load: impl FnOnce() -> Result<Option<Release>, String> + Send + 'static) -> bool {
        if self.rx.is_some() || (automatic_until.is_none() && !self.manual_wait().is_zero()) { return false; }
        let (tx, rx) = mpsc::channel(); self.rx = Some(rx); self.automatic_check_until = automatic_until;
        self.message.clear(); self.result = None; self.dialog_open = false; self.focus_requested = false; self.auto_start = false;
        let ctx = ctx.clone();
        std::thread::spawn(move || { let _ = tx.send(Event::Checked(load())); ctx.request_repaint(); });
        true
    }

    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        loop {
            let event = match self.rx.as_ref().map(|rx| rx.try_recv()) {
                Some(Ok(event)) => event,
                Some(Err(mpsc::TryRecvError::Disconnected)) => {
                    self.rx = None; self.cancel = None;
                    if self.automatic_check_until.take().is_some() { self.remember_check(RETRY_INTERVAL); }
                    self.message = "檢查或下載已中斷，請重試。".into(); break;
                }
                _ => break,
            };
            match event {
                Event::Checked(result) => {
                    let automatic_until = self.automatic_check_until.take();
                    let manual_auto = std::mem::take(&mut self.auto_download);
                    let automatic = automatic_until.is_some();
                    let now = Instant::now();
                    self.manual_check_after = Some(now + MANUAL_INTERVAL);
                    let has_package = matches!(&result, Ok(Some(release)) if release.package.is_some());
                    let new_notice = matches!(&result, Ok(Some(release)) if self.notified_version.as_deref() != Some(release.version.as_str()));
                    // 手動按下時直接開更新視窗並開始下載，不必再按一次「有新版本」才能執行。
                    self.dialog_open = matches!(&result, Ok(Some(_)))
                        && (manual_auto || automatic_until.is_none_or(|until| now < until && new_notice));
                    self.auto_start = manual_auto && has_package;
                    self.focus_requested = self.dialog_open;
                    if self.dialog_open { if let Ok(Some(release)) = &result { self.notified_version = Some(release.version.clone()); } }
                    // 錯過啟動時段的新版留在設定裡，下次啟動時可以再提醒。
                    let delay = if result.is_err() { RETRY_INTERVAL }
                        else if new_notice && !self.dialog_open { Duration::ZERO }
                        else { CHECK_INTERVAL };
                    self.remember_check(delay);
                    // 自動檢查只在版本差距過大時直接重啟更新；只差一個修訂號仍留給使用者按「立即更新」。
                    // 排定時間到的這一輪例外：時間是使用者指定的，差幾版都直接換掉。
                    let scheduled = std::mem::take(&mut self.force_next);
                    let forced_package = match &result {
                        Ok(Some(release)) if release.package.is_some()
                            && ((automatic && requires_forced_update(crate::APP_VERSION, &release.version)) || scheduled) => Some(release.clone()),
                        _ => None,
                    };
                    self.result = Some(result); self.rx = None;
                    self.refresh_latest_notes();
                    if let Some(release) = forced_package {
                        if !cfg!(test) {
                            self.dialog_open = true;
                            self.focus_requested = true;
                            self.start_download(ctx, release);
                        }
                    }
                }
                Event::Progress(value) => self.progress = value,
                Event::Failed(message) => { self.message = message; self.rx = None; self.cancel = None; }
                Event::Ready(work) => {
                    if self.cancel.as_ref().is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
                        self.rx = None; self.cancel = None;
                        self.message = "下載已取消".into();
                        let _ = std::fs::remove_dir_all(work);
                        continue;
                    }
                    let (tx, rx) = mpsc::channel(); self.rx = Some(rx); self.cancel = None;
                    self.message = "正在準備重啟…".into();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let event = match launch_installer(&work) { Ok(()) => Event::Installed, Err(error) => Event::Failed(error) };
                        let _ = tx.send(event); ctx.request_repaint();
                    });
                }
                Event::Installed => {
                    self.rx = None;
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                }
            }
        }
        if !cfg!(test) {
            if let Some(until) = self.take_startup_check(Instant::now()) { self.begin_check(ctx, Some(until), check); }
        }
        if self.rx.is_some() && self.automatic_check_until.is_none() { ctx.request_repaint_after(Duration::from_millis(100)); }
    }

    /// 排定時間到了：立刻做一次自動檢查，這一輪不論差幾版都直接下載並重啟。
    pub(crate) fn begin_scheduled_check(&mut self, ctx: &egui::Context) {
        self.force_next = true;
        if self.rx.is_some() { return; }
        self.begin_check(ctx, Some(Instant::now()), check);
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui) {        let wait = self.manual_wait();
        if ui.add_enabled(self.rx.is_none() && wait.is_zero(), egui::Button::new("檢查更新"))
            .on_hover_text("只差一版時會開啟更新視窗；差距超過一個修訂號或跨版時，下載後會自動重啟。啟動器每天 00:00 也會檢查。")
            .clicked()
        {
            // 按下去就是一條龍：檢查 → 有新版本就下載安裝包 → 安裝後自動重啟。
            self.auto_download = true;
            self.begin_check(ui.ctx(), None, check);
        }
        match &self.result {
            Some(Ok(Some(release))) => {
                if ui.button(format!("發現新版本 {} · 檢視更新", release.version)).clicked() {
                    self.dialog_open = true; self.focus_requested = true;
                }
            }
            Some(Ok(None)) => { ui.label("當前已是最新版本"); }
            Some(Err(message)) => { ui.label(message); ui.hyperlink_to("開啟發布頁", RELEASES); }
            None if self.rx.is_some() => { ui.label("正在檢查…"); }
            _ => {}
        }
        if self.rx.is_none() && !wait.is_zero() {
            let seconds = wait.as_secs_f64().ceil() as u64;
            ui.weak(format!("顯示上次結果，本機 {seconds} 秒後可重新檢查。"));
            ui.ctx().request_repaint_after(Duration::from_secs(1).min(wait));
        }
        ui.add_space(5.0);
    }

    fn dismiss(&mut self) {
        if let Some(cancel) = &self.cancel { cancel.store(true, Ordering::Relaxed); }
        self.dialog_open = false;
        self.auto_start = false;
    }

    fn start_download(&mut self, ctx: &egui::Context, release: Release) {
        if self.rx.is_some() { return; }
        let (tx, rx) = mpsc::channel(); self.rx = Some(rx);
        let cancel = Arc::new(AtomicBool::new(false)); self.cancel = Some(cancel.clone());
        self.progress = 0.0;
        self.message = "正在取得最新資源包…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let event = match download(&release, &tx, &cancel) { Ok(work) => Event::Ready(work), Err(error) => Event::Failed(error) };
            let _ = tx.send(event); ctx.request_repaint();
        });
    }

    pub(crate) fn dialog_ui(&mut self, ctx: &egui::Context) {
        use crate::theme::{self, W};
        if !self.dialog_open { return; }
        let Some(Ok(Some(release))) = self.result.clone() else { return; };
        let auto_start = std::mem::take(&mut self.auto_start);
        if auto_start && self.rx.is_none() && self.cancel.is_none() && release.package.is_some() {
            self.start_download(ctx, release.clone());
        }
        let focus = std::mem::take(&mut self.focus_requested);
        let logo = self.logo.get_or_insert_with(|| {
            let icon = theme::app_icon();
            ctx.load_texture("update-logo", egui::ColorImage::from_rgba_unmultiplied([icon.width as usize,icon.height as usize],&icon.rgba),egui::TextureOptions::LINEAR)
        }).id();
        let installing = self.rx.is_some() && self.cancel.is_none();
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("daozai-update"),
            egui::ViewportBuilder::default().with_title("鬼島更新").with_icon(theme::app_icon())
                .with_inner_size([520.0, 416.0]).with_resizable(false).with_decorations(false)
                .with_transparent(true).with_active(true), |ctx, _| {
                if focus {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                if ctx.input(|input| input.viewport().close_requested()) {
                    if installing { ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose); }
                    else { self.dismiss(); return; }
                }
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    let window = ui.max_rect().shrink(8.0);
                    #[cfg(windows)]
                    clip_update_window(window, ctx.pixels_per_point());
                    ui.painter().rect_filled(window, 22.0, egui::Color32::from_rgb(25,25,28));
                    ui.painter().rect_stroke(window, 22.0, egui::Stroke::new(1.0, egui::Color32::from_rgb(55,55,61)), egui::StrokeKind::Inside);
                    let close_rect = egui::Rect::from_min_size(window.right_top()+egui::vec2(-42.0,12.0),egui::vec2(28.0,28.0));
                    let close = ui.interact(close_rect, ui.id().with("update-close"), egui::Sense::click()).on_hover_text("關閉");
                    if close.hovered() { ui.painter().rect_filled(close_rect, 8.0, theme::BTN_HOVER); }
                    let center = close_rect.center();
                    for direction in [-1.0,1.0] {
                        ui.painter().line_segment([center+egui::vec2(-4.0,-4.0*direction),center+egui::vec2(4.0,4.0*direction)],egui::Stroke::new(1.5,theme::GRAY));
                    }
                    if close.clicked() && !installing { self.dismiss(); }
                    let drag_rect = egui::Rect::from_min_max(window.min,egui::pos2(close_rect.left()-8.0,window.top()+42.0));
                    if ui.interact(drag_rect,ui.id().with("update-drag"),egui::Sense::drag()).drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    ui.scope_builder(egui::UiBuilder::new().max_rect(window.shrink2(egui::vec2(24.0,24.0))), |ui| {
                        let style = ui.style_mut();
                        style.visuals.override_text_color = Some(theme::WHITE);
                        style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(10);
                        style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(10);
                        style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(10);
                        style.spacing.item_spacing = egui::vec2(10.0,8.0);
                        style.text_styles.insert(egui::TextStyle::Body,theme::font(13.0,W::Regular));
                        style.text_styles.insert(egui::TextStyle::Button,theme::font(13.0,W::Semibold));
                        ui.horizontal(|ui| {
                            ui.image((logo,egui::vec2(52.0,52.0)));
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new("鬼島有新版本了").font(theme::font(21.0,W::Semibold)));
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(option_env!("KUIDAO_BUILD_LABEL").unwrap_or(crate::display_version())).color(theme::DIM));
                                    ui.label(egui::RichText::new("→").color(theme::DIM));
                                    egui::Frame::new().fill(theme::alpha_blue(0.12)).corner_radius(6.0)
                                        .inner_margin(egui::Margin::symmetric(8,3)).show(ui, |ui| {
                                            ui.label(egui::RichText::new(&release.version).color(theme::BLUE).font(theme::font(12.0,W::Semibold)));
                                        });
                                });
                            });
                        });
                        ui.add_space(12.0);
                        egui::Frame::new().fill(egui::Color32::from_rgb(35,35,39)).corner_radius(12.0)
                            .inner_margin(16.0).show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(egui::RichText::new("本次更新").color(theme::GRAY).font(theme::font(11.5,W::Semibold)));
                                egui::ScrollArea::vertical().id_salt("update-notes").max_height(96.0).min_scrolled_height(96.0)
                                    .auto_shrink([false,false]).show(ui, |ui| {
                                        if release.notes.trim().is_empty() { ui.label("新版本已準備好。"); }
                                        else { for line in release.notes.lines() {
                                            let line = line.trim();
                                            if line.is_empty() { ui.add_space(3.0); continue; }
                                            let heading = line.starts_with('#');
                                            let text = if heading { line.trim_start_matches('#').trim().to_owned() }
                                                else if let Some(item) = line.strip_prefix("- ").or_else(||line.strip_prefix("* ")) { format!("•  {item}") }
                                                else { line.to_owned() };
                                            ui.label(egui::RichText::new(text).font(theme::font(13.0,if heading{W::Semibold}else{W::Regular})).color(egui::Color32::from_gray(225)));
                                        } }
                                    });
                            });
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(if self.message.is_empty(){"更新完成後會自動重新啟動，設定和記錄會保留。"}else{&self.message}).color(theme::DIM).size(11.5));
                        if self.cancel.is_some() {
                            ui.add(egui::ProgressBar::new(self.progress).fill(theme::BLUE).desired_height(8.0));
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(if self.progress==0.0{"正在取得最新資源包…".into()}else if self.progress<1.0{format!("正在取得更新資源包 · {:.0}%",self.progress*100.0)}else{"正在校驗資源包…".into()}).color(theme::GRAY));
                                if ui.button("取消").clicked() { self.cancel.as_ref().unwrap().store(true,Ordering::Relaxed); }
                            });
                        } else {
                            let forced = requires_forced_update(crate::APP_VERSION, &release.version);
                            ui.label(egui::RichText::new(if forced {
                                "版本差距超過一個修訂號：下載完成後會自動關閉並重新啟動。"
                            } else {
                                "只差一個修訂號：按下「立即更新並重啟」才會下載；啟動器每天 00:00 仍會檢查。"
                            }).size(11.0).color(theme::DIM));
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.add_enabled(!installing,egui::Button::new("稍後").fill(theme::BTN).min_size(egui::vec2(110.0,40.0))).clicked() { self.dismiss(); }
                                let install = egui::Button::new(egui::RichText::new(if installing{"正在準備重啟…"}else{"立即更新並重啟"}).color(theme::WHITE))
                                    .fill(theme::BLUE).min_size(egui::vec2(ui.available_width(),40.0));
                                if ui.add_enabled(release.package.is_some() && self.rx.is_none(),install).clicked() {
                                    self.start_download(ui.ctx(), release.clone());
                                }
                            });
                        }
                        if release.package.is_none() { ui.label(egui::RichText::new("此版本沒有可用的資源包。").size(11.5).color(theme::DIM)); }
                    });
                    if self.rx.is_some() { ctx.request_repaint_after(Duration::from_millis(100)); }
                });
            });
    }

}

/// 只統計鬼島自己的檔案（KB）。共享安裝資料夾裡的其他軟體不算在內。
/// 診斷腳本已內嵌在程序裡（`--collect-diagnostics`），安裝目錄不再附帶單獨的診斷檔案。
fn own_files_kb(dir: &std::path::Path) -> u32 {
    let bytes: u64 = ["kuidao.exe", "Uninstall.exe", "LICENSE", "THIRD_PARTY_NOTICES.txt"].iter()
        .filter_map(|name| std::fs::metadata(dir.join(name)).ok()).filter(|meta| meta.is_file()).map(|meta| meta.len()).sum();
    bytes.div_ceil(1024).min(u64::from(u32::MAX)) as u32
}

/// 啟動時為安裝版登記真實大小：舊版安裝器沒有寫 `EstimatedSize`，
/// 軟體管家會統計整個安裝資料夾；裝進共享資料夾時會顯示幾十 GB。只在登記的安裝位置就是本程序所在目錄時寫入。
#[cfg(windows)]
pub fn record_install_size() {
    use windows::{core::w, Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_SZ}};
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Kuidao");
    let Some(dir) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from)) else { return };
    let mut buffer = [0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    if unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("InstallLocation"), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) }.is_err() { return; }
    let location = String::from_utf16_lossy(&buffer[..buffer.iter().position(|c| *c == 0).unwrap_or(0)]);
    let same = |a: &std::path::Path, b: &std::path::Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
    if location.trim().is_empty() || !same(std::path::Path::new(location.trim()), &dir) { return; }
    let kb = own_files_kb(&dir);
    if kb == 0 { return; }
    let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("EstimatedSize"), REG_DWORD.0, Some((&kb as *const u32).cast()), 4) };
}

#[cfg(windows)]
fn clip_update_window(rect: egui::Rect, scale: f32) {
    use windows::Win32::{Foundation::{BOOL, HWND, LPARAM}, Graphics::Gdi::*,
        System::Threading::GetCurrentThreadId, UI::WindowsAndMessaging::*};
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let mut title = [0u16; 64];
        let len = GetWindowTextW(hwnd, &mut title) as usize;
        if String::from_utf16_lossy(&title[..len]) != "鬼島更新" { return BOOL(1); }
        let &(rect, scale) = &*(data.0 as *const (egui::Rect, f32));
        let region = update_window_region(rect, scale);
        let old = CreateRectRgn(0, 0, 0, 0);
        GetWindowRgn(hwnd, old);
        if EqualRgn(old, region).as_bool() || SetWindowRgn(hwnd, region, true) == 0 {
            let _ = DeleteObject(region);
        }
        let _ = DeleteObject(old);
        BOOL(0)
    }
    let data = (rect, scale);
    unsafe { let _ = EnumThreadWindows(GetCurrentThreadId(), Some(visit), LPARAM(&data as *const _ as isize)); }
}

#[cfg(windows)]
unsafe fn update_window_region(rect: egui::Rect, scale: f32) -> windows::Win32::Graphics::Gdi::HRGN {
    windows::Win32::Graphics::Gdi::CreateRoundRectRgn(
        (rect.left()*scale).round() as i32, (rect.top()*scale).round() as i32,
        (rect.right()*scale).round() as i32 + 1, (rect.bottom()*scale).round() as i32 + 1,
        (44.0*scale).round() as i32, (44.0*scale).round() as i32,
    )
}

fn update_agent(proxy: Option<&str>, timeout: Duration) -> Result<ureq::Agent, String> {
    // 整體 timeout 會覆蓋讀取超時，分別限制連線和無數據等待。
    let mut builder = ureq::AgentBuilder::new().try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(20)).timeout_read(timeout).timeout_write(timeout);
    if let Some(proxy) = proxy {
        builder = builder.proxy(ureq::Proxy::new(proxy).map_err(|_| "代理地址無效，請檢查代理設定後重試")?);
    }
    Ok(builder.build())
}

fn http_agent() -> Result<ureq::Agent, String> {
    let proxy = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "HTTP_PROXY", "http_proxy"]
        .iter().find_map(|key| std::env::var(key).ok().filter(|value| !value.trim().is_empty()))
        .or_else(crate::quota::system_proxy);
    update_agent(proxy.as_deref(), Duration::from_secs(15))
}

fn check_error(error: ureq::Error) -> String {
    const LIMITED: &str = "更新服務暫時限流，請稍後再試。";
    match error {
        ureq::Error::Status(429, _) => LIMITED,
        ureq::Error::Status(403, response) => {
            let limited = response.header("X-RateLimit-Remaining") == Some("0") || response.has("Retry-After")
                || serde_json::from_reader::<_, serde_json::Value>(response.into_reader().take(8192))
                    .is_ok_and(|body| body["message"].as_str().is_some_and(|s| s.to_ascii_lowercase().contains("rate limit")));
            if limited { LIMITED } else { "更新服務拒絕訪問（403），可開啟發布頁檢視版本。" }
        }
        ureq::Error::Status(404, _) => "暫未找到正式版本，請檢視釋出頁",
        _ => "無法連線更新服務，請檢查網路或代理後重試",
    }.to_owned()
}

fn check() -> Result<Option<Release>, String> {
    if dev_channel() { return check_dev(); }
    let response = match http_agent()?
        .get(API).set("User-Agent", concat!("Kuidao/", env!("CARGO_PKG_VERSION")))
        .set("Accept", "application/vnd.github+json").call() {
        Ok(response) => response,
        // GitHub API 匿名額度用完（403／429）時改走發布頁與下載檔，不再讓「檢查更新」直接被限流卡死。
        Err(ureq::Error::Status(403 | 429, response)) => {
            return match release_from_web(crate::APP_VERSION) {
                Ok(release) => Ok(release),
                Err(_) => Err(check_error(ureq::Error::Status(response.status(), response))),
            };
        }
        Err(error) => return Err(check_error(error)),
    };
    let value: serde_json::Value = serde_json::from_reader(response.into_reader())
        .map_err(|_| "更新資訊格式異常，請稍後重試".to_owned())?;
    let update = release_info(&value, crate::APP_VERSION)?;
    // 更新內容資料庫只存一筆最新紀錄；每次檢查成功都整份覆寫，不追加舊資料。
    if !cfg!(test) {
        if let Some(record) = notes_record(&value) {
            let _ = write_notes_record(&crate::model::config_dir().join("update-notes.json"), &record);
        }
    }
    Ok(update)
}

/// 開發版：從發布清單挑最新一個 `v<版本>-tw-dev`，只認裡面固定命名的整包 zip。
fn check_dev() -> Result<Option<Release>, String> {
    let response = http_agent()?
        .get(API_DEV).set("User-Agent", concat!("Kuidao/", env!("CARGO_PKG_VERSION")))
        .set("Accept", "application/vnd.github+json").call().map_err(check_error)?;
    let list: serde_json::Value = serde_json::from_reader(response.into_reader())
        .map_err(|_| "更新資訊格式異常，請稍後重試".to_owned())?;
    let current = version(crate::APP_VERSION).ok_or_else(|| "更新資訊格式異常，請稍後重試".to_owned())?;
    let releases = list.as_array().ok_or_else(|| "更新資訊格式異常，請稍後重試".to_owned())?;
    let mut best: Option<(&serde_json::Value, String, [u64; 4])> = None;
    let mut newest: Option<(&serde_json::Value, String, [u64; 4])> = None;
    for value in releases {
        if value["draft"].as_bool() == Some(true) { continue; }
        let Some(tag) = value["tag_name"].as_str() else { continue };
        if !tag.ends_with("-tw-dev") { continue; }
        let stem = tag.trim_start_matches('v').trim_end_matches("-tw-dev");
        let Some(numbers) = version(stem) else { continue };
        // 不論有沒有比本機新，都記住目前最新那一版，讓「關於」頁的更新內容有東西可看。
        if newest.as_ref().is_none_or(|(_, _, newest_numbers)| numbers > *newest_numbers) {
            newest = Some((value, stem.to_owned(), numbers));
        }
        if numbers <= current { continue; }
        if best.as_ref().is_none_or(|(_, _, best_numbers)| numbers > *best_numbers) {
            best = Some((value, stem.to_owned(), numbers));
        }
    }
    if let Some((value, stem, _)) = &newest { store_dev_notes(value, stem); }
    let Some((value, stem, _)) = best else { return Ok(None) };
    let tag = format!("v{stem}-tw-dev");
    // `stem` 剝掉 `-tw-dev` 後已經帶著 `-tw`，別再補一次。
    let name = if stem.ends_with("-tw") { format!("Kuidao-Dev-v{stem}-windows-x64.zip") } else { format!("Kuidao-Dev-v{stem}-tw-windows-x64.zip") };
    let expected = format!("{REPOSITORY}/releases/download/{tag}/{name}");
    let package = value["assets"].as_array().and_then(|assets| assets.iter().find(|asset| asset["name"] == name))
        .and_then(|asset| {
            let hash = asset["digest"].as_str()?.strip_prefix("sha256:")?;
            let size = asset["size"].as_u64()?;
            (asset["browser_download_url"].as_str()? == expected && size > 0 && size <= 200 * 1024 * 1024
                && hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
                .then(|| Package { url: expected, size, hash: hash.to_ascii_lowercase() })
        });
    let body = value["body"].as_str().unwrap_or("").trim().to_owned();
    Ok(Some(Release { version: stem, notes: body,
        page: format!("{REPOSITORY}/releases/tag/{tag}"), package }))
}

/// 開發版的發布都標成 prerelease，正式版那條筆記規則會擋掉它；這裡單獨留一筆給「關於」頁的更新內容。
fn store_dev_notes(value: &serde_json::Value, stem: &str) {
    if cfg!(test) { return; }
    let body = value["body"].as_str().unwrap_or("").trim();
    if body.is_empty() { return; }
    let tag = format!("v{stem}-tw-dev");
    let record = NotesRecord { version: tag.clone(), notes: body.to_owned(), page: format!("{REPOSITORY}/releases/tag/{tag}"), checked_unix: chrono::Utc::now().timestamp() };
    let _ = write_notes_record(&crate::model::config_dir().join("update-notes.json"), &record);
}

fn notes_record(value: &serde_json::Value) -> Option<NotesRecord> {
    if value["draft"].as_bool() != Some(false) || value["prerelease"].as_bool() != Some(false) { return None; }
    let tag = value["tag_name"].as_str()?;
    version(tag)?;
    let notes = value["body"].as_str().unwrap_or("").trim().to_owned();
    if notes.is_empty() { return None; }
    Some(NotesRecord {
        version: tag.to_owned(),
        notes,
        page: format!("{REPOSITORY}/releases/tag/{tag}"),
        checked_unix: chrono::Utc::now().timestamp(),
    })
}

fn write_notes_record(path: &Path, record: &NotesRecord) -> std::io::Result<()> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let bytes = serde_json::to_vec(record).map_err(std::io::Error::other)?;
    crate::model::atomic_write(path, &bytes)
}

fn release_info(value: &serde_json::Value, current: &str) -> Result<Option<Release>, String> {
    let Some(tag) = parse_release(value, current)? else { return Ok(None); };
    let name = format!("Kuidao-v{}-windows-x64.zip", tag.trim_start_matches('v'));
    let expected = format!("{REPOSITORY}/releases/download/{tag}/{name}");
    let package = value["assets"].as_array().and_then(|assets| assets.iter().find(|asset| asset["name"] == name))
        .and_then(|asset| {
            let hash = asset["digest"].as_str()?.strip_prefix("sha256:")?;
            let size = asset["size"].as_u64()?;
            (asset["browser_download_url"].as_str()? == expected && size > 0 && size <= 200 * 1024 * 1024
                && hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
                .then(|| Package { url: expected, size, hash: hash.to_ascii_lowercase() })
        });
    Ok(Some(Release { page: format!("{REPOSITORY}/releases/tag/{tag}"), version: tag,
        notes: value["body"].as_str().unwrap_or("").to_owned(), package }))
}

/// API 被限流時的備援：從發布頁取得最新標籤，再抓 SHA256SUMS 與下載檔大小，
/// 全程只讀 github.com 網頁與 release 資產，不消耗 GitHub API 額度。
fn release_from_web(current: &str) -> Result<Option<Release>, String> {
    let agent = http_agent()?;
    let response = agent.get(RELEASES)
        .set("User-Agent", concat!("Kuidao/", env!("CARGO_PKG_VERSION")))
        .call().map_err(|_| "無法連線發布頁".to_owned())?;
    let page = response.get_url().to_owned();
    let tag = page.split("/releases/tag/").nth(1)
        .map(|tag| tag.split(|c| c == '?' || c == '#').next().unwrap_or(tag))
        .filter(|tag| !tag.is_empty())
        .ok_or_else(|| "發布頁沒有版本資訊".to_owned())?;
    let Some(numbers) = version(tag) else { return Ok(None) };
    let Some(current_numbers) = version(current) else { return Ok(None) };
    if numbers <= current_numbers { return Ok(None); }
    let zip_name = format!("Kuidao-v{}-windows-x64.zip", tag.trim_start_matches('v'));
    let zip_url = format!("{REPOSITORY}/releases/download/{tag}/{zip_name}");
    let sums = agent.get(&format!("{REPOSITORY}/releases/download/{tag}/SHA256SUMS.txt"))
        .set("User-Agent", concat!("Kuidao/", env!("CARGO_PKG_VERSION")))
        .call().map_err(|_| "無法取得校驗檔".to_owned())?
        .into_string().map_err(|_| "無法讀取校驗檔".to_owned())?;
    let hash = checksum_for(&sums, &zip_name).ok_or_else(|| "校驗檔沒有安裝包資料".to_owned())?;
    let response = agent.head(&zip_url)
        .set("User-Agent", concat!("Kuidao/", env!("CARGO_PKG_VERSION")))
        .call().map_err(|_| "無法查詢安裝包大小".to_owned())?;
    let size = response.header("content-length").and_then(|value| value.parse::<u64>().ok())
        .filter(|size| *size > 0 && *size <= 200 * 1024 * 1024)
        .ok_or_else(|| "安裝包大小不符".to_owned())?;
    Ok(Some(Release { version: tag.to_owned(), notes: "GitHub API 暫時限流，已自動改用發布頁資訊。".into(),
        page: page.clone(), package: Some(Package { url: zip_url, size, hash: hash.to_ascii_lowercase() }) }))
}

fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| hash.to_owned())
    })
}

fn download(release: &Release, tx: &mpsc::Sender<Event>, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let package = release.package.as_ref().ok_or("請透過瀏覽器下載此版本")?;
    let root = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or("無法找到更新快取目錄")?.join("Kuidao/Updates");
    let work = root.join(format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
    std::fs::create_dir_all(&work).map_err(|_| "無法建立更新快取")?;
    let result = (|| {
        let response = http_agent()?
            .get(&package.url).call().map_err(|_| "連線下載伺服器失敗，請檢查網路或代理，或使用網盤下載")?;
        if !response.get_url().starts_with("https://") { return Err("更新下載未使用安全連線".into()); }
        let mut input = response.into_reader();
        let mut output = std::fs::File::create(work.join("update.zip")).map_err(|_| "無法儲存更新包")?;
        transfer(&mut input, &mut output, package, cancel, |progress| { let _ = tx.send(Event::Progress(progress)); })?;
        std::fs::write(work.join("apply.ps1"), concat!("\u{feff}", include_str!("../installer/update.ps1"))).map_err(|_| "無法準備更新程式")?;
        std::fs::write(work.join("version.txt"), release.version.trim_start_matches('v')).map_err(|_| "無法儲存更新資訊")?;
        std::fs::write(work.join("hash.txt"), &package.hash).map_err(|_| "無法儲存校驗資訊")?;
        if cancel.load(Ordering::Relaxed) { return Err("下載已取消".into()); }
        Ok(work.clone())
    })();
    if result.is_err() { let _ = std::fs::remove_dir_all(&work); }
    result
}

fn transfer(input: &mut impl Read, output: &mut impl Write, package: &Package, cancel: &AtomicBool, mut progress: impl FnMut(f32)) -> Result<(), String> {
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0u8; 65536]; let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) { return Err("下載已取消".into()); }
        let length = input.read(&mut buffer).map_err(|_| "下載中斷或等待超時，請重試或使用網盤下載")?;
        if length == 0 { break; }
        total += length as u64;
        if total > package.size { return Err("更新包大小不符，請重新下載".into()); }
        output.write_all(&buffer[..length]).map_err(|_| "無法儲存更新包，請檢查磁碟空間")?;
        hash.update(&buffer[..length]); progress(total as f32 / package.size as f32);
    }
    let digest: String = hash.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
    if total != package.size || digest != package.hash { return Err("更新包不完整或校驗失敗，請重新下載".into()); }
    Ok(())
}

#[cfg(windows)]
fn launch_installer(work: &std::path::Path) -> Result<(), String> {
    let target = std::env::current_exe().map_err(|_| "無法找到當前程式")?;
    let shell = std::env::var_os("SystemRoot").map(PathBuf::from).ok_or("無法找到 Windows 目錄")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child = crate::child_process::spawn(std::process::Command::new(shell).args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(work.join("apply.ps1")).arg("-WorkPath").arg(work).arg("-TargetExe").arg(target)
        .arg("-ParentProcessId").arg(std::process::id().to_string()))
        .map_err(|_| "無法啟動更新程序，請通過瀏覽器下載安裝")?;
    // 腳本完成二次校驗和解壓後，才允許主程序退出。
    let ready = work.join("ready");
    let deadline = Instant::now() + INSTALL_PREPARE_TIMEOUT;
    let failure = loop {
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => break format!("更新程序在準備安裝時退出（退出碼 {}），請通過瀏覽器下載後安裝。", status.code().unwrap_or(-1)),
            Err(error) => break format!("無法讀取更新程序狀態（{error}），請通過瀏覽器下載後安裝。"),
        }
        if ready.is_file() { return Ok(()); }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break "安裝準備超時，請稍後重試或通過瀏覽器下載後安裝。".into();
        }
        std::thread::sleep(remaining.min(Duration::from_millis(50)));
    };
    if child.kill().is_ok() { let _ = child.wait(); }
    Err(std::fs::read_to_string(work.join("error.txt")).unwrap_or(failure))
}
#[cfg(not(windows))]
fn launch_installer(_: &std::path::Path) -> Result<(), String> { Err("僅支援 Windows 應用程式內更新".into()) }

fn version(value: &str) -> Option<[u64; 4]> {
    let mut parts = value.strip_prefix('v').unwrap_or(value).split('.');
    let mut numbers = [0; 4];
    let mut count = 0;
    for number in &mut numbers {
        let Some(part) = parts.next() else { break };
        // 允許 `0.6.66-tw`、`0.8.5.1-tw` 這類帶台灣版後綴的標籤：只取前面的數字段
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() { return None; }
        *number = digits.parse().ok()?;
        count += 1;
    }
    (count >= 3 && parts.next().is_none()).then_some(numbers)
}

/// 版本差距超過一個修訂號，或跨到新的次版本／主版本時，自動檢查就直接下載並重啟。
/// 開發版之間一次只前進一個修訂號（0.8.5.23 → 0.8.5.24），這種情況仍然留給使用者按。
fn requires_forced_update(current: &str, latest: &str) -> bool {
    let Some(current) = version(current) else { return false };
    let Some(latest) = version(latest) else { return false };
    forced_update_gap(current, latest)
}

fn forced_update_gap(current: [u64; 4], latest: [u64; 4]) -> bool {
    if latest <= current { return false; }
    if latest[0] != current[0] || latest[1] != current[1] { return true; }
    // 三段版號的第 3 段就是修訂號，四段版號的第 3 段是層級、第 4 段才是逐次遞增的修訂號。
    match (current[3], latest[3]) {
        (0, 0) => latest[2].saturating_sub(current[2]) > 1,
        (0, _) => latest[2] != current[2] || latest[3] > 0,
        (_, 0) => latest[2] != current[2],
        (_, _) => latest[2] != current[2] || latest[3].saturating_sub(current[3]) > 1,
    }
}

fn parse_release(value: &serde_json::Value, current: &str) -> Result<Option<String>, String> {
    let invalid = || "更新資訊格式異常，請稍後重試".to_owned();
    if value["draft"].as_bool() != Some(false) || value["prerelease"].as_bool() != Some(false) {
        return Err(invalid());
    }
    let tag = value["tag_name"].as_str().ok_or_else(invalid)?;
    let latest = version(tag).ok_or_else(invalid)?;
    let current = version(current).ok_or_else(invalid)?;
    Ok((latest > current).then(|| tag.to_owned()))
}

#[cfg(test)]
mod install_size_tests {
    #[test]
    fn install_size_counts_only_daozai_files() {
        let dir = std::env::temp_dir().join(format!("daozai-size-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Other App")).unwrap();
        std::fs::write(dir.join("kuidao.exe"), vec![0u8; 3000]).unwrap();
        std::fs::write(dir.join("LICENSE"), vec![0u8; 100]).unwrap();
        std::fs::write(dir.join("Other App").join("big.bin"), vec![0u8; 5 * 1024 * 1024]).unwrap();
        std::fs::write(dir.join("other.exe"), vec![0u8; 2 * 1024 * 1024]).unwrap();
        assert_eq!(super::own_files_kb(&dir), 4, "共享資料夾裡其他軟體的檔案不計入");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schedule_text_is_normalized_to_absolute_local_time() {
        // 只填時刻：一定落在未來（今天是那個時間就今天，已過就明天）。
        let only_time = normalize_schedule("23:30");
        assert_eq!(only_time.len(), 16, "{only_time}");
        assert!(schedule_at("23:30").unwrap() > chrono::Local::now());
        // 月日＋時刻補上今年。
        let with_year = normalize_schedule("01-01 00:10");
        assert_eq!(with_year.len(), 16, "{with_year}");
        assert!(with_year.ends_with(" 00:10"), "{with_year}");
        // 完整日期時間照原樣，讀不懂就當沒排。
        assert_eq!(normalize_schedule("2027-01-01 00:10"), "2027-01-01 00:10");
        assert!(normalize_schedule("").is_empty());
        assert!(normalize_schedule("明天晚上").is_empty());
    }
    #[test]
    fn automatic_check_does_not_wait_for_cooldown_in_this_session() {
        let path = std::env::temp_dir().join(format!("daozai-update-cooldown-{}.json", std::process::id()));
        let next = chrono::Utc::now().timestamp() + 60;
        std::fs::write(&path, serde_json::to_vec(&(next, Some("v0.6.66"))).unwrap()).unwrap();
        let mut state = State::load(path.clone());
        assert!(state.startup_check_until.is_none());
        assert!(state.take_startup_check(Instant::now() + Duration::from_secs(60)).is_none());
        std::fs::write(&path, b"[0,null]").unwrap();
        let state = State::load(path.clone());
        std::fs::remove_file(path).unwrap();
        assert_eq!(state.startup_check_until.is_some(), option_env!("DAOZAI_TEST_BUILD").is_none());
    }

    #[test]
    fn automatic_check_is_consumed_during_startup() {
        let start = Instant::now();
        let until = start + STARTUP_WINDOW;
        let mut state = State::default();
        state.startup_check_until = Some(until);
        assert_eq!(state.take_startup_check(start), Some(until));
        assert!(state.take_startup_check(start).is_none());
        state.startup_check_until = Some(until);
        assert!(state.take_startup_check(until).is_none());
    }

    #[test]
    fn automatic_check_records_cooldown_for_future_launches() {
        let path = std::env::temp_dir().join(format!("daozai-update-retry-{}.json", std::process::id()));
        for (result, delay) in [(Ok(None), 24 * 3600), (Err("網路失敗".into()), 3600)] {
            let mut state = State::default();
            state.history_path = Some(path.clone());
            state.automatic_check_until = Some(Instant::now() + STARTUP_WINDOW);
            let (tx, rx) = mpsc::channel(); state.rx = Some(rx);
            tx.send(Event::Checked(result)).unwrap();
            let before = chrono::Utc::now().timestamp();
            state.poll(&egui::Context::default());
            let (next, _): (i64, Option<String>) = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!((before + delay..=chrono::Utc::now().timestamp() + delay).contains(&next));
            assert!(!state.dialog_open); assert!(!state.focus_requested);
            assert!(state.automatic_check_until.is_none()); assert!(state.rx.is_none());
            assert!(state.take_startup_check(Instant::now()).is_none());
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn late_startup_result_stays_available_without_opening_the_dialog() {
        let path = std::env::temp_dir().join(format!("daozai-update-late-{}.json", std::process::id()));
        let mut state = State::default();
        state.history_path = Some(path.clone());
        state.automatic_check_until = Some(Instant::now());
        let (tx, rx) = mpsc::channel(); state.rx = Some(rx);
        tx.send(Event::Checked(Ok(Some(Release {
            version: "v0.6.67".into(), notes: String::new(), page: RELEASES.into(), package: None,
        })))).unwrap();
        state.poll(&egui::Context::default());
        assert!(!state.dialog_open);
        assert!(!state.focus_requested);
        assert!(matches!(&state.result, Some(Ok(Some(release))) if release.version == "v0.6.67"));
        let (next, notified_version): (i64, Option<String>) = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(next <= chrono::Utc::now().timestamp());
        assert!(notified_version.is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn manual_check_opens_dialog_and_auto_starts_download() {
        let mut state = State::default();
        let (tx, rx) = mpsc::channel(); state.rx = Some(rx); state.auto_download = true;
        tx.send(Event::Checked(Ok(Some(Release { version: "v0.7.2".into(), notes: String::new(), page: RELEASES.into(),
            package: Some(Package { url: String::new(), size: 1, hash: String::new() }) })))).unwrap();
        state.poll(&egui::Context::default());
        assert!(state.dialog_open && state.focus_requested && state.auto_start);
        assert!(matches!(&state.result, Some(Ok(Some(release))) if release.version == "v0.7.2"));
        assert!(state.rx.is_none() && state.cancel.is_none());
    }

    #[test]
    fn automatic_notice_is_once_per_version_and_manual_check_can_reopen_it() {
        let path=std::env::temp_dir().join(format!("daozai-update-check-{}.json",std::process::id()));
        let _=std::fs::remove_file(&path);
        for (automatic, version, expected) in [(true, "v0.6.65", true), (true, "v0.6.65", false),
            (true, "v0.6.66", true), (false, "v0.6.66", true)] {
            let mut state=State::load(path.clone());
            if path.exists() { assert!(state.startup_check_until.is_none()); }
            state.automatic_check_until = automatic.then(|| Instant::now() + STARTUP_WINDOW);
            let (tx, rx) = mpsc::channel(); state.rx = Some(rx);
            tx.send(Event::Checked(Ok(Some(Release { version: version.into(), notes: String::new(), page: RELEASES.into(),
                package: Some(Package { url: String::new(), size: 1, hash: String::new() }) })))).unwrap();
            state.poll(&egui::Context::default());
            assert_eq!(state.dialog_open, expected); assert_eq!(state.focus_requested, expected);
            assert!(state.rx.is_none()); assert!(state.cancel.is_none()); assert_eq!(state.progress, 0.0);
            assert!(matches!(&state.result, Some(Ok(Some(release))) if release.version == version));
            state.dismiss();
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn recent_check_keeps_its_result_on_manual_retry() {
        let ctx = egui::Context::default();
        for result in [Ok(None), Err("更新服務拒絕訪問".into())] {
            let mut state = State::default();
            let (tx, rx) = mpsc::channel();
            state.rx = Some(rx);
            tx.send(Event::Checked(result)).unwrap();
            state.poll(&ctx);
            assert!(!state.begin_check(&ctx, None, || Ok(None)));
            assert!(state.result.is_some() && state.rx.is_none());
            let page = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| state.ui(ui));
            });
            assert!(page.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(t) if t.galley.text().contains("秒後可重新檢查"))));
            state.manual_check_after = Some(Instant::now());
            assert!(state.begin_check(&ctx, None, || Ok(None)));
        }
    }

    #[test]
    fn update_service_distinguishes_rate_limits_from_access_denied() {
        for (code, headers, body, limited) in [
            (429, "", "", true),
            (403, "X-RateLimit-Remaining: 0\r\n", "", true),
            (403, "Retry-After: 60\r\n", "", true),
            (403, "", r#"{"message":"You have exceeded a secondary rate limit."}"#, true),
            (403, "X-RateLimit-Remaining: 59\r\n", r#"{"message":"Forbidden"}"#, false),
        ] {
            let response = format!("HTTP/1.1 {code} Error\r\n{headers}\r\n{body}").parse().unwrap();
            let message = check_error(ureq::Error::Status(code, response));
            assert!(message.contains(if limited { "暫時限流" } else { "拒絕訪問" }), "{message}");
        }
    }

    #[test]
    fn web_fallback_reads_zip_checksum() {
        let sums = "b7dfb470a11932de064ec2a3bfb5c2f943bfa5f96f07070146104d8d2335f5c2  Kuidao-Setup-TW-x64.exe\ndfe379e85911edd02296511ef88fa21c80c1f6081d76c49da31c1ff111f5fb8b  Kuidao-v0.7.4-tw-windows-x64.zip\n";
        assert_eq!(checksum_for(sums, "Kuidao-v0.7.4-tw-windows-x64.zip").as_deref(),
            Some("dfe379e85911edd02296511ef88fa21c80c1f6081d76c49da31c1ff111f5fb8b"));
        assert!(checksum_for(sums, "Kuidao-Setup-TW-x64.exe").is_some());
        assert!(checksum_for(sums, "missing.zip").is_none());
    }

    #[test]
    fn background_checks_do_not_overlap_active_work() {
        let mut state = State::default();
        let ctx = egui::Context::default();
        assert!(state.begin_check(&ctx, Some(Instant::now() + STARTUP_WINDOW), || Ok(None)));
        assert!(!state.begin_check(&ctx, None, || panic!("已有任務時不應發起檢查")));
        assert!(matches!(state.rx.as_ref().unwrap().recv_timeout(Duration::from_secs(3)), Ok(Event::Checked(Ok(None)))));
    }

    #[test]
    fn update_requests_use_configured_proxy() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let start = std::time::Instant::now();
            loop {
                if let Ok((mut stream, _)) = listener.accept() {
                    stream.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                    let mut request = [0; 4096];
                    let n = stream.read(&mut request).unwrap();
                    assert!(String::from_utf8_lossy(&request[..n]).starts_with("GET http://127.0.0.1:1/update.zip"));
                    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
                    return;
                }
                if start.elapsed() > Duration::from_secs(3) { return; }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let result = update_agent(Some(&proxy), Duration::from_millis(200)).unwrap()
            .get("http://127.0.0.1:1/update.zip").call();
        worker.join().unwrap();
        assert_eq!(result.unwrap().into_string().unwrap(), "ok");
    }

    #[test]
    fn stalled_update_response_times_out() {
        for (scheme, body) in [("http", false), ("https", false), ("http", true)] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("{scheme}://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            if body {
                stream.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                stream.read(&mut [0; 4096]).unwrap();
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n").unwrap();
            }
            std::thread::sleep(Duration::from_millis(1200));
        });
        let start = std::time::Instant::now();
        let result = update_agent(None, Duration::from_millis(100)).unwrap().get(&url).call();
        if body { assert!(result.unwrap().into_string().is_err()); }
        else { assert!(result.is_err()); }
        let elapsed = start.elapsed();
        worker.join().unwrap();
        assert!(elapsed < Duration::from_secs(1), "等待響應超時未生效：{elapsed:?}");
        }
    }
    fn release(tag: &str) -> serde_json::Value {
        serde_json::json!({"tag_name":tag,"draft":false,"prerelease":false})
    }
    #[test]
    fn only_a_large_version_gap_forces_an_automatic_restart() {
        for (current, latest, forced) in [
            ("0.7.5", "0.7.6", false),
            ("0.7.6", "0.7.7", false),
            ("0.8.5", "0.8.5.1", true),
            ("0.8.5", "0.8.5.2", true),
            ("0.7.5", "0.7.7", true),
            ("0.7.5", "0.8.0", true),
            ("0.6.99", "0.7.0", true),
            ("0.7.6", "0.7.6", false),
            // 開發版一次只跳一個修訂號，不該被當成「差距過大」。
            ("0.8.5.23", "0.8.5.24", false),
            ("0.8.5.23", "0.8.5.25", true),
            ("0.8.5.23", "0.8.6", true),
            ("0.8.5.23", "0.8.6.1", true),
        ] {
            assert_eq!(requires_forced_update(current, latest), forced, "{current} → {latest}");
        }
    }

    #[test]
    fn compares_versions_numerically_and_never_downgrades() {
        for tag in ["v0.6.40", "0.10.0", "v1.0.0", "v0.8.5.1"] {
            assert_eq!(parse_release(&release(tag), "0.6.39"), Ok(Some(tag.into())));
        }
        for tag in ["v0.6.39", "v0.6.9", "v0.5.99"] {
            assert_eq!(parse_release(&release(tag), "0.6.39"), Ok(None));
        }
    }
    #[test]
    fn rejects_invalid_and_unpublished_releases() {
        for tag in ["", "latest", "v1.0", "v1.0.0.1.2", "v+1.0.0"] {
            assert!(parse_release(&release(tag), "0.6.39").is_err());
        }
        for field in ["draft", "prerelease"] {
            let mut value = release("v1.0.0"); value[field] = true.into();
            assert!(parse_release(&value, "0.6.39").is_err());
        }
        assert!(parse_release(&serde_json::json!({}), "0.6.39").is_err());
    }
    #[test]
    fn notes_database_keeps_only_the_latest_record() {
        let dir = std::env::temp_dir().join(format!("daozai-notes-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let path = dir.join("update-notes.json");
        let first = notes_record(&serde_json::json!({"tag_name":"v1.0.0","draft":false,"prerelease":false,"body":"第一筆舊資料"})).unwrap();
        let second = notes_record(&serde_json::json!({"tag_name":"v1.0.1","draft":false,"prerelease":false,"body":"- 第二筆最新資料"})).unwrap();
        write_notes_record(&path, &first).unwrap();
        write_notes_record(&path, &second).unwrap();
        let parsed: NotesRecord = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(parsed.version, "v1.0.1");
        assert_eq!(parsed.notes, "- 第二筆最新資料");
        assert!(!std::fs::read_to_string(&path).unwrap().contains("第一筆舊資料"), "覆寫後不能留下上一筆");
        assert!(notes_record(&serde_json::json!({"tag_name":"v1.0.2","draft":false,"prerelease":false,"body":"  "})).is_none());
        {
            let state = State::load(dir.join("update-check.json"));
            assert_eq!(state.latest_notes().unwrap().version, "v1.0.1", "啟動時應讀到唯一一筆最新內容");
        }
        std::fs::remove_file(path).unwrap(); std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn only_matching_verified_windows_package_can_install() {
        let mut value = release("v0.6.40");
        value["body"] = "更新說明".into();
        value["assets"] = serde_json::json!([{"name":"Kuidao-v0.6.40-windows-x64.zip",
            "browser_download_url":format!("{REPOSITORY}/releases/download/v0.6.40/Kuidao-v0.6.40-windows-x64.zip"),
            "size":123,"digest":format!("sha256:{}", "a".repeat(64))}]);
        let parsed = release_info(&value, "0.6.39").unwrap().unwrap();
        assert!(parsed.package.is_some()); assert_eq!(parsed.notes, "更新說明");
        for (field, bad) in [("name", serde_json::json!("source.zip")), ("browser_download_url", serde_json::json!("https://example.com/download.zip")),
            ("digest", serde_json::Value::Null), ("digest", serde_json::json!("sha256:bad")), ("size", serde_json::json!(0))] {
            let mut invalid = value.clone(); invalid["assets"][0][field] = bad;
            assert!(release_info(&invalid, "0.6.39").unwrap().unwrap().package.is_none());
        }
    }
    #[test]
    fn download_rejects_truncation_corruption_excess_and_cancellation() {
        let data = b"verified update";
        let package = Package { url: String::new(), size: data.len() as u64,
            hash: ring::digest::digest(&ring::digest::SHA256, data).as_ref().iter().map(|b|format!("{b:02x}")).collect() };
        let cancel = AtomicBool::new(false); let mut output = Vec::new(); let mut progress = 0.0;
        transfer(&mut &data[..], &mut output, &package, &cancel, |value| progress = value).unwrap();
        assert_eq!(output, data); assert_eq!(progress, 1.0);
        for bad in [&data[..3], &b"corrupted data!"[..], &b"verified update excess"[..]] {
            assert!(transfer(&mut &bad[..], &mut Vec::new(), &package, &cancel, |_|{}).is_err());
        }
        cancel.store(true, Ordering::Relaxed);
        assert!(transfer(&mut &data[..], &mut Vec::new(), &package, &cancel, |_|{}).unwrap_err().contains("取消"));
    }
    #[test]
    #[ignore = "需要連線 GitHub"]
    fn live_update_check() { assert!(check().is_ok()); }

    #[cfg(windows)]
    #[test]
    fn installer_accepts_ready_after_five_seconds() {
        let work = std::env::temp_dir().join(format!("daozai-update-slow-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("apply.ps1"), r#"
param($WorkPath, $TargetExe, $ParentProcessId)
Start-Sleep -Seconds 6
[IO.File]::WriteAllText((Join-Path $WorkPath 'ready'), 'ok')
$null = (Get-Process -Id $ParentProcessId).WaitForExit(2000)
"#).unwrap();
        let result = launch_installer(&work);
        std::fs::remove_dir_all(work).unwrap();
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn background_result_and_disconnect_clear_in_flight_state() {
        let ctx = egui::Context::default();
        for disconnected in [false, true] {
            let (tx, rx) = mpsc::channel();
            if !disconnected { tx.send(Event::Checked(Ok(None))).unwrap(); }
            drop(tx);
            let mut state = State::default(); state.rx = Some(rx);
            state.automatic_check_until = Some(Instant::now() + STARTUP_WINDOW);
            let _ = ctx.run(Default::default(), |ctx| {
                state.poll(ctx);
                egui::CentralPanel::default().show(ctx, |ui| state.ui(ui));
            });
            assert!(state.rx.is_none());
            assert!(state.automatic_check_until.is_none());
            assert_eq!(!state.message.is_empty(), disconnected);
        }
    }

    #[test]
    fn cancellation_before_install_handoff_keeps_the_app_open() {
        let mut state = State::default();
        let (tx, rx) = mpsc::channel(); state.rx = Some(rx);
        state.cancel = Some(Arc::new(AtomicBool::new(true)));
        let work = std::env::temp_dir().join(format!("daozai-cancel-test-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        tx.send(Event::Ready(work.clone())).unwrap();
        state.poll(&egui::Context::default());
        assert_eq!(state.message, "下載已取消");
        assert!(state.rx.is_none()); assert!(!work.exists());
    }

    #[test]
    fn only_a_new_release_opens_the_update_dialog() {
        for result in [Ok(None), Err("網路失敗".into()), Ok(Some(Release {
            version: "v0.6.40".into(), notes: String::new(), page: RELEASES.into(), package: None,
        }))] {
            let expected = matches!(&result, Ok(Some(_)));
            let mut state = State::default();
            let (tx, rx) = mpsc::channel(); state.rx = Some(rx);
            tx.send(Event::Checked(result)).unwrap();
            state.poll(&egui::Context::default());
            assert_eq!(state.dialog_open, expected);
            assert_eq!(state.focus_requested, expected);
        }
    }

    #[test]
    fn dismissing_update_dialog_cancels_download_and_keeps_release_available() {
        let mut state = State::default(); state.dialog_open = true;
        state.result = Some(Ok(Some(Release { version: "v0.6.40".into(), notes: String::new(), page: RELEASES.into(), package: None })));
        let cancel = Arc::new(AtomicBool::new(false)); state.cancel = Some(cancel.clone());
        state.dismiss();
        assert!(!state.dialog_open); assert!(cancel.load(Ordering::Relaxed));
        assert!(matches!(state.result, Some(Ok(Some(_)))));
    }

    #[test]
    #[ignore = "按需匯出發現新版時的設定介面，使用獨立資料目錄"]
    fn available_update_preview() {
        let dest = std::path::PathBuf::from(std::env::var_os("KUIDAO_UPDATE_PREVIEW_DIR").expect("需指定預覽目錄"));
        std::fs::create_dir_all(&dest).unwrap();
        let old = std::env::var_os("KUIDAO_DATA_DIR");
        std::env::set_var("KUIDAO_DATA_DIR", dest.join("data"));
        let ctx = egui::Context::default();
        let mut app = crate::app::App::new(&ctx, Default::default());
        app.updates.result = Some(Ok(Some(Release { version: "v0.6.79-tw".into(),
            notes: "- 島體大小上限 200%，預設 80%\n- 五種吉祥物改成單線條動畫\n- 歌詞譯名、繁化與版面修正\n- Gmail 未讀補償與每小時中文自檢".into(), page: RELEASES.into(),
            package: Some(Package { url: String::new(), size: 100, hash: String::new() }) })));
        app.updates.dialog_open = true;
        app.settings_tab = 9;
        app.settings_open = false;
        ctx.set_embed_viewports(false);
        let output = std::sync::Arc::new(std::sync::Mutex::new(None));
        let capture = output.clone();
        egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let id = viewport.ids.this;
            assert_eq!(id, egui::ViewportId::from_hash_of("daozai-update"));
            let raw = egui::RawInput {
                viewport_id: id,
                viewports: std::iter::once((id, egui::ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() })).collect(),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 416.0))),
                ..Default::default()
            };
            *capture.lock().unwrap() = Some(ctx.run(raw, |ctx| (viewport.viewport_ui_cb)(ctx)));
        });
        let mut raster = crate::preview_raster::Raster::new(520, 416);
        for (name, progress, message) in [
            ("update-dialog", None, ""),
            ("update-connecting", Some(0.0), ""),
            ("update-downloading", Some(0.42), ""),
            ("update-failed", None, "連線下載伺服器失敗，請檢查網路或代理，或使用網盤下載"),
        ] {
        app.updates.cancel = progress.map(|_| Arc::new(AtomicBool::new(false)));
        app.updates.progress = progress.unwrap_or_default();
        app.updates.message = message.into();
        for frame in 0..5 {
            let root = ctx.run(Default::default(), |ctx| app.settings_ui(ctx, false));
            raster.update_textures(&root.textures_delta);
            let child = output.lock().unwrap().take().unwrap();
            raster.update_textures(&child.textures_delta);
            if frame == 4 {
                raster.buf.fill([0.0, 0.0, 0.0, 0.0]);
                raster.draw(&ctx.tessellate(child.shapes, child.pixels_per_point), child.pixels_per_point);
                let mut rgba = Vec::new();
                raster.to_rgba8(&mut rgba);
                image::save_buffer(dest.join(format!("{name}.png")), &rgba, 520, 416, image::ColorType::Rgba8).unwrap();
            }
            raster.free_textures(&root.textures_delta);
            raster.free_textures(&child.textures_delta);
        }
        }
        if let Some(old) = old { std::env::set_var("KUIDAO_DATA_DIR", old); }
        else { std::env::remove_var("KUIDAO_DATA_DIR"); }
    }
}

#[cfg(all(test, windows))]
#[test]
fn update_window_region_excludes_black_corners() {
    use windows::Win32::Graphics::Gdi::*;
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let rect = egui::Rect::from_min_max(egui::pos2(8.0,8.0), egui::pos2(512.0,408.0));
        unsafe {
            let region = update_window_region(rect, scale);
            for (x,y) in [(9.0,9.0),(511.0,9.0),(9.0,407.0),(511.0,407.0),(1.0,208.0)] {
                assert!(!PtInRegion(region,(x*scale) as i32,(y*scale) as i32).as_bool());
            }
            for (x,y) in [(260.0,208.0),(260.0,9.0),(9.0,208.0)] {
                assert!(PtInRegion(region,(x*scale) as i32,(y*scale) as i32).as_bool());
            }
            let _ = DeleteObject(region);
        }
    }
}
