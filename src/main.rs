#![cfg_attr(windows, windows_subsystem = "windows")]
//! Windows 外殼：無邊框透明窗口 + 託盤 + 系統數據，界面全部交給 `daozai::app::App`。

mod guard;
use eframe::egui::{self, Color32, Pos2};
use daozai::app::{self, App, Cmd, Env, Options};
use daozai::smtc;
#[cfg(windows)]
use daozai::messenger::{self,OpenError,TaskbarEvent};
use daozai::poll_clock::PollClock;
use std::time::{Duration, Instant};

mod diagnostics;
mod graphics;

struct Shell {
    app: App,
    t0: Instant,
    #[cfg(windows)]
    frame_at: Instant,
    /// 相容渲染上一次請求讀回畫面的時刻（無輸入的持續動畫按約 30 幀/秒讀回）。
    #[cfg(windows)]
    readback_at: Option<Instant>,
    #[cfg(windows)]
    was_interactive_transition: bool,
    media: smtc::Shared,
    seek_rx: Option<(&'static str,std::sync::mpsc::Receiver<bool>)>,
    media_control:Option<smtc::ControlWorker>,
    music_volume_rx:Option<(String,std::sync::mpsc::Receiver<bool>)>,
    _resource_monitor:Option<daozai::resources::Monitor>,
    resource_at:PollClock,
    guard_notified:bool,
    media_enabled: smtc::Poller,
    /// 剛點過播放控制或音量時，短時間內按最快頻率採樣，讓按鈕狀態及時回顯。
    media_fast_until: Option<Instant>,
    placed: bool,
    placement_at: PollClock,
    placement_scale: f32,
    #[cfg(windows)]
    placed_bounds: Option<daozai::display_layout::Bounds>,
    #[cfg(windows)]
    horizontal_width: f32,
    /// 上次定位時的目標螢幕、水平位置與 OLED 像素偏移；變化後立即重新定位，不等下一次輪詢。
    placement_key: (String, i32, daozai::model::Dock, bool, (i32, i32)),
    /// OLED 像素偏移當前實際使用的位移；展開、拖拽、隱藏時保持不變。
    #[cfg(windows)]
    oled_shift: (i32, i32),
    win_x: f32,
    sys: (Option<u8>, bool, PollClock),
    #[cfg(windows)]
    system_state: daozai::system::Snapshot,
    #[cfg(windows)]
    system_ready: bool,
    #[cfg(windows)]
    system_rx: std::sync::mpsc::Receiver<daozai::system::Observation>,
    fullscreen: Option<daozai::display_layout::Bounds>,
    input_state:daozai::input::Monitor,
    #[cfg(windows)]
    input_keys:Option<daozai::input::Shortcuts>,
    #[cfg(windows)]
    incoming: Option<daozai::system::Notifications>,
    #[cfg(windows)]
    messengers:messenger::Runtime,
    #[cfg(windows)]
    unread_at:PollClock,
    #[cfg(windows)]
    opening_messenger:Option<(app::Unread,Instant)>,
    /// 後台線程正在喚起訊息客戶端。
    #[cfg(windows)]
    tray_opening:Option<(app::Unread,std::sync::mpsc::Receiver<Result<messenger::Target,OpenError>>)>,
    #[cfg(windows)]
    hidden: bool,
    /// 毛玻璃皮膚的背景亮度採樣（僅毛玻璃皮膚運行）。
    #[cfg(windows)]
    backdrop: Option<daozai::backdrop::Sampler>,
    #[cfg(windows)]
    native: Option<daozai::native::Window>,
    #[cfg(all(windows, feature = "sdk-material"))]
    material: Option<daozai::material::Runtime>,
    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    material_debug: bool,
    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    material_requested_id: Option<String>,
    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    material_source: Option<String>,
    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    material_failed: bool,
    #[cfg(windows)]
    tray: Option<daozai::tray::Tray>,
    #[cfg(windows)]
    autostart: bool,
    /// v0.5.4：藍牙音頻裝置（後台線程推送）與音量回聲的靜默窗口。
    #[cfg(windows)]
    bt_rx: Option<daozai::bt::Service>,
    bt: Vec<daozai::bt::Device>,
    bt_ready: bool,
    /// 藍牙 PnP 節點仍在場但鏈路閒置時的電量後備。
    bt_present: Option<(u8, daozai::bt::DeviceKind)>,
    #[cfg(windows)]
    receiver_rx: Option<daozai::bt::Service>,
    receivers: Vec<daozai::bt::Device>,
    volume_quiet: PollClock,
    /// v0.5.5：郵件收信服務（工作線程），以及上次同步給它的帳號/開關快照。
    /// 信箱模塊開啟時才存在；關閉後收信與整理線程隨之退出。
    mail: Option<daozai::mail::Service>,
    mail_sig: Option<(bool, u32, Vec<daozai::mail::Account>)>,
    /// v0.5.6：行程（CalDAV）服務與上次下發的配置。
    /// 行程模塊開啟時才存在。
    cal: Option<daozai::calendar::Service>,
    cal_sig: Option<(Vec<daozai::calendar::Config>, bool)>,
    /// 置物架模塊開啟且記錄剪貼板時才監聽系統剪貼板。
    clipboard_watch: Option<daozai::clipboard::Watcher>,
    quota: daozai::quota::Service,
    quota_sig: Option<(bool,Vec<daozai::quota::Account>)>,
    quota_at: PollClock,
    pace_at: PollClock,
    /// 檔案選擇視窗在背景執行緒開：系統對話框是模態的，留在主執行緒會把整個島體凍住
    /// （實測開著對話框的幀長達 23 秒），期間點擊、動畫、計時全部停擺。
    #[cfg(windows)]
    pick_rx: Option<std::sync::mpsc::Receiver<(PickTarget,windows::core::Result<Vec<std::path::PathBuf>>)>>,
}

/// 檔案選擇視窗拿回來的檔案要交給誰。
#[cfg(windows)]
#[derive(Clone,Copy,PartialEq,Eq)]
enum PickTarget { Shelf, Quota }

const MODULE_OFF:&str="該功能已在「頁面管理」中關閉";

impl Shell {
    /// 按模塊開關啟停後台服務：關閉的模塊不保留任何線程，重新開啟時從頭對齊配置。
    fn reconcile_modules(&mut self,ctx:&egui::Context){
        let mail_on=self.app.module_on(app::MAIL_PAGE);
        if mail_on!=self.mail.is_some() {self.mail=mail_on.then(daozai::mail::Service::start);self.mail_sig=None;}
        let cal_on=self.app.module_on(app::CALENDAR_PAGE);
        if cal_on!=self.cal.is_some() {self.cal=cal_on.then(daozai::calendar::Service::start);self.cal_sig=None;}
        let clipboard_on=self.app.clipboard_active();
        if clipboard_on!=self.clipboard_watch.is_some() {
            self.clipboard_watch=if clipboard_on {let ctx=ctx.clone();daozai::clipboard::watch(self.app.clipboard.clone(),move||ctx.request_repaint())}else{None};
        }
    }

    #[cfg(windows)]
    fn pick_files_async(&mut self,ctx:&egui::Context,target:PickTarget,title:&'static str,multiple:bool){
        if self.pick_rx.is_some() {self.app.say("先前開啟的檔案選擇視窗還沒關閉");return;}
        let (tx,rx)=std::sync::mpsc::channel();
        let ctx=ctx.clone();
        match daozai::resources::PICKER.spawn(move||{
            // 系統對話框要 STA；結果與錯誤都帶回主執行緒，介面不跟著停。
            let picked=daozai::system::pick_files_for(title,multiple);
            let _=tx.send((target,picked));
            ctx.request_repaint();
        }) {
            Some(_)=>self.pick_rx=Some(rx),
            None=>self.app.say("無法開啟檔案選擇視窗"),
        }
    }

    #[cfg(windows)]
    fn poll_pick_files(&mut self){
        let Some(rx)=self.pick_rx.take() else {return};
        match rx.try_recv(){
            Ok((target,Ok(files)))=>{
                match target {
                    PickTarget::Shelf=>if !files.is_empty(){self.app.on_drop(files);self.app.show_page(3);},
                    PickTarget::Quota=>if let Some(path)=files.into_iter().next(){self.app.quota_set_source(path);},
                }
            }
            Ok((_,Err(error)))=>self.app.say(format!("無法選擇檔案：{}",error.code())),
            Err(std::sync::mpsc::TryRecvError::Empty)=>self.pick_rx=Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected)=>self.app.say("檔案選擇視窗已結束"),
        }
    }

    #[cfg(windows)]
    fn confirm_messenger_open(&mut self,unread:app::Unread)->bool{
        if app::Messenger::OFFICE.contains(&unread.source)
            && unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize}!=unread.window{return false;}
        let foreground=self.messengers.foreground(&[unread.source]);
        if !self.app.confirm_messenger_open(unread,foreground){return false;}
        messenger::windows::trace(format!("喚起 {} 帳號 {}：已在前台",unread.source.name(),unread.pid));
        self.messengers.viewed_client(unread.source,unread.pid);
        true
    }

    #[cfg(windows)]
    fn clear_exited_messengers(&mut self,ctx:&egui::Context){
        for unread in self.messengers.exited(&self.app.pending_messengers){
            messenger::windows::trace(format!("清除已退出的{}提醒 帳號 {}",unread.source.name(),unread.pid));
            if self.tray_opening.as_ref().is_some_and(|(target,_)|*target==unread) || self.opening_messenger.is_some_and(|(target,_)|target==unread){
                self.app.messenger_unavailable(format!("{} 帳號已退出",unread.source.name()));
            }
            self.app.discard_unread(unread);
            ctx.request_repaint();
        }
        self.unread_at=PollClock::now();
    }

    #[cfg(windows)]
    fn sync_capture_exclusion(app: &mut App, window: Option<&mut daozai::native::Window>) -> bool {
        #[cfg(feature = "sdk-material")]
        if app.material_capture_forced {
            app.capture_exclusion_request = None;
            return false;
        }
        let was_enabled = app.settings.exclude_from_capture;
        let requested = app.capture_exclusion_request.take();
        let desired = requested.unwrap_or(was_enabled);
        let error = match window {
            Some(window) => window.take_capture_exclusion_error().or_else(|| {
                requested.and_then(|enabled| {
                    window.set_capture_exclusion(enabled);
                    window.take_capture_exclusion_error()
                })
            }),
            None => desired.then(|| "當前窗口無法應用截圖和錄屏隱藏。".into()),
        };
        let applied = desired && error.is_none();
        if was_enabled != applied {
            app.settings.exclude_from_capture = applied;
            app.settings.save();
        }
        let failed = error.is_some();
        if failed {
            if was_enabled && !app.settings_open {
                app.say("截圖和錄屏隱藏未生效");
            }
            app.capture_exclusion_error = error;
        }
        requested.is_some() || failed
    }

    #[cfg(all(windows, feature = "sdk-material"))]
    fn restore_capture_preference(app: &mut App, window: Option<&mut daozai::native::Window>) {
        app.material_capture_forced = false;
        if let Some(window) = window {
            window.restore_capture_exclusion(app.settings.exclude_from_capture);
            app.capture_exclusion_error = window.take_capture_exclusion_error();
        }
    }

    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    fn reconcile_material(&mut self, ctx: &egui::Context, state: Option<&eframe::egui_wgpu::RenderState>) {
        use daozai::material::{Options, Runtime};

        if self.material_debug { return; }
        let spec = self.app.material_spec();
        let id = spec.as_ref().map(|spec| spec.id);
        let changed = id != self.material_requested_id.as_deref();
        if changed {
            self.material_requested_id = id.map(str::to_owned);
            self.material_failed = false;
        }
        // 通用設定的相容渲染開關在重啟時切換後端，期間沿用當前已載入的材質。
        let Some(spec) = spec.filter(|spec| self.app.settings.render_compat
            || self.app.material_active_id.as_deref() == Some(spec.id)) else {
            if self.material.take().is_some() {
                self.app.material_active_id = None;
                self.material_source = None;
                Self::restore_capture_preference(&mut self.app, self.native.as_mut());
                request_material_restart(&mut self.app, ctx, false);
            }
            return;
        };
        if self.material_failed { return; }
        let options = Options::from(&spec);
        if self.app.material_active_id.as_deref() == Some(spec.id)
            && self.material_source.as_deref() == Some(spec.source)
        {
            if let Some(material) = &mut self.material {
                material.set_options(options);
                return;
            }
        }
        let Some((_, state)) = self.native.as_ref().filter(|w| w.material_window().is_some()).zip(state) else {
            if changed {
                request_material_restart(&mut self.app, ctx, false);
            }
            return;
        };
        match Runtime::load(state, spec.source, options) {
            Ok(runtime) => {
                self.material_source = Some(spec.source.to_owned());
                self.app.material_active_id = Some(spec.id.to_owned());
                self.material = Some(runtime);
            }
            Err(error) => {
                self.material = None;
                self.app.material_active_id = None;
                self.material_source = None;
                self.material_failed = true;
                Self::restore_capture_preference(&mut self.app, self.native.as_mut());
                disable_material(&mut self.app, ctx, error, true);
            }
        }
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        diagnostics::graphics(cc);
        let running_compat=cc.wgpu_render_state.is_some();
        diagnostics::startup("載入本機配置");
        // 已存在的 Gmail 信箱在啟動時把授權碼補給行程，舊使用者不用重新設定。
        for account in daozai::mail::load_accounts() {
            if account.enabled && account.provider==daozai::mail::Provider::Gmail {
                let _=daozai::calendar::link_google_from_mail(&account.email);
            }
        }
        let mut app = App::new(&cc.egui_ctx, Options::default());
        #[cfg(all(windows, feature = "sdk-material"))]
        let material_debug = daozai::material::debug_requested();
        app.render_compat_running=running_compat;
        #[cfg(feature="record")] let quota_demo=std::env::var("KUIDAO_QUOTA_DEMO").is_ok();
        #[cfg(not(feature="record"))] let quota_demo=false;
        diagnostics::startup("遷移配置");
        if !quota_demo{app.migrate_merged_switches();}
        diagnostics::startup("啟動剪貼板記錄");
        if std::env::args().any(|arg|arg=="--settings"){app.open_settings();}
        if std::env::args().any(|arg|arg=="--calendar"){app.open_calendar(None);}
        #[cfg(feature="record")]
        if std::env::var("KUIDAO_MAIL_DEMO").is_ok(){app.mail_demo();}
        #[cfg(feature="record")]
        if std::env::var("KUIDAO_CAL_DEMO").is_ok(){app.calendar_demo();}
        #[cfg(feature="record")]
        if let Ok(mode)=std::env::var("KUIDAO_QUOTA_DEMO"){app.quota_demo(&mode);}
        diagnostics::startup("初始化媒體和系統匣");
        let media = smtc::shared();
        let media_enabled=smtc::spawn_poller(media.clone(),cc.egui_ctx.clone());
        media_enabled.store(app.settings.visible_pages[0],std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        let autostart = daozai::tray::autostart_enabled();
        #[cfg(windows)]
        let tray = if profiling_island(){None}else{app.start_tray(daozai::tray::State {
            pet: app.settings.pet,
            minimal: app.settings.minimal,
            autostart,
        })};
        diagnostics::startup("初始化通知監聽");
        #[cfg(windows)]
        app.start_plugin_notices(&cc.egui_ctx);
        #[cfg(windows)]
        let incoming=if app.settings.read_notifications {match daozai::system::connect_with_settings(cc.egui_ctx.clone(),&app.settings){Ok(rx)=>Some(rx),Err(e)=>{app.listener_status=format!("Windows 無法讀取通知：{}",e.code());None}}}else{None};
        // 音頻、網路與輸入法查詢由後台完成，避免首幀等待系統服務。
        diagnostics::startup("建立後台取樣與視窗");
        let initial_input=None;
        #[cfg(windows)] let system_state=daozai::system::Snapshot::default();
        #[cfg(windows)] let system_rx=daozai::system::observe(cc.egui_ctx.clone(),system_state.clone(),initial_input);
        // 島體大小隻作用於主窗口，在首幀之前生效，避免啟動時先按 100% 閃一下。
        #[cfg(windows)] eframe::set_root_viewport_scale(app.settings.island_scale());
        #[cfg(windows)]
        let native = {
            let mut window = daozai::native::Window::new(cc);
            #[cfg(feature = "sdk-material")]
            let material_window = window.as_ref().and_then(daozai::native::Window::material_window).is_some();
            #[cfg(not(feature = "sdk-material"))]
            let material_window = false;
            if !material_window {
                if app.settings.exclude_from_capture {
                    app.capture_exclusion_request = Some(true);
                }
                Self::sync_capture_exclusion(&mut app, window.as_mut());
            }
            window
        };
        #[cfg(all(windows, feature = "sdk-material"))]
        if let Some(error) = daozai::material::take_startup_failure() {
            #[cfg(feature = "sdk-js")]
            if !material_debug {
                persist_material_failure(&mut app);
            }
            app.alert("材質載入失敗", error, 0, false);
        } else if daozai::material::falling_back() {
            app.say("材質載入失敗，已恢復普通繪製");
        } else {
            #[cfg(feature = "sdk-js")]
            if !material_debug
                && app.settings.render_compat
                && app.material_spec().is_some()
                && native.as_ref().and_then(daozai::native::Window::material_window).is_none()
            {
                let error = "無法使用 Direct3D 12 透明交換鏈，已恢復普通繪製";
                daozai::material::Runtime::report_failure(error);
                persist_material_failure(&mut app);
                app.alert("材質載入失敗", error, 0, false);
            }
        }
        #[cfg(all(windows, feature = "sdk-material"))]
        let material = native.as_ref()
            .filter(|window| material_debug && window.material_window().is_some())
            .zip(cc.wgpu_render_state.as_ref())
            .and_then(|(_, state)| {
                match daozai::material::Runtime::debug(state) {
                    Ok(runtime) => Some(runtime),
                    Err(error) => {
                        disable_material(&mut app, &cc.egui_ctx, error, false);
                        None
                    }
                }
            });
        #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
        let material_requested_id = app.material_spec().map(|spec| spec.id.to_owned());
        Self {
            app,
            t0: Instant::now(),
            #[cfg(windows)]
            frame_at: Instant::now(),
            #[cfg(windows)]
            readback_at: None,
            #[cfg(windows)]
            was_interactive_transition: false,
            media,
            seek_rx: None,
            media_control:None,
            music_volume_rx:None,
            _resource_monitor:daozai::resources::Monitor::start(daozai::model::config_dir().join("diagnostics")),
            resource_at:PollClock::default(),
            guard_notified:false,
            media_enabled,
            media_fast_until: None,
            placed: false,
            placement_at: PollClock::default(),
            placement_scale: 0.0,
            #[cfg(windows)] placed_bounds:None,
            #[cfg(windows)] horizontal_width:app::WIN_W,
            placement_key: (String::new(), 0, daozai::model::Dock::Top, true, (0, 0)),
            #[cfg(windows)]
            oled_shift: (0, 0),
            win_x: 0.0,
            sys: (None, false, PollClock::default()),
            #[cfg(windows)]
            system_state,
            #[cfg(windows)] system_ready:false,
            #[cfg(windows)] system_rx,
            fullscreen:None,
            input_state:daozai::input::Monitor::new(initial_input),
            #[cfg(windows)] input_keys:daozai::input::Shortcuts::start(),
            #[cfg(windows)] incoming,
            #[cfg(windows)] messengers:Default::default(),
            #[cfg(windows)] unread_at:PollClock::default(),
            #[cfg(windows)] opening_messenger:None,
            #[cfg(windows)] tray_opening:None,
            #[cfg(windows)] hidden:false,
            #[cfg(windows)] backdrop:None,
            #[cfg(windows)]
            native,
            #[cfg(all(windows, feature = "sdk-material"))]
            material,
            #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
            material_debug,
            #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
            material_requested_id,
            #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
            material_source: None,
            #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
            material_failed: false,
            #[cfg(windows)]
            tray,
            #[cfg(windows)]
            autostart,
            #[cfg(windows)]
            bt_rx: None,
            bt: Vec::new(),
            bt_ready: false,
            bt_present: None,
            #[cfg(windows)]
            receiver_rx: None,
            receivers: Vec::new(),
            volume_quiet: PollClock::default(),
            mail: None,
            mail_sig: None,
            cal: None,
            cal_sig: None,
            clipboard_watch: None,
            quota: daozai::quota::Service::start(), quota_sig: None, quota_at: PollClock::default(),
            pace_at: PollClock::default(),
            #[cfg(windows)] pick_rx: None,
        }
    }

    #[cfg(windows)]
    fn poll_tray(&mut self) {
        use daozai::tray::{self, Event};
        let events = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for e in events {
            match e {
                Event::OpenSettings=>self.app.open_settings(),
                Event::OpenCalendar=>self.app.open_calendar(None),
                Event::TogglePet => {
                    self.app.set_pet(!self.app.settings.pet);
                    self.app.say(if self.app.settings.pet { "吉祥物已開啟" } else { "吉祥物已關閉" });
                }
                Event::ToggleMinimal => {
                    self.app.set_minimal(!self.app.settings.minimal);
                    self.app.say(if self.app.settings.minimal { "極簡劉海已開啟" } else { "極簡劉海已關閉" });
                }
                Event::ToggleAutostart => {
                    let want = !self.autostart;
                    match tray::set_autostart(want) {
                        Ok(()) => {
                            self.autostart = want;
                            self.app.say(if want { "已設為開機啟動" } else { "已取消開機啟動" });
                        }
                        Err(e) => self.app.say(e),
                    }
                }
            }
        }
        if let Some(t) = &self.tray {
            t.sync(tray::State { pet: self.app.settings.pet, minimal: self.app.settings.minimal, autostart: self.autostart });
        }
    }

    #[cfg(windows)]
    fn next_horizontal_width(&self, scale: f32) -> f32 {
        let available = self.placed_bounds.map_or(app::WIN_W, |bounds| {
            ((bounds.right - bounds.left) as f32 / scale).floor().max(app::WIN_W)
        });
        let wanted = self.app.requested_horizontal_width().max(self.horizontal_width);
        // 預留一小段餘量，常駐數值更新時不必反覆調整原生窗口。
        ((wanted / 64.0).ceil() * 64.0).min(available)
    }

    fn env(&mut self, ctx: &egui::Context) -> Env {
        if let Some((source,rx))=&self.music_volume_rx {
            if let Ok(success)=rx.try_recv() {
                if !success && self.media.lock().is_ok_and(|media|media.source==*source) {
                    self.app.say("音樂應用程式音量暫不可調，請稍後重試");
                }
                self.music_volume_rx=None;
            }
        }
        let (clock, today, date) = local_now();
        // 電量變化很慢，每 5 秒讀一次就夠
        if self.sys.2.ready(Duration::from_secs(5)) {
            let (b, c) = read_power();
            if self.app.settings.show_battery && self.sys.0.is_some() && self.sys.1!=c && self.app.settings.system_hud {self.app.alert(if c {"電源已連線"}else{"已切換電池供電"},b.map(|v|format!("當前電量 {v}%")).unwrap_or_else(||"桌面電源狀態已更新".into()),5,false);}
            if self.app.settings.show_battery && b.is_some_and(|v|v<=20) && !c && self.sys.0.is_some_and(|v|v>20) {self.app.alert("電量偏低",format!("剩餘 {}% · 請連線電源",b.unwrap()),5,true);}
            self.sys = (b, c, PollClock::now());
        }
        let ppp = ctx.pixels_per_point();
        let origin = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min).unwrap_or(Pos2::new(self.win_x, 0.0));
        #[cfg(windows)]
        let origin=self.native.as_ref().and_then(|w|w.logical_origin(ppp)).unwrap_or(origin);
        let desktop_cursor=desktop_cursor();
        let cursor=desktop_cursor.map(|(x,y)|Pos2::new(x as f32/ppp-origin.x,y as f32/ppp-origin.y));
        #[cfg(windows)]
        let cursor=cursor.filter(|_|!self.native.as_ref().is_some_and(|w|w.holding_through_strip()));
        // 所在螢幕換算到窗口邏輯座標，供通知詳情等浮層避開螢幕邊緣。
        #[cfg(windows)]
        let screen=self.placed_bounds.map(|b|{
            egui::Rect::from_min_max(Pos2::new(b.left as f32/ppp-origin.x,b.top as f32/ppp-origin.y),Pos2::new(b.right as f32/ppp-origin.x,b.bottom as f32/ppp-origin.y))
        });
        #[cfg(not(windows))]
        let screen=None;
        #[cfg(windows)]
        let (backdrop,glass_blur)=(self.backdrop.as_ref().and_then(|b|b.color()),self.native.as_ref().is_some_and(|w|w.blur_active()));
        #[cfg(not(windows))]
        let (backdrop,glass_blur)=(None,false);
        #[cfg(windows)]
        let screen_locked=daozai::system::screen_locked();
        #[cfg(not(windows))]
        let screen_locked=false;
        Env {
            t: self.t0.elapsed().as_secs_f64(),
            clock,
            today,
            date,
            battery: self.sys.0,
            charging: self.sys.1,
            network: Some(self.system_state.network),
            cursor,
            desktop_cursor,
            primary_down:{
                #[cfg(windows)] {self.app.dragging_position().then(||unsafe {
                    use windows::Win32::UI::{Input::KeyboardAndMouse::{GetAsyncKeyState,VK_LBUTTON,VK_RBUTTON},WindowsAndMessaging::{GetSystemMetrics,SM_SWAPBUTTON}};
                    let key=if GetSystemMetrics(SM_SWAPBUTTON)!=0 {VK_RBUTTON}else{VK_LBUTTON};
                    GetAsyncKeyState(key.0 as i32)<0
                })}
                #[cfg(not(windows))] {None}
            },
            cancel_position_drag:{
                #[cfg(windows)] {self.app.dragging_position() && unsafe {
                    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState,VK_ESCAPE};
                    GetAsyncKeyState(VK_ESCAPE.0 as i32)<0
                }}
                #[cfg(not(windows))] {false}
            },
            idle_seconds: {
                #[cfg(windows)] {Some(daozai::system::idle_seconds())}
                #[cfg(not(windows))] {None}
            },
            screen_locked,
            recording: false,
            fullscreen_hidden: {
                #[cfg(windows)] {self.hidden}
                #[cfg(not(windows))] {false}
            },
            browser_at_top: {
                #[cfg(windows)] {if self.app.settings.browser_minimal {self.native.as_mut().and_then(|native|native.browser_at_top(&self.app.settings))}else{None}}
                #[cfg(not(windows))] {None}
            },
            media: self.media.lock().map(|m| m.clone()).unwrap_or_default(),
            volume: self.system_state.volume,
            bt: self.bt.clone(),
            bt_ready: self.bt_ready,
            bt_present: self.bt_present,
            receivers: self.receivers.clone(),
            screen,
            backdrop,
            glass_blur,
            opaque_surface: {
                #[cfg(windows)] {self.native.as_ref().is_some_and(|w|w.opaque_surface())}
                #[cfg(not(windows))] {false}
            },
            #[cfg(all(windows, feature = "sdk-material"))]
            material_active: self.material.is_some() && self.placed && !self.hidden && !screen_locked,
            #[cfg(all(windows, feature = "sdk-material"))]
            material_appearance: self.material.as_ref().map_or_else(Default::default, daozai::material::Runtime::appearance),
        }
    }
}

impl eframe::App for Shell {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    #[cfg(windows)]
    fn raw_input_hook(&mut self, ctx:&egui::Context, input:&mut egui::RawInput) {
        if input.viewport_id != egui::ViewportId::ROOT || self.native.is_none() {return;}
        let size=if self.app.settings.dock.is_side() {
            egui::vec2(daozai::side_dock::SIDE_W,daozai::side_dock::SIDE_H)
        } else {
            let width = self.next_horizontal_width(ctx.pixels_per_point());
            if self.horizontal_width != width {
                self.horizontal_width = width;
                self.placement_at = PollClock::default();
            }
            egui::vec2(width + app::CANVAS_W - app::WIN_W, app::WIN_H)
        };
        input.screen_rect=Some(egui::Rect::from_min_size(Pos2::ZERO,size));
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let update_start=Instant::now();
        #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
        self.reconcile_material(ctx, _frame.wgpu_render_state());
        #[cfg(windows)]
        self.app.poll_plugin_notices();
        // 相容渲染（Direct3D 12）在部分顯示卡與遠端桌面交付不了首幀，島體會整窗隱形。
        // 等不到首幀時自動寫回設定並用普通 OpenGL 重開，不再讓島體消失。
        #[cfg(windows)]
        if self.app.render_compat_running && self.app.settings.render_compat
            && self.t0.elapsed()>=Duration::from_secs(5)
            && self.native.as_ref().is_some_and(|window|window.layered_startup_missed())
        {
            self.app.settings.render_compat=false;
            self.app.settings.render_compat_reason="相容渲染未交付首幀，已自動回到普通繪製".into();
            self.app.settings.save();
            if diagnostics::spawn_replacement_with_args(&[]) {
                self.app.save_window_before_exit();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        daozai::resources::FRAMES.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        let frame_start=Instant::now();
        let mut marks:Vec<(&str,Duration)>=Vec::with_capacity(10);
        macro_rules! mark {($name:expr)=>{marks.push(($name,frame_start.elapsed()));}}
        // i3 或筆電自動套用較低的影格上限；手動「完整效能」不受影響。
        let eco = self.app.settings.eco_active(self.sys.0.is_some());
        let frame_period = Duration::from_secs_f64(if eco {1.0/30.0} else {1.0/60.0});
        if self.resource_at.ready(Duration::from_secs(30)){
            let (count,bytes)={let textures=ctx.tex_manager();let textures=textures.read();(textures.num_allocated(),textures.allocated().map(|(_,info)|info.bytes_used()).sum())};
            daozai::resources::TEXTURES.store(count,std::sync::atomic::Ordering::Relaxed);
            daozai::resources::TEXTURE_BYTES.store(bytes,std::sync::atomic::Ordering::Relaxed);
            daozai::resources::GALLEYS.store(ctx.fonts(|fonts|fonts.num_galleys_in_cache()),std::sync::atomic::Ordering::Relaxed);
            self.resource_at=PollClock::now();
        }
        let music_on=self.app.module_on(app::MUSIC_PAGE);
        let guarded=daozai::resources::GUARD.tripped();
        if music_on && guarded && !self.guard_notified {
            // 資源保護熔斷：停止音樂會話輪詢（含封面、網易雲日誌）與歌詞查詢，保住使用者電腦，重啟後恢復。
            self.guard_notified=true;self.app.opts.fetch_lyrics=false;
            self.app.alert("鬼島已暫停音樂功能","檢測到資源佔用異常，已暫停讀取音樂資訊和歌詞。重啟鬼島即可恢復；診斷記錄在資料目錄的 diagnostics 資料夾。",0,false);
        }
        self.media_enabled.store(music_on && !guarded,std::sync::atomic::Ordering::Relaxed);
        if !music_on {
            self.seek_rx=None;
            self.music_volume_rx=None;
            self.media_fast_until=None;
        }
        if self.media_fast_until.is_some_and(|until|Instant::now()>=until){self.media_fast_until=None;}
        self.media_enabled.set_interval(if self.media_fast_until.is_some(){smtc::POLL_FAST}else{self.app.media_poll_interval()});
        // 設定裡改了島體大小：下一幀起主窗口按新倍率柵格化，定位邏輯隨像素比變化同步調整畫布。
        #[cfg(windows)] eframe::set_root_viewport_scale(self.app.settings.island_scale());
        #[cfg(windows)]
        thread_local!{static AFTER_INTERACTIVE_CAPTURE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
        #[cfg(windows)]
        if let Some(start)=_frame.interactive_frame_start {
            self.frame_at=start;
            AFTER_INTERACTIVE_CAPTURE.set(true);
        } else if AFTER_INTERACTIVE_CAPTURE.replace(false) {
            // 交互截圖幀之後緊跟的這一幀負責把讀回畫面交給分層窗口，只隔幾毫秒就會到來。
            // 再按幀間隔睡一次會錯過下一次螢幕重新整理，切頁等動畫掉到 30 幀；節奏已由交互截圖的截止時間控制。
            self.frame_at=Instant::now();
        } else {
            // 用幀間隔限制重新整理，繞過部分 Intel 驅動在垂直同步中的忙等待。
            let delay=frame_period.saturating_sub(self.frame_at.elapsed());
            if !delay.is_zero(){std::thread::sleep(delay);}
            self.frame_at=Instant::now();
        }
        mark!("幀間隔等待");
        #[cfg(windows)]
        self.poll_tray();
        #[cfg(windows)]
        let foreground_changed=self.native.as_mut().is_some_and(|window|window.take_foreground_change());
        #[cfg(windows)]
        if foreground_changed {
            // 切到別的程序：收起，並在光標離開前不再自動展開
            self.app.foreground_changed(ctx);
        }
        #[cfg(windows)]
        let offset=self.app.placement_offset();
        #[cfg(windows)]
        let shift=self.oled_shift;
        // 拖動時位置不取整，按萬分之一比例比較，窗口逐幀平滑跟隨。
        #[cfg(windows)]
        if self.native.as_ref().is_some_and(|w|w.take_display_change()) {self.placement_at=PollClock::default();}
        #[cfg(windows)]
        let placement_key=(self.app.settings.display_id.clone(),(offset*10000.0).round() as i32,self.app.settings.dock,self.app.settings.avoids_top_bar(),shift);
        #[cfg(windows)]
        let refresh=self.placement_at.ready(Duration::from_secs(1));
        #[cfg(windows)]
        if refresh || self.placement_key.0!=placement_key.0 {
            self.placement_at=PollClock::now();
            self.app.displays=daozai::display_layout::connected();
        }
        #[cfg(windows)]
        let display=daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id);
        #[cfg(windows)]
        let bounds=display.map(|d|d.dock_bounds(self.app.settings.dock,self.app.settings.avoids_top_bar()));
        #[cfg(windows)]
        if self.app.settings.dock==daozai::model::Dock::Bottom && display.is_some_and(|d|d.auto_bottom!=0) && !self.hidden {
            ctx.request_repaint_after(Duration::from_millis(32));
        }
        #[cfg(windows)]
        if !self.placed || refresh || self.placed_bounds!=bounds || self.placement_scale!=ctx.pixels_per_point() || self.placement_key!=placement_key {
            self.placement_scale=ctx.pixels_per_point();
            let moving_display=self.placed && (self.app.dragging_position() || self.placement_key.0!=placement_key.0);
            self.placement_key=placement_key;
            let scale=display.filter(|_|moving_display).map_or(self.placement_scale,|d|d.scale(self.app.settings.island_scale()*ctx.zoom_factor()));
            if bounds.is_some_and(|b|self.native.as_mut().is_some_and(|w|w.place_on_display(scale,b,offset,self.app.settings.dock,shift,self.horizontal_width))) {
                self.placed_bounds=bounds;
                if !self.placed {
                    diagnostics::startup("目標螢幕物理座標定位完成，已請求顯示");
                    self.placed=true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                }
            } else if self.t0.elapsed()>=Duration::from_secs(2) {
                // Do not leave a hidden startup window forever when monitor discovery fails.
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
        }
        mark!("定位");
        #[cfg(not(windows))]
        if !self.placed {
            if let Some(mon)=ctx.input(|i|i.viewport().monitor_size) {
                self.placed=true;self.win_x=((mon.x-app::WIN_W)/2.0).round();
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(self.win_x,0.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
        }
        #[cfg(windows)]
        {
            while let Ok(observation)=self.system_rx.try_recv(){
                let next=observation.input;
                let manual=next.is_some_and(|state|self.input_keys.as_ref().is_some_and(|keys|keys.allows(state.context)));
                if let Some(label)=self.input_state.observe(next,manual){
                    if let Some(keys)=&self.input_keys{keys.clear();}
                    if self.app.settings.system_hud{self.app.alert("鍵盤輸入語言",label,5,false);}
                }
                let new=observation.system;
                // 切換輸出裝置時，系統會恢復該裝置的音量；等待它穩定後再提示調節。
                if new.audio_endpoint!=self.system_state.audio_endpoint {self.volume_quiet=PollClock::now();}
                if self.system_ready && self.app.settings.system_hud {
                    for (title,body) in new.changes(&self.system_state) {
                        // 拖動音量條剛改過音量時，系統回聲不再單獨彈一條。
                        if title=="系統音量" && !self.volume_quiet.ready(Duration::from_millis(900)) { continue; }
                        self.app.alert(title,body,5,false);
                    }
                }
                self.system_state=new;
                self.system_ready=true;
                self.fullscreen=observation.fullscreen;
            }
            self.hidden=!self.app.dragging_position() && daozai::display_layout::hide_for_fullscreen(self.app.settings.hide_fullscreen,self.fullscreen,daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id).map(|d|d.bounds));
            // 毛玻璃：在島體左右兩側和畫布底邊（都在窗口區域之外）取樣，估計島背後的明暗。
            if self.app.effective_skin().is_glass() && !self.hidden {
                let sampler=self.backdrop.get_or_insert_with(daozai::backdrop::Sampler::start);
                let ppp=ctx.pixels_per_point();
                if let Some(origin)=self.native.as_ref().and_then(|w|w.logical_origin(ppp)) {
                    let points=self.app.backdrop_points(self.horizontal_width);
                    sampler.set_points(points.iter().map(|&(x,y)|(((origin.x+x)*ppp).round() as i32,((origin.y+y)*ppp).round() as i32)).collect());
                }
            } else {
                self.backdrop=None;
            }
            mark!("系統狀態與取樣");
            let wireless_on=self.app.module_on(app::BLUETOOTH_PAGE);
            if self.app.settings.bluetooth_notifications || wireless_on {
                if self.bt_rx.is_none() {self.bt_rx=Some(daozai::bt::spawn(self.app.wireless_compat_store()));}
            } else {
                self.bt_rx=None;
                self.bt.clear();
                self.bt_ready=false;
                self.bt_present=None;
            }
            if let Some(service)=&self.bt_rx {
                service.set_airpods_active(wireless_on);
                while let Ok(report)=service.rx.try_recv(){
                    self.bt=report;
                    self.bt_present=None;
                    self.bt_ready=true;
                }
            }
            if wireless_on {
                let service=self.receiver_rx.get_or_insert_with(||{
                    let ctx=ctx.clone();
                    daozai::bt::spawn_receivers(self.app.wireless_compat_store(),move||ctx.request_repaint())
                });
                while let Ok(found)=service.rx.try_recv(){self.receivers=found;}
            } else {
                self.receiver_rx=None;
                self.receivers.clear();
            }
            mark!("藍牙與無線");
            let previous_pending=self.app.pending_messengers.clone();
            for event in self.messengers.poll_taskbar(ctx,&self.app.settings){match event{
                TaskbarEvent::Status(client,status)=>self.app.set_messenger_status(client,status),
                TaskbarEvent::Message(unread,target)=>{
                    if let Some(unread)=self.messengers.register_taskbar(unread,target){self.app.receive_messenger_reminder(unread);}
                }
            }}
            if let Some(rx)=&self.incoming {
                rx.taskbar_settings(&self.app.settings);
                while let Ok(event)=rx.try_recv(){match event {
                    daozai::system::Incoming::Revoked=>{self.app.settings.read_notifications=false;self.app.settings.save();},
                    daozai::system::Incoming::Status(s)=>self.app.listener_status=s,
                    daozai::system::Incoming::SocialSeed(seeds)=>self.app.seed_social(seeds),
                    daozai::system::Incoming::Message(a,id,b,target,launch)=>{
                        if target.is_some_and(|target|self.messengers.track(target)==Err(OpenError::Exited)){continue;}
                        self.app.receive_notification_from_with_launch(a,id,b,target.map(|target|target.unread),launch);
                    }
                }}
            }
            let unread_changed=self.app.pending_messengers!=previous_pending;
            let unread_poll_due=self.unread_at.ready(Duration::from_secs(1));
            if unread_changed || unread_poll_due{
                self.clear_exited_messengers(ctx);
            }
            if !self.app.pending_messengers.is_empty(){ctx.request_repaint_after(Duration::from_secs(1));}
            let sources=messenger_foreground_sources(&self.app.pending_messengers,
                foreground_changed || self.app.pending_messengers!=previous_pending,unread_poll_due);
            if !sources.is_empty(){
                match self.messengers.foreground(&sources){
                    Some((source,pid))=>{
                        if self.app.pending_messengers.iter().any(|u|u.viewed_by(source,pid)){
                            messenger::windows::trace(format!("島上清除 {} 帳號 {pid}（前台切換={foreground_changed}）",source.name()));
                            self.messengers.viewed_client(source,pid);
                            self.app.viewed_client(source,pid);
                        }
                    }
                    None=>if foreground_changed{messenger::windows::trace(format!("前台切換但不是訊息客戶端主窗口：{}；島上未讀 {:?}",messenger::windows::describe_foreground(),self.app.pending_messengers.iter().map(|u|(u.source.name(),u.pid)).collect::<Vec<_>>()));},
                }
            }
            if self.tray_opening.as_ref().is_some_and(|(unread,_)|!self.app.pending_messengers.contains(unread)){
                self.tray_opening=None;
            }
            if let Some((unread,rx))=&self.tray_opening {
                let unread=*unread;
                match rx.try_recv(){
                    Ok(Ok(opened))=>{
                        self.tray_opening=None;
                        if opened.unread!=unread && self.messengers.replace_opened(unread,opened).is_err(){
                            self.app.reveal_messenger_notice(unread);
                            self.app.messenger_unavailable(OpenError::Unavailable.message(unread.source));
                        }else{
                            if opened.unread!=unread{self.app.receive_messenger_reminder(opened.unread);}
                            if !self.confirm_messenger_open(opened.unread){
                                self.opening_messenger=Some((opened.unread,Instant::now()));
                                ctx.request_repaint_after(Duration::from_secs(4));
                            }
                        }
                    }
                    Ok(Err(error))=>{
                        self.tray_opening=None;
                        if error==OpenError::Exited{self.app.discard_unread(unread);}
                        else if unread.source.adapter().dismiss_unread{self.app.reveal_messenger_notice(unread);}
                        self.app.messenger_unavailable(error.message(unread.source));
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected)=>{
                        messenger::windows::trace(format!("喚起 {} 帳號 {}：喚起執行緒異常結束，未返回結果",unread.source.name(),unread.pid));
                        self.tray_opening=None;self.app.messenger_unavailable(format!("{} 暫時無法響應，請重試",unread.source.name()));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty)=>{}
                }
            }
            if let Some((unread,started))=self.opening_messenger {
                if !self.app.pending_messengers.contains(&unread){self.opening_messenger=None;}
                else if started.elapsed()>=Duration::from_secs(4){
                    self.opening_messenger=None;
                    if !self.confirm_messenger_open(unread){
                        messenger::windows::trace(format!("喚起 {} 帳號 {}：等待原窗口到前台超時（前台是 {}）",unread.source.name(),unread.pid,messenger::windows::describe_foreground()));
                        self.app.messenger_unavailable(format!("{}尚未切到前台，可點圖標重試",unread.source.name()));
                    }
                }
            }
        }
        // 背景開啟的檔案選擇視窗有結果了就交給介面，主執行緒全程不被對話框卡住。
        #[cfg(windows)] self.poll_pick_files();
        if let Some((message,rx))=&self.seek_rx {
            if let Some(success)=match rx.try_recv(){Ok(success)=>Some(success),Err(std::sync::mpsc::TryRecvError::Disconnected)=>Some(false),Err(_)=>None}{
                let message=*message;
                self.seek_rx=None;
                if !success{self.app.say(message);}
            }
        }
        mark!("訊息客戶端");
        let env = self.env(ctx);
        mark!("環境");
        #[cfg(windows)]
        if self.native.as_ref().is_some_and(|w|w.page_scroll_cancelled()) {self.app.cancel_page_scroll();}
        self.reconcile_modules(ctx);
        mark!("模塊對齊");
        // v0.5.5 郵件：開關 / 間隔 / 帳號清單變了就重新對齊收信線程，再把事件交給界面。
        // 每幀只比較不復制，確有變化時才複製帳號清單。
        if let Some(mail)=&self.mail {
            let (mail_enabled,mail_interval)=(self.app.mail_active(),self.app.settings.mail_interval);
            if !self.mail_sig.as_ref().is_some_and(|known|(known.0,known.1)==(mail_enabled,mail_interval) && known.2.as_slice()==self.app.mail_accounts()){
                let sig=(mail_enabled,mail_interval,self.app.mail_accounts().to_vec());
                let accounts:&[daozai::mail::Account]=if sig.0{ &sig.2 }else{ &[] };
                mail.sync(accounts,sig.1);
                self.mail_sig=Some(sig);
            }
            while let Some(ev)=mail.try_recv(){self.app.mail_event(ev);}
        }
        // 行程連線或自動同步開關變化時下發給工作線程。
        // 錄製/截圖演示用的是假帳號，別讓真服務去連（會立刻失敗、把狀態改成紅色）。
        #[cfg(feature="record")]
        let cal_demo=std::env::var("KUIDAO_CAL_DEMO").is_ok();
        #[cfg(not(feature="record"))]
        let cal_demo=false;
        if let Some(service)=&self.cal {
            let auto_sync=self.app.settings.calendar_auto_sync;
            let cal_same=self.cal_sig.as_ref().is_some_and(|(known,known_sync)|*known_sync==auto_sync && if cal_demo{known.is_empty()}else{self.app.calendar_configs_match(known)});
            if !cal_same{
                let cal=if cal_demo{Vec::new()}else{self.app.calendar_configs()};
                service.configure(cal.clone(),auto_sync);
                self.cal_sig=Some((cal,auto_sync));
            }
            while let Some(ev)=service.try_recv(){self.app.calendar_event(ev);}
        }
        #[cfg(feature="record")] let quota_demo=std::env::var("KUIDAO_QUOTA_DEMO").is_ok();
        #[cfg(not(feature="record"))] let quota_demo=false;
        if !quota_demo {
            let (active,config)=(self.app.quota_active(),self.app.quota_config());
            if !self.quota_sig.as_ref().is_some_and(|known|quota_sig_matches(known,active,config)) || self.quota_at.ready(Duration::from_secs(180)){
                let sig=quota_sig(active,config);
                let accounts:Vec<_>=sig.1.iter().filter(|a|sig.0 && a.enabled).cloned().collect();
                if self.quota.refresh(accounts.clone()){self.app.quota_pending(&accounts);self.quota_sig=Some(sig);self.quota_at=PollClock::now();}
            }
            while let Some(ev)=self.quota.try_recv(self.app.quota_config()){self.app.quota_event(ev);}
        }
        mark!("郵件行程額度");
        let mut out = None;
        let pre_cost=frame_start.elapsed();
        let pre_parts={let mut last=Duration::ZERO;marks.iter().filter_map(|(name,at)|{let part=at.saturating_sub(last);last=*at;(part>=Duration::from_micros(500)).then(||format!("{name} {:.1}",part.as_secs_f64()*1000.0))}).collect::<Vec<_>>().join("、")};
        #[cfg(all(windows, feature = "sdk-material"))]
        if !env.material_active {
            if let Some(material) = &mut self.material { material.suspend(); }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                // 左右停靠時畫布是豎向的 SIDE_W × SIDE_H。
                #[cfg(windows)]
                let width = self.horizontal_width;
                #[cfg(not(windows))]
                let width = app::WIN_W;
                let size=if self.app.settings.dock.is_side() {egui::vec2(daozai::side_dock::SIDE_W,daozai::side_dock::SIDE_H)} else {egui::vec2(width,app::WIN_H)};
                let win = egui::Rect::from_min_size(ui.max_rect().min,size);
                let mut draw = || self.app.frame(ui, win, &env);
                #[cfg(all(windows, feature = "sdk-material"))]
                if let Some(material) = self.material.as_mut().filter(|_| env.material_active) {
                    out = Some(material.draw(draw));
                    return;
                }
                out = Some(draw());
            });
        let Some(out) = out else { return };
        #[cfg(windows)]
        if !self.app.settings.dock.is_side() && self.next_horizontal_width(ctx.pixels_per_point()) != self.horizontal_width {
            ctx.request_repaint();
        }
        let draw_cost=frame_start.elapsed()-pre_cost;
        #[allow(unused_mut)]
        let mut native_cost=Duration::ZERO;
        #[cfg(all(windows, feature = "sdk-material"))]
        let mut out = out;
        #[cfg(windows)]
        // 頁面自己驅動的動畫（天氣日出日落、性能詳情、翻頁後的頁面緩動）靠 egui 立即重繪推進，
        // 相容渲染下也按交互幀交付。插件狀態頁已經在 FrameOut 標記畫布動畫，截圖回調的重繪只負責交付。
        let page_animating = self.app.render_compat_running && out.expanded
            && !self.app.is_plugin_status_page() && ctx.requested_repaint_last_pass();
        #[cfg(windows)]
        let interactive_transition = !self.hidden && (out.interactive_transition || page_animating);
        #[cfg(windows)]
        let last_transition_frame = std::mem::replace(&mut self.was_interactive_transition,interactive_transition);

        #[cfg(windows)]
        {
            // 先處理本幀輸入和動畫，再決定是否移動，避免懸停或按下的首幀仍使用舊狀態。
            let hovering=env.cursor.is_some_and(|p|out.hit.contains(p)||out.notice_hit.is_some_and(|r|r.contains(p)));
            let shift=if !self.app.settings.oled_shift {(0,0)}
                else if !self.hidden && !hovering && self.app.oled_shift_idle(ctx) {
                    ctx.request_repaint_after(daozai::oled_shift::until_next_step(self.t0.elapsed()));
                    let target=daozai::oled_shift::shift(true,self.app.settings.dock,self.t0.elapsed());
                    daozai::oled_shift::toward(self.oled_shift,target)
                } else {self.oled_shift};
            if shift!=self.oled_shift {
                self.oled_shift=shift;
                let display=daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id);
                if display.is_some_and(|d|self.native.as_mut().is_some_and(|w|w.place_on_display(ctx.pixels_per_point(),d.dock_bounds(self.app.settings.dock,self.app.settings.avoids_top_bar()),self.app.placement_offset(),self.app.settings.dock,shift,self.horizontal_width))) {
                    self.placement_key.4=shift;
                }
                ctx.request_repaint();
            }
        }

        #[cfg(windows)]
        if let Some(native) = &mut self.native {
            native.begin_crop_frame(_frame.root_gl_front_ready);
            // 相容渲染：讀回的畫面交給分層窗口，邊緣保留抗鋸齒。畫面變化（或有其他輸入）時才請求下一次讀回，
            // 讀回完成本身觸發的那一幀若畫面沒變就停下，靜止時不會一直空轉。
            if native.wants_frames() {
                let (shot,other_input)=ctx.input(|i|(
                    i.events.iter().rev().find_map(|e|match e{egui::Event::Screenshot{image,..}=>Some(image.clone()),_=>None}),
                    i.events.iter().any(|e|!matches!(e,egui::Event::Screenshot{..})),
                ));
                let changed=shot.as_ref().is_some_and(|image|native.present_frame(image.size,image.as_raw()));
                let startup_capture=(!self.hidden && native.waiting_for_first_layered_frame())
                    .then(||self.frame_at+frame_period);
                // 若首張截圖沒產生回調，也繼續嘗試，直到正常交接或走輪廓回退。
                if let Some(deadline)=startup_capture {schedule_repaint(ctx,deadline.saturating_duration_since(Instant::now()));}
                // 動畫剛停穩時也交付最後一幀，避免最終位置延遲到下一次閒置重新整理。
                let capture_transition=interactive_transition || (last_transition_frame && !self.hidden);
                let interactive=other_input || capture_transition || startup_capture.is_some();
                if shot.is_none() || changed || interactive {
                    // 輸入結束後，短暫的切換過渡仍需逐幀交付。
                    let now=Instant::now();
                    match daozai::layered::readback_delay(self.readback_at,now,interactive,out.repaint_after) {
                        None=>{
                            self.readback_at=Some(now);
                            let data=if let Some(deadline)=startup_capture {
                                egui::UserData::new(eframe::InteractiveCapture(deadline))
                            } else if capture_transition && self.app.render_compat_running {
                                egui::UserData::new(eframe::InteractiveCapture(self.frame_at+frame_period))
                            } else {Default::default()};
                            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(data));
                        }
                        Some(wait)=>ctx.request_repaint_after(wait),
                    }
                }
            }
            let r = |r: egui::Rect| (r.left(), r.top(), r.width(), r.height());
            // 保留主窗口的事件循環，避免全屏隱藏後設定窗口無法關閉或重新打開。
            let region=if self.hidden {(0.0,0.0,0.0,0.0)} else {r(out.region)};
            let hit=if self.hidden || out.click_through && out.notice_hit.is_none() {(0.0,0.0,0.0,0.0)} else {r(out.hit)};
            let ppp=ctx.pixels_per_point();
            let glass=if self.hidden {None}else{out.glass.as_deref()};
            #[cfg(all(windows, feature = "sdk-material"))]
            let glass=glass.filter(|_| self.material.is_none());
            // 系統模糊要鋪滿整塊輪廓，開著時不收緊窗口外框。
            let tight=(!self.hidden && native.supports_compact_bounds() && !out.blur
                && !self.app.settings.minimal && !out.click_through).then(||{
                let painted=ctx.paint_bounds();
                if painted.is_positive() {
                    painted.expand(2.0/ppp).union(out.hit).union(out.notice_hit.unwrap_or(egui::Rect::NOTHING)).intersect(out.region)
                } else {out.region}
            });
            native.request_crop(tight,out.geometry_transitioning);
            let native_start=Instant::now();
            if let Some(wait)=native.update(region, hit, if self.hidden{None}else{out.notice_hit.map(r)},if self.hidden{None}else{out.file_drop_zone.map(r)},glass,out.blur,ppp, out.editing && !self.hidden, !self.hidden && out.expanded,if self.hidden {None}else{out.resident_clip.as_deref()}) {
                ctx.request_repaint_after(wait);
            }
            let pill_hover=(!self.hidden && out.resident_clip.is_some()
                && self.app.settings.island_shape==daozai::model::IslandShape::Pill).then_some(out.hit);
            native.watch_collapsed_pill_edge(pill_hover,ppp,self.app.settings.dock);
            native_cost=native_start.elapsed();
            _frame.root_window_offset=native.paint_offset();
            native.set_page_scroll_area(out.page_scroll_area.filter(|_|!self.hidden && out.expanded),ppp);
            if !self.hidden && self.app.settings.dock==daozai::model::Dock::Top {
                let on_top=self.app.settings.avoid_top_bar && self.app.settings.top_bar_on_top;
                if let Some(display)=daozai::display_layout::selected(&self.app.displays,&self.app.settings.display_id)
                    .filter(|_|on_top || out.top_bar_notice.is_some()) {
                    let notice=out.top_bar_notice.filter(|_|!on_top).map(|rect|(rect,ppp));
                    native.keep_above_top_bar(display.bounds,notice);
                }
            }
        }
        #[cfg(all(windows, feature = "sdk-material"))]
        if let Some((material, window)) = self.material.as_mut().zip(self.native.as_mut()) {
            // 原生定位、裁剪及樣式更新完畢後，再確認截圖排除和採樣位置。
            match material.finish(ctx, window, &mut out, env.t, env.desktop_cursor) {
                Ok(delay) => {
                    self.app.material_capture_forced |= material.capture_ready();
                    if let Some(delay) = delay { schedule_repaint(ctx, delay); }
                }
                Err(error) => {
                    self.material = None;
                    let installed = self.app.material_active_id.take().is_some();
                    #[cfg(feature = "sdk-js")]
                    if installed {
                        self.material_source = None;
                        self.material_failed = true;
                    }
                    Self::restore_capture_preference(&mut self.app, self.native.as_mut());
                    disable_material(&mut self.app, ctx, error, installed);
                }
            }
        }
        for cmd in out.cmds {
            match cmd {
                Cmd::Media(t) => {
                    if !self.app.module_on(app::MUSIC_PAGE) {continue;}
                    self.media_fast_until=Some(Instant::now()+Duration::from_secs(3));self.media_enabled.set_interval(smtc::POLL_FAST);
                    let source=self.media.lock().map(|media|media.source.clone()).unwrap_or_default();
                    let message=if source.eq_ignore_ascii_case("cloudmusic.exe"){"網易雲暫未適配進度跳轉，請在客戶端調整"}
                        else if source.eq_ignore_ascii_case("bodian_pc.exe"){"波點音樂暫未適配進度跳轉，請在客戶端調整"}
                        else if source.eq_ignore_ascii_case("kwmusic.exe"){"酷我音樂暫未適配進度跳轉，請在客戶端調整"}
                        else{"播放器未完成跳轉，請開啟客戶端後重試"};
                    if self.media_control.is_none(){self.media_control=smtc::ControlWorker::start(ctx.clone());}
                    match self.media_control.as_ref().ok_or(()).and_then(|worker|worker.submit(t,source)){
                        Ok(Some(rx))=>self.seek_rx=Some((message,rx)),Ok(None)=>{},Err(())=>self.app.say("播放器正在響應，請稍後重試"),
                    }
                }
                Cmd::MusicVolume(command,source)=>{
                    if !self.app.module_on(app::MUSIC_PAGE) {continue;}
                    self.media_fast_until=Some(Instant::now()+Duration::from_secs(3));self.media_enabled.set_interval(smtc::POLL_FAST);
                    if self.media_control.is_none(){self.media_control=smtc::ControlWorker::start(ctx.clone());}
                    match self.media_control.as_ref().ok_or(()).and_then(|worker|worker.submit(command,source.clone())){
                        Ok(Some(rx))=>self.music_volume_rx=Some((source,rx)),
                        _=>self.app.say("音樂應用程式音量暫不可調，請稍後重試"),
                    }
                }
                #[cfg(windows)]
                Cmd::OpenPluginNotice{source,id,session}=>{
                    self.app.request_plugin_notice_open(&source,&id,&session);
                }
                Cmd::ViewMessenger(unread)=>{
                    #[cfg(windows)] {
                        let was_pending=self.app.pending_messengers.contains(&unread);
                        self.clear_exited_messengers(ctx);
                        if !self.app.pending_messengers.contains(&unread){
                            if was_pending{
                                messenger::windows::trace(format!("喚起 {} 帳號 {}：未開始，帳號程序已退出",unread.source.name(),unread.pid));
                                self.app.messenger_unavailable(OpenError::Exited.message(unread.source));
                            }
                            continue;
                        }
                        if self.tray_opening.is_some(){
                            messenger::windows::trace(format!("喚起 {} 帳號 {}：未開始，上一次喚起還沒結束",unread.source.name(),unread.pid));
                            self.app.messenger_unavailable(OpenError::Busy.message(unread.source));ctx.request_repaint();continue;
                        }
                        match self.messengers.request(unread,&self.app.settings).start(ctx.clone()){
                            Ok(rx)=>self.tray_opening=Some((unread,rx)),
                            Err(error)=>{
                                messenger::windows::trace(format!("喚起 {} 帳號 {}：未開始 {error:?}",unread.source.name(),unread.pid));
                                if error==OpenError::Unidentified{self.app.reveal_messenger_notice(unread);}
                                self.app.messenger_unavailable(error.message(unread.source));ctx.request_repaint();
                            }
                        }
                    }
                }
                Cmd::RestartApp=>{
                    // 先拉起新進程（它會等本進程退出），再像託盤「退出」一樣摘圖標後結束。
                    if diagnostics::spawn_replacement(){
                        self.app.save_window_before_exit();
                        #[cfg(windows)] if let Some(tray)=&self.tray {tray.exit_process();}
                        std::process::exit(0);
                    }else{self.app.say("無法重新啟動鬼島，請從系統匣退出後手動開啟");}
                }
                Cmd::Open(p) => {if let Err(e)=open_path(&p){self.app.say(e);}},
                Cmd::OpenUrl(url)=>{
                    if let Some(url)=daozai::mail::web_url(&url) {
                        if open_path(std::path::Path::new(&url)).is_err(){self.app.say("無法開啟預設瀏覽器，請檢查 Windows 預設應用程式設定");}
                    }
                },
                Cmd::OpenSocial(source,target,launch)=>{
                    if let Err(error)=source.open(target.as_deref(),launch.as_deref()){self.app.say(error);}
                },
                Cmd::CalendarImport=>{
                    #[cfg(windows)] match daozai::system::pick_files_for("選擇要匯入的行事曆檔案（.ics）",true){
                        Ok(files)=>if !files.is_empty(){
                            let read:Vec<(String,String)>=files.iter().map(|path|{
                                let name=path.file_name().map(|n|n.to_string_lossy().to_string()).unwrap_or_default();
                                let text=std::fs::read(path).ok().filter(|raw|raw.len()<=20*1024*1024).map(|raw|String::from_utf8_lossy(&raw).into_owned()).unwrap_or_default();
                                (name,text)
                            }).collect();
                            let note=self.app.import_ics(&read);self.app.say(note);
                        },
                        Err(e)=>self.app.say(format!("無法選擇檔案：{}",e.code())),
                    }
                },
                Cmd::AddFiles=>{
                    #[cfg(windows)] self.pick_files_async(ctx,PickTarget::Shelf,"新增檔案到置物架",true);
                },
                Cmd::DragFile(p)=>{
                    #[cfg(windows)] if let Err(e)=daozai::system::drag_file(&p){self.app.say(format!("無法拖出檔案：{}",e.code()));}
                    ctx.input_mut(|i| i.pointer=Default::default());
                },
                Cmd::DisconnectNotifications=>{#[cfg(windows)]{self.incoming=None;self.app.settings.read_notifications=false;self.app.settings.save();self.app.listener_status="已斷開，不再讀取 Windows 通知".into();}},
                Cmd::Reveal(p)=>{let _=daozai::child_process::spawn(std::process::Command::new("explorer.exe").arg(format!("/select,{}",p.display())));},
                Cmd::QuotaChooseFile=>{
                    #[cfg(windows)] self.pick_files_async(ctx,PickTarget::Quota,"選擇 AI 帳號的登入 JSON 檔案",false);
                },
                Cmd::QuotaRefresh=>{
                    if self.quota_at.ready(Duration::from_secs(15)) {
                        let (active,config)=(self.app.quota_active(),self.app.quota_config());let accounts:Vec<_>=config.accounts.iter().filter(|a|active && a.enabled).cloned().collect();
                        if self.quota.refresh(accounts.clone()){self.app.quota_pending(&accounts);self.quota_at=PollClock::now();}
                    }else{self.app.say("請稍後再重新整理");}
                },
                Cmd::QuotaConnected=>{self.quota_sig=None;},
                Cmd::ToggleAutostart=>{
                    #[cfg(windows)] {let want=!self.autostart;match daozai::tray::set_autostart(want){Ok(())=>self.autostart=want,Err(e)=>self.app.say(e)}}
                },
                Cmd::SetVolume(v)=>{
                    #[cfg(windows)] daozai::system::set_volume(v);
                    self.volume_quiet=PollClock::now();
                },
                Cmd::ToggleMute=>{
                    #[cfg(windows)] daozai::system::toggle_mute();
                    self.volume_quiet=PollClock::now();
                },
                Cmd::Copy(text)=>{ctx.copy_text(text);self.app.say("已複製");},
                Cmd::Notify(title,body,sound)=>{
                    #[cfg(windows)] {
                        if sound==app::NotificationSound::Health {daozai::tray::play_health_sound();}
                        if let Some(tray)=&self.tray {tray.notify(&title,&body,sound==app::NotificationSound::System);}
                    }
                },
                cmd @ (Cmd::RequestNotifications|Cmd::RequestQqNotifications)=>{
                    #[cfg(windows)] {self.app.settings.qq_only=matches!(cmd,Cmd::RequestQqNotifications);self.app.settings.read_notifications=true;self.app.settings.save();self.incoming=None;match daozai::system::connect_with_settings(ctx.clone(),&self.app.settings){Ok(rx)=>{self.incoming=Some(rx);self.app.listener_status="正在請求 Windows 通知許可權…".into();},Err(e)=>self.app.listener_status=format!("Windows 未允許讀取通知：{}。需要相應的系統許可權或應用程式身份。",e.code())}}
                },
                // 模塊關閉時設定項已置灰；萬一仍有命令到達，只提示，不為它臨時啟動服務。
                Cmd::MailSync=>if let Some(mail)=&self.mail {
                    let enabled=self.app.mail_active();
                    let accounts=if enabled{self.app.mail_accounts().to_vec()}else{Vec::new()};
                    mail.sync(&accounts,self.app.settings.mail_interval);
                    self.mail_sig=Some((enabled,self.app.settings.mail_interval,self.app.mail_accounts().to_vec()));
                },
                Cmd::MailTest(account,password)=>match &self.mail {Some(mail)=>mail.test(account,password),None=>self.app.say(MODULE_OFF)},
                Cmd::MailManage(request)=>match &self.mail {Some(mail)=>mail.manage(request),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarTest(cfg,password)=>match &self.cal {Some(cal)=>cal.test(cfg,password),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarSync=>match &self.cal {Some(cal)=>cal.sync_now(),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarMonth(month)=>if let Some(cal)=&self.cal {cal.view_month(month);},
                Cmd::CalendarForget=>{
                    if let Err(error)=daozai::calendar::forget_config(){self.app.say(&error);continue;}
                    if let Some(old)=self.app.forget_calendar(){daozai::calendar::secrets::delete(&old);}
                    if let Some(cal)=&self.cal {
                        let configs=self.app.calendar_configs();
                        cal.configure(configs.clone(),self.app.settings.calendar_auto_sync);
                        self.cal_sig=Some((configs,self.app.settings.calendar_auto_sync));
                    }
                },
                Cmd::Focus => ctx.send_viewport_cmd(egui::ViewportCommand::Focus),
            }
        }


        #[cfg(windows)] let autostart = self.autostart;
        #[cfg(not(windows))] let autostart = false;
        let settings_start=Instant::now();
        self.app.settings_ui(ctx, autostart);
        let settings_cost=settings_start.elapsed();
        #[cfg(windows)]
        if Self::sync_capture_exclusion(&mut self.app, self.native.as_mut()) {
            ctx.request_repaint();
        }
        self.app.mail_reader_ui(ctx);
        // 交互切換以幀起點為準，扣掉本幀已經花費的時間。
        #[cfg(windows)] let repaint_after=if self.hidden {Duration::from_secs(if eco {2} else {1})}
            else if interactive_transition {out.repaint_after.saturating_sub(self.frame_at.elapsed())}
            else {out.repaint_after};
        #[cfg(not(windows))] let repaint_after=out.repaint_after;
        schedule_repaint(ctx,repaint_after);
        // 只記慢幀：卡頓反饋時能直接看出是渲染慢還是輸入被吞（頁面/展開狀態一併記下）。
        let elapsed=frame_start.elapsed();
        if elapsed>=Duration::from_millis(60) {
            let (page,open)=self.app.debug_state();
            daozai::resources::append_log(&daozai::model::config_dir().join("diagnostics"),"frames",
                &format!("幀 {:.0} ms｜頁面 {}｜展開 {}｜前置 {:.0}｜島體 {:.0}（插件 {:.1}）｜窗口 {:.0}｜設定 {:.0}",
                    elapsed.as_secs_f64()*1000.0,page,open,pre_cost.as_secs_f64()*1000.0,draw_cost.as_secs_f64()*1000.0,
                    daozai::resources::PLUGIN_FRAME_US.load(std::sync::atomic::Ordering::Relaxed) as f64/1000.0,
                    native_cost.as_secs_f64()*1000.0,settings_cost.as_secs_f64()*1000.0));
        }
        // 設了 DAOZAI_FRAME_TRACE 時逐幀記下動畫幀：上一幀邏輯和邏輯之外（繪製、讀回、提交、等待）各佔多少。
        thread_local!{
            static PREVIOUS_FRAME:std::cell::Cell<Option<(Instant,Duration)>>=const{std::cell::Cell::new(None)};
            static PREVIOUS_PARTS:std::cell::Cell<[Duration;4]>=const{std::cell::Cell::new([Duration::ZERO;4])};
        }
        let parts=PREVIOUS_PARTS.replace([pre_cost,settings_cost,elapsed.saturating_sub(pre_cost+draw_cost+native_cost+settings_cost),update_start.elapsed().saturating_sub(elapsed)]);
        // 動畫幀會請求很快的下一幀；閒置和定時重新整理不計。
        let animating=out.repaint_after<=Duration::from_millis(34)
            || ctx.requested_repaint_last_pass() && std::env::var_os("DAOZAI_FRAME_TRACE").is_some();
        if let Some((start,logic))=PREVIOUS_FRAME.get().filter(|_|animating) {
            let interval=frame_start.duration_since(start);
            if std::env::var_os("DAOZAI_FRAME_TRACE").is_some() {
                let (page,open)=self.app.debug_state();
                daozai::resources::append_log(&daozai::model::config_dir().join("diagnostics"),"frames",
                    &format!("間隔 {:.0} ms｜頁面 {}｜展開 {}｜上幀邏輯 {:.1}（前置 {:.1}、設定窗口 {:.1}、其餘 {:.1}、材質與提醒 {:.1}）｜邏輯之外 {:.1}｜本幀島體 {:.1}（插件 {:.1}）｜窗口 {:.1}｜本幀前置：{}｜過渡 {} 交互起點 {} 相容 {}",
                        interval.as_secs_f64()*1000.0,page,open,logic.as_secs_f64()*1000.0,
                        parts[0].as_secs_f64()*1000.0,parts[1].as_secs_f64()*1000.0,parts[2].as_secs_f64()*1000.0,parts[3].as_secs_f64()*1000.0,
                        interval.saturating_sub(logic).as_secs_f64()*1000.0,draw_cost.as_secs_f64()*1000.0,
                        daozai::resources::PLUGIN_FRAME_US.load(std::sync::atomic::Ordering::Relaxed) as f64/1000.0,
                        native_cost.as_secs_f64()*1000.0,pre_parts,out.interactive_transition,
                        _frame.interactive_frame_start.is_some(),self.app.render_compat_running));
            }
        }
        PREVIOUS_FRAME.set(Some((frame_start,elapsed)));
    }
}

// ---------------- 額度線程對齊 ----------------

/// 額度線程只關心總開關和帳號身份；別名、置頂隻影響顯示，改了不重新查詢。
/// `enabled` 是生效的開關：AI 額度模塊開啟且額度設定裡打開。
fn quota_sig(enabled:bool,config:&daozai::quota::Config)->(bool,Vec<daozai::quota::Account>){
    (enabled,config.accounts.iter().cloned().map(|mut a|{a.alias.clear();a.pinned=false;a}).collect())
}

/// 與 `quota_sig(enabled,config)==*known` 等價，但每幀調用時不復制帳號。
fn quota_sig_matches(known:&(bool,Vec<daozai::quota::Account>),enabled:bool,config:&daozai::quota::Config)->bool{
    known.0==enabled && known.1.len()==config.accounts.len() && known.1.iter().zip(&config.accounts).all(|(known,current)|{
        // 不用 `..`：帳號新增字段時這裡會編譯失敗，提醒決定新字段是否需要重新查詢。
        let daozai::quota::Account{id,provider,alias:_,source,slot,enabled,pinned:_}=current;
        known.id==*id && known.provider==*provider && known.source==*source && known.slot==*slot && known.enabled==*enabled
    })
}

#[cfg(windows)]
fn messenger_foreground_sources(pending:&[app::Unread],changed:bool,poll_due:bool)->Vec<app::Messenger>{
    let mut sources=Vec::new();
    if changed || poll_due{
        for unread in pending{
            // 辦公窗口的前台事件可能早於最小化狀態的恢復，同一窗口恢復後無需再次換前台。
            if !changed && (unread.pid==0 || !app::Messenger::OFFICE.contains(&unread.source)){continue;}
            if !sources.contains(&unread.source){sources.push(unread.source);}
        }
    }
    sources
}

#[cfg(all(test,windows))]
mod messenger_foreground_tests {
    use super::*;
    use app::{Messenger,Unread};

    #[test]
    fn a_restored_office_window_gets_rechecked_without_another_foreground_event(){
        let pending=[
            Unread{source:Messenger::Feishu,pid:21,window:42},
            Unread::of(Messenger::DingTalk),
            Unread{source:Messenger::Wechat,pid:22,window:43},
        ];
        assert_eq!(messenger_foreground_sources(&pending,true,false),[Messenger::Feishu,Messenger::DingTalk,Messenger::Wechat]);
        assert!(messenger_foreground_sources(&pending,false,false).is_empty());
        assert_eq!(messenger_foreground_sources(&pending,false,true),[Messenger::Feishu]);
    }
}

#[cfg(test)]
mod quota_sig_tests {
    use super::*;
    use daozai::quota::{Account,Config};

    fn account(id:&str)->Account{
        Account{id:id.into(),provider:daozai::quota::Provider::Claude,alias:"工作".into(),source:"a.json".into(),slot:None,enabled:true,pinned:false}
    }

    #[test]
    fn matching_without_copy_agrees_with_the_copied_signature(){
        let mut config=Config::default();
        config.accounts=vec![account("a"),account("b")];
        let known=quota_sig(true,&config);
        assert!(quota_sig_matches(&known,true,&config));
        let mut display_only=config.clone();display_only.accounts[0].alias="改名".into();display_only.accounts[1].pinned=true;
        assert!(quota_sig_matches(&known,true,&display_only),"改別名、置頂不應重新查詢");
        assert_eq!(quota_sig(true,&display_only),known);
        let changes:[fn(&mut Config);6]=[
            |c|c.enabled=false,
            |c|c.accounts[1].enabled=false,
            |c|c.accounts[0].source="b.json".into(),
            |c|c.accounts[0].slot=Some("org".into()),
            |c|{c.accounts.pop();},
            |c|c.accounts.swap(0,1),
        ];
        for change in changes {
            let mut changed=config.clone();change(&mut changed);
            assert!(!quota_sig_matches(&known,changed.enabled,&changed));
            assert_ne!(quota_sig(changed.enabled,&changed),known,"兩種判斷必須一致");
        }
        assert!(!quota_sig_matches(&known,false,&config),"關閉 AI 額度模組後應停止查詢");
    }
}

// ---------------- 系統資訊 ----------------

fn schedule_repaint(ctx:&egui::Context,interval:Duration){
    // egui 會預減一幀；本程序自行調度重新整理，補回後才能保持實際的等待間隔。
    let predicted=ctx.input(|i|Duration::from_secs_f32(i.predicted_dt));
    ctx.request_repaint_after(interval.saturating_add(predicted));
}

#[cfg(test)]
mod repaint_tests {
    use super::*;

    fn scheduled_delay(interval:Duration,immediate:bool)->Duration{
        let ctx=egui::Context::default();
        let mut delay=Duration::ZERO;
        for frame in 0..4 {
            let output=ctx.run(egui::RawInput{time:Some(frame as f64),predicted_dt:1.0/60.0,..Default::default()},|ctx|{
                if immediate{ctx.request_repaint();}
                schedule_repaint(ctx,interval);
            });
            delay=output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        delay
    }

    #[test]
    fn background_repaint_keeps_the_requested_frame_interval(){
        for fps in [60.0,30.0,20.0,10.0,1.0] {
            let interval=Duration::from_secs_f64(1.0/fps);
            let actual=scheduled_delay(interval,false);
            assert!(actual.abs_diff(interval)<Duration::from_micros(1),"目標 {fps} 幀不應被提前喚醒：{actual:?}");
        }
    }

    #[test]
    fn interaction_and_service_events_still_repaint_immediately(){
        assert_eq!(scheduled_delay(Duration::from_secs(1),true),Duration::ZERO);
    }
}

#[cfg(windows)]
fn local_now() -> (String, String, String) {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    let wd = ["週日", "週一", "週二", "週三", "週四", "週五", "週六"];
    (
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond),
        format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
        format!("{}月{}日 {}", st.wMonth, st.wDay, wd[(st.wDayOfWeek as usize).min(6)]),
    )
}

#[cfg(not(windows))]
fn local_now() -> (String, String, String) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    (format!("{h:02}:{m:02}:{s:02}"), "1970-01-01".into(), "1月1日 週四".into())
}

#[cfg(windows)]
fn read_power() -> (Option<u8>, bool) {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut st = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut st) }.is_ok() {
        let pct = if st.BatteryLifePercent == 255 { None } else { Some(st.BatteryLifePercent) };
        (pct, st.ACLineStatus == 1)
    } else {
        (None, false)
    }
}

#[cfg(not(windows))]
fn read_power() -> (Option<u8>, bool) {
    (None, true)
}

#[cfg(windows)]
fn desktop_cursor() -> Option<(i32,i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x,p.y))
}

#[cfg(not(windows))]
fn desktop_cursor() -> Option<(i32,i32)> {
    None
}

#[cfg(windows)]
fn open_path(p: &std::path::Path)->Result<(),String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW,SHOpenWithDialog,SHELLEXECUTEINFOW,OPENASINFO,SEE_MASK_FLAG_NO_UI,OAIF_EXEC};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let mut wide: Vec<u16> = p.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut info=SHELLEXECUTEINFOW{cbSize:std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,fMask:SEE_MASK_FLAG_NO_UI,lpVerb:windows::core::w!("open"),lpFile:PCWSTR(wide.as_ptr()),nShow:SW_SHOWNORMAL.0,..Default::default()};
    open_path_result(p,unsafe{ShellExecuteExW(&mut info)},||unsafe{
        SHOpenWithDialog(None,&OPENASINFO{pcszFile:PCWSTR(wide.as_ptr()),oaifInFlags:OAIF_EXEC,..Default::default()})
    })
}

#[cfg(windows)]
fn open_path_result(p:&std::path::Path,result:windows::core::Result<()>,choose:impl FnOnce()->windows::core::Result<()>)->Result<(),String>{
    use windows::Win32::Foundation::{ERROR_CANCELLED,ERROR_NO_ASSOCIATION};
    let result=match result{
        Err(error) if error.code()==windows::core::HRESULT::from_win32(ERROR_NO_ASSOCIATION.0)&&p.is_file()=>choose(),
        other=>other,
    };
    match result{
        Err(error) if error.code()==windows::core::HRESULT::from_win32(ERROR_CANCELLED.0)=>Ok(()),
        other=>other.map_err(|_|"無法開啟，請檢查檔案位置和預設應用程式".into()),
    }
}

#[cfg(not(windows))]
fn open_path(_p: &std::path::Path)->Result<(),String> {Ok(())}

#[cfg(all(test,windows))]
mod open_path_tests {
    use super::*;
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED,ERROR_CANCELLED,ERROR_FILE_NOT_FOUND,ERROR_NO_ASSOCIATION};
    fn error(code:windows::Win32::Foundation::WIN32_ERROR)->windows::core::Error{windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code.0))}

    #[test]
    fn unassociated_files_offer_open_with_and_cancellation_is_normal(){
        let path=std::env::temp_dir().join(format!("鬼島 無關聯-{}.daozai-open-test",std::process::id()));
        std::fs::write(&path,b"fixture").unwrap();
        for cancel in [false,true]{
            let mut chosen=false;
            let result=open_path_result(&path,Err(error(ERROR_NO_ASSOCIATION)),||{chosen=true;if cancel{Err(error(ERROR_CANCELLED))}else{Ok(())}});
            std::fs::remove_file(&path).unwrap();
            assert!(chosen,"檔案沒有預設關聯時應提供系統開啟方式");
            assert_eq!(result,Ok(()),"使用者取消選擇不應顯示開啟失敗");
            if !cancel{std::fs::write(&path,b"fixture").unwrap();}
        }
    }

    #[test]
    fn default_apps_urls_and_other_errors_never_open_the_file_picker(){
        let file=std::env::temp_dir().join(format!("daozai-open-errors-{}",std::process::id()));
        std::fs::write(&file,b"fixture").unwrap();
        for result in [Ok(()),Err(error(ERROR_ACCESS_DENIED)),Err(error(ERROR_FILE_NOT_FOUND))]{
            let success=result.is_ok();
            let actual=open_path_result(&file,result,||panic!("已有預設程式或其他開啟錯誤不應彈出選擇器"));
            assert_eq!(actual.is_ok(),success);
        }
        assert!(open_path_result(&file,Err(error(ERROR_NO_ASSOCIATION)),||Err(error(ERROR_ACCESS_DENIED))).is_err(),"選擇器失敗應保留錯誤提示");
        std::fs::remove_file(file).unwrap();
        for (path,result,success) in [
            ("https://example.com",Ok(()),true),
            ("https://example.com",Err(error(ERROR_NO_ASSOCIATION)),false),
            ("missing.daozai-open-test",Err(error(ERROR_NO_ASSOCIATION)),false),
            ("missing.daozai-open-test",Err(error(ERROR_FILE_NOT_FOUND)),false),
            ("blocked.daozai-open-test",Err(error(ERROR_ACCESS_DENIED)),false),
        ]{
            let actual=open_path_result(std::path::Path::new(path),result,||panic!("非檔案關聯問題不能彈出開啟方式"));
            assert_eq!(actual.is_ok(),success);
        }
    }
}

fn main() -> std::process::ExitCode {
    #[cfg(any(feature="sdk-js",feature="sdk-wasm"))]
    if let Some(code)=daozai::sdk_spike::command(){return code;}
    diagnostics::install();
    // 收集診斷：在單實例檢查、創建窗口和初始化顯卡之前處理，鬼島啟動即崩潰、卡死時也能用。
    #[cfg(windows)]
    if daozai::diagnostics_tool::requested(std::env::args()) {
        return match daozai::diagnostics_tool::run(&daozai::model::config_dir()) {
            Ok(_) => std::process::ExitCode::SUCCESS,
            Err(error) => {diagnostics::report("診斷收集未完成。", &error); std::process::ExitCode::FAILURE}
        };
    }
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            diagnostics::report("鬼島啟動或執行失敗。", &error.to_string());
            std::process::ExitCode::FAILURE
        }
    }
}

// 性能複測使用獨立數據目錄，避開日常島仔的託盤和安裝資訊。
fn profiling_island()->bool {
    cfg!(feature="sdk-js") && std::env::var_os("DAOZAI_DATA_DIR").is_some() && std::env::args().any(|a|a=="--sdk-profile-island")
}

#[cfg(all(windows, feature = "sdk-material"))]
fn replace_material_window(fallback: bool) -> bool {
    let args: &[&str] = match (fallback, profiling_island()) {
        (true, true) => &[daozai::material::FALLBACK_ARG, "--sdk-profile-island"],
        (true, false) => &[daozai::material::FALLBACK_ARG],
        (false, true) => &["--sdk-profile-island"],
        (false, false) => &[],
    };
    diagnostics::spawn_replacement_with_args(args)
}

#[cfg(all(windows, feature = "sdk-material"))]
fn request_material_restart(app: &mut App, ctx: &egui::Context, fallback: bool) -> bool {
    if replace_material_window(fallback) {
        app.save_window_before_exit();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        true
    } else {
        app.say("無法重新啟動島仔，請從託盤退出後手動打開");
        ctx.request_repaint();
        false
    }
}

#[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
fn persist_material_failure(app: &mut App) {
    if let Err(error) = app.deactivate_material() {
        daozai::material::Runtime::report_failure(&format!("無法儲存材質停用狀態：{error}"));
    }
}

#[cfg(all(windows, feature = "sdk-material"))]
fn disable_material(app: &mut App, ctx: &egui::Context, error: String, _installed: bool) {
    daozai::material::Runtime::report_failure(&error);
    #[cfg(feature = "sdk-js")]
    if _installed {
        persist_material_failure(app);
    }
    if !request_material_restart(app, ctx, true) {
        app.alert("材質載入失敗", error, 0, false);
    }
}

fn run() -> eframe::Result<()> {
    // 自動重啟或「立即重啟」拉起的新進程：先等舊進程退出，再做單實例檢查。
    diagnostics::wait_for_previous_instance();
    // 單實例（與原版同名互斥體）
    #[cfg(windows)]
    if !profiling_island() && !daozai::tray::single_instance() {
        if !daozai::tray::activate_existing(std::env::args().any(|arg|arg=="--calendar")) {
            diagnostics::report("鬼島已在執行，但暫時無法開啟視窗。\n請稍後重試；若仍無法開啟，請在工作管理員的“詳細資訊”中結束 daozai.exe 後重試。", "已有例項可能正在啟動或已無響應。請稍後重試；若仍無法開啟，請在工作管理員的“詳細資訊”中結束 daozai.exe，再重新啟動。");
        }
        return Ok(());
    }
    #[cfg(windows)]
    if !profiling_island(){std::thread::spawn(daozai::record_install_size);}
    diagnostics::startup("初始化圖形窗口");
    let viewport = egui::ViewportBuilder::default()
        .with_title("鬼島").with_icon(daozai::theme::app_icon())
        .with_inner_size([app::CANVAS_W, app::WIN_H])
        .with_decorations(false)
        .with_transparent(true)
        .with_active(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_visible(false);
    let opts = eframe::NativeOptions { viewport, vsync: !cfg!(windows), ..Default::default() };
    graphics::run(opts,|opts|{
        let result=eframe::run_native("島仔",opts,Box::new(|cc|Ok(Box::new(Shell::new(cc)))));
        #[cfg(all(windows, feature = "sdk-material"))]
        if daozai::material::report_run_failure(&result) {
            #[cfg(feature = "sdk-js")]
            if !daozai::material::debug_requested() {
                use daozai::sdk_spike::LocalPlugins;
                let mut plugins = LocalPlugins::open(daozai::model::config_dir().join("local-plugins"));
                if let Err(error) = plugins.activate_material(None, false) {
                    daozai::material::Runtime::report_failure(&format!("無法儲存材質停用狀態：{error}"));
                }
            }
            if replace_material_window(true) { return Ok(()); }
        }
        result
    })
}
