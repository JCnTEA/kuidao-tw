//! 系統託盤、右鍵菜單與開機啟動。
//!
//! 託盤行為：
//! - `uID=1`，`uFlags=NIF_MESSAGE|NIF_ICON|NIF_TIP`，回調 `WM_APP+9`，提示 `鬼島`；
//! - 圖標取 exe 內 `RT_GROUP_ICON #1`，按 `SM_CXSMICON` 走 `LoadImageW`；
//! - 左鍵、右鍵都彈同一個菜單，沒有雙擊分支；
//! - 菜單固定中文，含設定入口，前三項每次打開現算勾選態；
//! - 彈菜單前 `SetForegroundWindow`，期間 `SetTimer(12, 16ms)`，收尾 `KillTimer` +
//!   `PostMessage(WM_NULL)` + `DestroyMenu`；
//! - `Exit` 先摘圖標再 `ExitProcess`；`TaskbarCreated` 廣播時重建圖標。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM, ERROR_ALREADY_EXISTS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE,
};
use windows::Win32::System::Threading::{CreateMutexW, ExitProcess};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIF_INFO, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// 原版的託盤回調訊息。
pub const WM_TRAY: u32 = WM_APP + 9;
/// 僅構建並匯出當前菜單狀態，不彈出菜單（自動化取證用）。
pub const WM_TRAY_DUMP: u32 = WM_APP + 2;
/// 在螢幕座標 (wparam, lparam) 彈出菜單（隱藏桌面取證用）。
pub const WM_TRAY_MENU: u32 = WM_APP + 3;

const TRAY_UID: u32 = 1;
const CMD_EXIT: u32 = 1;
const CMD_START: u32 = 2;
const CMD_MASCOT: u32 = 3;
const CMD_ABOUT: u32 = 4;
const CMD_MINIMAL: u32 = 5;
const CMD_SETTINGS:u32=6;
const TIMER_MENU: usize = 12;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// 正式版的登入排程名稱（沿用舊名，讓已裝的機器不用重勾）。
const TASK_NAME: &str = "KuidaoLogon";
/// 開發版自己的登入排程：跟正式版分開，兩邊互相重裝都不會蓋掉對方。
const DEV_TASK_NAME: &str = "KuidaoDevLogon";

/// 目前這支程式屬於哪一軌。開發版另外用自己的排程與登錄值，
/// 否則正式版一重裝就會把開發版的開機啟動改寫成啟動器，勾選看起來就像被取消了。
fn is_dev_channel() -> bool {
    crate::app::App::is_dev_channel()
        || std::env::current_exe().ok().is_some_and(|exe| {
            exe.file_name().is_some_and(|name| name.to_string_lossy().contains("開發版"))
                || exe.parent().is_some_and(|dir| dir.join("dev-version.txt").is_file())
        })
}

fn task_name() -> &'static str {
    if is_dev_channel() { DEV_TASK_NAME } else { TASK_NAME }
}

/// 其他軌的排程名稱：只讀不刪，避免把另一套的設定弄掉。
fn other_task_names() -> [&'static str; 1] {
    if is_dev_channel() { [TASK_NAME] } else { [DEV_TASK_NAME] }
}

fn run_value() -> &'static str { "Kuidao" }

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn dev_run_value() -> &'static str { "KuidaoDev" }

fn current_run_value() -> &'static str {
    if is_dev_channel() { dev_run_value() } else { run_value() }
}
const MUTEX_NAME: PCWSTR = w!("Local\\Kuidao.SingleInstance");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub pet: bool,
    pub minimal: bool,
    pub autostart: bool,
}

/// 菜單固定中文：啟動 / 吉祥物 / 極簡 / —— / 設定 / 關於 / 退出。
fn labels() -> [&'static str; 6] {
    ["開機啟動", "吉祥物", "極簡劉海", "關於鬼島", "退出", "設定…"]
}

struct Ctx {
    tx: Sender<Event>,
    state: Arc<Mutex<State>>,
    taskbar_msg: u32,
    hicon: HICON,
    before_exit: Box<dyn Fn() + Send>,
    added: AtomicBool,
    adds: AtomicU32,
}

impl Ctx {
    fn state(&self) -> State {
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    TogglePet,
    OpenSettings,
    OpenCalendar,
    ToggleMinimal,
    ToggleAutostart,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn fill_tip(dst: &mut [u16], s: &str) {
    let src = wide(s);
    let n = (dst.len() - 1).min(src.len());
    dst[..n].copy_from_slice(&src[..n]);
    dst[n] = 0;
}

/// exe 裡編入的 `RT_GROUP_ICON #1`，按系統小圖標尺寸取最合適的一幀。
fn load_resource_icon() -> Option<HICON> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let cx = GetSystemMetrics(SM_CXSMICON);
        let handle = LoadImageW(module, PCWSTR(1 as *const u16), IMAGE_ICON, cx, cx, LR_DEFAULTCOLOR).ok()?;
        (!handle.is_invalid()).then_some(HICON(handle.0))
    }
}

/// 圖標取不到時，直接解析內嵌的鬼島 ICO。
fn load_embedded_icon() -> Option<HICON> {
    let ico: &[u8] = include_bytes!("../assets/kuidao.ico");
    if ico.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut best: Option<(i32, u32, u32)> = None;
    for i in 0..count {
        let at = 6 + i * 16;
        if at + 16 > ico.len() {
            break;
        }
        let entry = &ico[at..at + 16];
        let w = if entry[0] == 0 { 256 } else { entry[0] as i32 };
        let bytes = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let off = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
        if off as usize + bytes as usize > ico.len() {
            continue;
        }
        let score = (w - 32).abs();
        if best.is_none_or(|(s, _, _)| score < s) {
            best = Some((score, bytes, off));
        }
    }
    let (_, bytes, off) = best?;
    let data = &ico[off as usize..(off + bytes) as usize];
    unsafe { CreateIconFromResourceEx(data, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR).ok() }
}

fn load_icon() -> Option<HICON> {
    load_resource_icon().or_else(load_embedded_icon)
}

fn add_icon(hwnd: HWND, hicon: HICON) -> bool {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: hicon,
        ..Default::default()
    };
    fill_tip(&mut nid.szTip, "鬼島");
    unsafe {
        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            // explorer 裡已有同名殘留時，用 MODIFY 頂掉
            return Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool();
        }
        true
    }
}

fn remove_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn popup_menu(state: State) -> windows::core::Result<HMENU> {
    let text = labels();
    let wide: Vec<Vec<u16>> = text.iter().map(|s| wide(s)).collect();
    unsafe {
        let menu = CreatePopupMenu()?;
        let append = |flags: MENU_ITEM_FLAGS, id: u32, label: PCWSTR| {
            let _ = AppendMenuW(menu, flags, id as usize, label);
        };
        let check = |on: bool| {
            if on {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            }
        };
        append(check(state.autostart), CMD_START, PCWSTR(wide[0].as_ptr()));
        append(check(state.pet), CMD_MASCOT, PCWSTR(wide[1].as_ptr()));
        append(check(state.minimal), CMD_MINIMAL, PCWSTR(wide[2].as_ptr()));
        append(MF_SEPARATOR, 0, PCWSTR::null());
        append(MF_STRING, CMD_SETTINGS, PCWSTR(wide[5].as_ptr()));
        append(MF_STRING, CMD_ABOUT, PCWSTR(wide[3].as_ptr()));
        append(MF_STRING, CMD_EXIT, PCWSTR(wide[4].as_ptr()));
        Ok(menu)
    }
}

fn menu_items(menu: HMENU) -> Vec<(String, bool, bool)> {
    unsafe {
        let count = GetMenuItemCount(menu);
        (0..count)
            .map(|i| {
                let mut buf = [0u16; 128];
                let flags = GetMenuState(menu, i as u32, MF_BYPOSITION);
                let sep = flags & MF_SEPARATOR.0 != 0;
                let len = if sep {
                    0
                } else {
                    GetMenuStringW(menu, i as u32, Some(&mut buf), MF_BYPOSITION)
                };
                let text = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
                (text, flags & MF_CHECKED.0 != 0, sep)
            })
            .collect()
    }
}

fn about() {
    let text = wide(&format!(
        "鬼島 {}\n\nWindows 桌面靈動島小助手\n退出請右鍵系統匣圖示，選擇「退出」。",
        crate::APP_VERSION
    ));
    let title = wide("關於鬼島");
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

fn dump_menu(hwnd: HWND, ctx: &Ctx, menu: HMENU) {
    if let Ok(path) = std::env::var("KUIDAO_TRAY_DUMP") {
        let state = ctx.state();
        let mut body = String::new();
        body.push_str(&format!("hwnd=0x{:X}\n", hwnd.0 as usize));
        body.push_str(&format!("icon_added={}\n", ctx.added.load(Ordering::Relaxed)));
        body.push_str(&format!("icon_adds={}\n", ctx.adds.load(Ordering::Relaxed)));
        body.push_str(&format!("autostart={}\n", state.autostart));
        body.push_str(&format!("pet={}\nminimal={}\n", state.pet, state.minimal));
        for (i, (text, checked, sep)) in menu_items(menu).into_iter().enumerate() {
            if sep {
                body.push_str(&format!("item{}=(separator)\n", i + 1));
            } else {
                body.push_str(&format!("item{}={}|checked={}\n", i + 1, text, u8::from(checked)));
            }
        }
        let _ = std::fs::write(path, body);
    }
}

fn show_menu_at(hwnd: HWND, ctx: &Ctx, x: i32, y: i32) {
    let Ok(menu) = popup_menu(ctx.state()) else { return };
    dump_menu(hwnd, ctx, menu);
    unsafe {
        // 不先給前台，菜單會因為焦點切換立刻消失
        let _ = SetForegroundWindow(hwnd);
        let _ = SetTimer(hwnd, TIMER_MENU, 16, None);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            x,
            y,
            0,
            hwnd,
            None,
        )
        .0 as u32;
        let _ = KillTimer(hwnd, TIMER_MENU);
        // 收尾：讓菜單徹底消失
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match cmd {
            CMD_START => {
                let _ = ctx.tx.send(Event::ToggleAutostart);
            }
            CMD_MASCOT => {
                let _ = ctx.tx.send(Event::TogglePet);
            }
            CMD_MINIMAL => {
                let _ = ctx.tx.send(Event::ToggleMinimal);
            }
            CMD_SETTINGS => {let _=ctx.tx.send(Event::OpenSettings);}
            CMD_ABOUT => about(),
            CMD_EXIT => {
                (ctx.before_exit)();
                remove_icon(hwnd);
                ExitProcess(0);
            }
            _ => {}
        }
    }
}

fn show_menu(hwnd: HWND, ctx: &Ctx) {
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        show_menu_at(hwnd, ctx, p.x, p.y);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ctx_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ctx;
    if ctx_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let ctx = &*ctx_ptr;
    if msg == WM_TRAY {
        let mouse = (lp.0 as u32) & 0xffff;
        // 原版左右鍵同一個分支，沒有雙擊行為
        if matches!(mouse, WM_LBUTTONUP | WM_RBUTTONUP) {
            show_menu(hwnd, ctx);
        }
        return LRESULT(0);
    }
    if msg == WM_APP+4 {return LRESULT(ctx.tx.send(Event::OpenSettings).is_ok() as isize);}
    if msg == WM_APP+5 {return LRESULT(ctx.tx.send(Event::OpenCalendar).is_ok() as isize);}
    if msg == WM_TRAY_DUMP {
        if let Ok(menu) = popup_menu(ctx.state()) {
            dump_menu(hwnd, ctx, menu);
            unsafe {
                let _ = DestroyMenu(menu);
            }
        }
        return LRESULT(0);
    }
    if msg == WM_TRAY_MENU {
        show_menu_at(hwnd, ctx, wp.0 as i32, lp.0 as i32);
        return LRESULT(0);
    }
    if ctx.taskbar_msg != 0 && msg == ctx.taskbar_msg {
        let added = add_icon(hwnd, ctx.hicon);
        ctx.added.store(added, Ordering::Relaxed);
        ctx.adds.fetch_add(1, Ordering::Relaxed);
        return LRESULT(0);
    }
    match msg {
        WM_CLOSE => {
            remove_icon(hwnd);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub struct Tray {
    hwnd: HWND,
    events: Receiver<Event>,
    state: Arc<Mutex<State>>,
    _thread: JoinHandle<()>,
}

impl Tray {
    /// 與託盤菜單「退出」相同：先摘圖標再結束進程（用於「立即重啟」）。
    pub fn exit_process(&self) -> ! {
        unsafe { remove_icon(self.hwnd); ExitProcess(0); }
    }
}

impl Tray {
    pub fn start(state: State) -> Option<Self> {Self::start_with_exit(state,||{})}

    pub(crate) fn start_with_exit(state: State,before_exit:impl Fn()+Send+'static) -> Option<Self> {
        let shared = Arc::new(Mutex::new(state));
        let (event_tx, event_rx) = channel();
        let (ready_tx, ready_rx) = channel();
        let thread_state = shared.clone();
        let thread = std::thread::Builder::new()
            .name("daozai-tray".into())
            .spawn(move || unsafe {
                let Ok(module) = GetModuleHandleW(None) else {
                    let _ = ready_tx.send(Err("GetModuleHandleW 失敗".to_string()));
                    return;
                };
                let hinst = HINSTANCE(module.0);
                let class = w!("KuidaoTray");
                let wc = WNDCLASSW {
                    style: WNDCLASS_STYLES(0),
                    lpfnWndProc: Some(wndproc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: HICON::default(),
                    hCursor: HCURSOR::default(),
                    hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH::default(),
                    lpszMenuName: PCWSTR::null(),
                    lpszClassName: class,
                };
                let _ = RegisterClassW(&wc);
                let hwnd = match CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class,
                    w!("鬼島系統匣"),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    hinst,
                    None,
                ) {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("建立系統匣視窗失敗：{e}")));
                        return;
                    }
                };
                let Some(hicon) = load_icon() else {
                    let _ = ready_tx.send(Err("讀取系統匣圖示失敗".to_string()));
                    return;
                };
                let ctx = Box::new(Ctx {
                    before_exit:Box::new(before_exit),
                    tx: event_tx,
                    state: thread_state,
                    taskbar_msg: RegisterWindowMessageW(w!("TaskbarCreated")),
                    hicon,
                    added: AtomicBool::new(false),
                    adds: AtomicU32::new(0),
                });
                let ctx_ptr = Box::into_raw(ctx);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize);
                let added = add_icon(hwnd, hicon);
                (*ctx_ptr).added.store(added, Ordering::Relaxed);
                (*ctx_ptr).adds.store(1, Ordering::Relaxed);
                let _ = ready_tx.send(Ok((hwnd.0 as isize, added)));

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                remove_icon(hwnd);
                let _ = DestroyIcon(hicon);
                drop(Box::from_raw(ctx_ptr));
            });
        let thread = match thread {
            Ok(t) => t,
            Err(_) => return None,
        };
        let (hwnd, _added) = match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => {
                eprintln!("tray: {e}");
                return None;
            }
            Err(_) => {
                eprintln!("tray: 啟動超時");
                return None;
            }
        };
        Some(Self { hwnd: HWND(hwnd as *mut _), events: event_rx, state: shared, _thread: thread })
    }

    #[allow(dead_code)]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn notify(&self,title:&str,body:&str,sound:bool) {
        let mut nid=NOTIFYICONDATAW {cbSize:std::mem::size_of::<NOTIFYICONDATAW>() as u32,hWnd:self.hwnd,uID:TRAY_UID,uFlags:NIF_INFO,dwInfoFlags:NIIF_INFO,..Default::default()};
        fill_tip(&mut nid.szInfoTitle,title);fill_tip(&mut nid.szInfo,body);
        // NIIF_NOSOUND，預設安靜提醒。
        if !sound {nid.dwInfoFlags.0|=0x10;}
        unsafe{let _=Shell_NotifyIconW(NIM_MODIFY,&nid);}
    }
    pub fn sync(&self, state: State) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if *guard != state {
            *guard = state;
        }
    }

    pub fn poll(&self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(e) = self.events.try_recv() {
            out.push(e);
        }
        out
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// 健康提醒獨立播放，託盤氣泡被 Windows 隱藏時也能聽到。
pub fn play_health_sound() {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_NOSTOP};
    // 異步播放期間 Windows 仍會讀取這段內嵌的 WAV。
    let wav = include_bytes!("../assets/health-reminder.wav");
    unsafe { let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_NOSTOP); }
}

/// 計時器到點：三音上行的短鈴聲，和平常的通知音區分開。
pub fn play_timer_sound() {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_NOSTOP};
    let wav = include_bytes!("../assets/timer-chime.wav");
    unsafe { let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_NOSTOP); }
}

/// 單實例：已有鬼島實例時返回 false。
pub fn single_instance() -> bool {
    unsafe {
        match CreateMutexW(None, false, MUTEX_NAME) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    false
                } else {
                    // HANDLE 沒有 Drop，故意不 CloseHandle：進程存活期間一直持有互斥體
                    let _ = handle;
                    true
                }
            }
            Err(_) => true,
        }
    }
}

fn read_value_bytes(key_path: PCWSTR, name: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key_path, 0, KEY_QUERY_VALUE, &mut key).0 != 0 {
            return None;
        }
        let mut size = 0u32;
        let rc = RegQueryValueExW(key, PCWSTR::from_raw(wide(name).as_ptr()), None, None, None, Some(&mut size));
        if rc.0 != 0 || size == 0 {
            let _ = RegCloseKey(key);
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        let rc = RegQueryValueExW(key, PCWSTR::from_raw(wide(name).as_ptr()), None, None,
            Some(bytes.as_mut_ptr()), Some(&mut size));
        let _ = RegCloseKey(key);
        (rc.0 == 0).then(|| bytes)
    }
}

fn read_run_value(name: &str) -> Option<String> {
    let bytes = read_value_bytes(RUN_KEY, name)?;
    let utf16: Vec<u16> = bytes.chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&utf16).trim().to_string()).filter(|text| !text.is_empty())
}

fn command_path(command: &str) -> std::path::PathBuf {
    let text = command.trim();
    let path = text.strip_prefix('"')
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| text.split_whitespace().next().unwrap_or_default());
    std::path::PathBuf::from(path)
}

fn points_to_current(command: &str) -> bool {
    let Some(current) = std::env::current_exe().ok() else { return false; };
    let path = command_path(command);
    path.is_file() && std::fs::canonicalize(&path).ok() == std::fs::canonicalize(&current).ok()
}

fn decode_schtasks(bytes: &[u8]) -> String {
    // schtasks 在部分 Windows 版本以 UTF-16LE 輸出 XML；一般錯誤訊息則是 UTF-8。
    if bytes.iter().any(|byte| *byte == 0) {
        let units: Vec<u16> = bytes.chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn run_schtasks(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("無法執行工作排程器：{error}"))?;
    let stdout = decode_schtasks(&output.stdout);
    if output.status.success() {
        return Ok(stdout);
    }
    let stderr = decode_schtasks(&output.stderr);
    let message = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
    Err(format!("工作排程器失敗：{message}"))
}

fn xml_value<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim())
}

fn xml_unescape(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn task_xml(name: &str) -> Option<String> {
    run_schtasks(&["/Query", "/TN", name, "/XML"]).ok()
}

/// 排程指到的程式是不是「這支」；路徑被系統轉成短檔名或大小寫不同時，退回比檔名。
fn same_program(command: &str, current: &std::path::Path) -> bool {
    let path = command_path(&xml_unescape(command));
    if !path.is_file() {
        return false;
    }
    if std::fs::canonicalize(&path).ok() == std::fs::canonicalize(current).ok() {
        return true;
    }
    match (path.file_name(), current.file_name()) {
        (Some(a), Some(b)) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

/// 排程是不是正常可用（指到本程式、啟用中）。
fn task_matches(xml: &str, current: &std::path::Path) -> bool {
    let Some(command) = xml_value(xml, "Command") else { return false; };
    if !same_program(command, current) {
        return false;
    }
    !xml_value(xml, "Enabled").is_some_and(|value| value.eq_ignore_ascii_case("false"))
}

/// 排程目前指到的程式路徑；排程不存在或讀不到時是 `None`。
fn task_command_path(xml: &str) -> Option<std::path::PathBuf> {
    xml_value(xml, "Command").map(|command| command_path(&xml_unescape(command)))
}

fn delete_task(name: &str) {
    let _ = run_schtasks(&["/Delete", "/TN", name, "/F"]);
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn task_document(current: &std::path::Path) -> String {
    let command = xml_escape(&current.display().to_string());
    let directory = xml_escape(&current.parent().map(|path| path.display().to_string()).unwrap_or_default());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
         <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
         <RegistrationInfo><Description>鬼島 Kuidao 登入啟動</Description></RegistrationInfo>\r\n\
         <Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers>\r\n\
         <Principals><Principal id=\"Author\"><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>\r\n\
         <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowHardTerminate>true</AllowHardTerminate><StartWhenAvailable>true</StartWhenAvailable><RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable><AllowStartOnDemand>true</AllowStartOnDemand><Enabled>true</Enabled><Hidden>false</Hidden><RunOnlyIfIdle>false</RunOnlyIfIdle><WakeToRun>false</WakeToRun><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>7</Priority></Settings>\r\n\
         <Actions Context=\"Author\"><Exec><Command>{command}</Command><WorkingDirectory>{directory}</WorkingDirectory></Exec></Actions>\r\n\
         </Task>\r\n"
    )
}

fn create_task() -> Result<(), String> {
    let current = std::env::current_exe().map_err(|error| format!("找不到目前程式路徑：{error}"))?;
    let task_file = std::env::temp_dir().join(format!("kuidao-logon-{}.xml", std::process::id()));
    let xml = task_document(&current);
    let mut bytes = vec![0xFF, 0xFE];
    for unit in xml.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&task_file, bytes).map_err(|error| format!("無法寫入登入排程：{error}"))?;
    let task_path = task_file.to_string_lossy().into_owned();
    let result = run_schtasks(&["/Create", "/TN", task_name(), "/XML", task_path.as_str(), "/F"]);
    let _ = std::fs::remove_file(&task_file);
    result.map(|_| ())
}

fn delete_run_value(name: &str) {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut key).0 == 0 {
            let _ = RegDeleteValueW(key, PCWSTR::from_raw(wide(name).as_ptr()));
            let _ = RegCloseKey(key);
        }
    }
}

/// 舊版只寫 HKCU\Run（或舊開發版把排程存在正式版的名字下）；
/// 只要它還指到這支程式，就接手轉成自己這一軌的排程。
fn adopt_legacy(current: &std::path::Path) -> bool {
    for name in [current_run_value(), run_value(), dev_run_value()] {
        if let Some(value) = read_run_value(name) {
            if points_to_current(&value) && create_task().is_ok() {
                delete_run_value(name);
                return true;
            }
        }
    }
    // 舊開發版註冊在正式版的名字下；接手後把舊的刪掉，避免登入時開兩次。
    for name in other_task_names() {
        if task_xml(name).is_some_and(|xml| task_matches(&xml, current)) && create_task().is_ok() {
            delete_task(name);
            return true;
        }
    }
    false
}

pub fn autostart_enabled() -> bool {
    let Ok(current) = std::env::current_exe() else { return false; };
    let Some(xml) = task_xml(task_name()) else { return adopt_legacy(&current); };
    if task_matches(&xml, &current) {
        return true;
    }
    // 排程指到舊路徑或不是這支程式：重寫成這支程式，保留使用者的勾選。
    // 以前這裡是直接刪掉，重裝後排程一旦對不上，勾選就像被自動取消。
    create_task().is_ok() && task_xml(task_name()).is_some_and(|xml| task_matches(&xml, &current))
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    if on {
        create_task()?;
    } else {
        // 只關自己這一軌，不去刪另一軌的排程。
        delete_task(task_name());
    }
    // 不論開或關，都清掉舊版的 HKCU\Run，避免兩套啟動方式同時存在。
    delete_run_value(current_run_value());
    delete_run_value(run_value());
    Ok(())
}

/// 啟動時把使用者的勾選意圖落實一次：勾著就確保排程在（路徑被換掉也能修回來），
/// 取消就確保不在。回傳實際狀態。
pub fn ensure_autostart(wanted: bool) -> bool {
    if wanted {
        if autostart_enabled() {
            return true;
        }
        return create_task().is_ok() && autostart_enabled();
    }
    if let Ok(current) = std::env::current_exe() {
        if task_xml(task_name()).is_some_and(|xml| task_matches(&xml, &current)) {
            delete_task(task_name());
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_launch_requests_settings_or_calendar() {
        let tray=Tray::start(State::default()).expect("系統匣應能啟動");
        for (calendar,expected) in [(false,Event::OpenSettings),(true,Event::OpenCalendar)] {
            assert!(request_existing_window(tray.hwnd(),calendar));
            assert_eq!(tray.events.recv_timeout(Duration::from_secs(2)).unwrap(),expected);
        }
        assert!(!request_existing_window(HWND::default(),false));
    }

    #[test]
    fn menu_order_checks_and_separator() {
        for (state, want) in [
            (State { pet: false, minimal: false, autostart: false }, [false, false, false]),
            (State { pet: true, minimal: false, autostart: true }, [true, true, false]),
            (State { pet: false, minimal: true, autostart: false }, [false, false, true]),
        ] {
            let menu = popup_menu(state).expect("建立選單");
            let items = menu_items(menu);
            assert_eq!(items.len(), 7, "6 項 + 1 分隔線");
            assert!(items[3].2, "第 4 項是分隔線");
            let texts: Vec<_> = items.iter().filter(|i| !i.2).map(|i| i.0.as_str()).collect();
            assert_eq!(texts, ["開機啟動", "吉祥物", "極簡劉海", "設定…", "關於鬼島", "退出"]);
            assert_eq!([items[0].1, items[1].1, items[2].1], want, "勾選態應與狀態一致");
            unsafe {
                let _ = DestroyMenu(menu);
            }
        }
    }

    #[test]
    fn autostart_command_parsing_and_legacy_dev_detection() {
        assert_eq!(command_path("\"C:\\Program Files\\Kuidao\\kuidao.exe\" --settings"),
            std::path::PathBuf::from(r"C:\Program Files\Kuidao\kuidao.exe"));
        assert_eq!(command_path("C:\\Kuidao\\kuidao.exe --settings"),
            std::path::PathBuf::from(r"C:\Kuidao\kuidao.exe"));
        assert_eq!(run_value(), "Kuidao");
    }

    #[test]
    fn task_xml_matches_current_exe_without_caring_about_run_level() {
        let current = std::env::current_exe().expect("目前測試程式");
        let xml = format!(
            "<Task><Settings><Enabled>true</Enabled></Settings>\
             <Principals><Principal><RunLevel>HighestAvailable</RunLevel></Principal></Principals>\
             <Actions><Exec><Command>{}</Command></Exec></Actions></Task>",
            current.display()
        );
        assert!(task_matches(&xml, &current));
        // 權限等級不再當成「沒勾」的理由：以前只要 RunLevel 不是最高權限就判成未啟用，
        // 排程被系統改寫一格，勾選就自己跳掉。現在只看指到哪支程式、有沒有停用。
        let limited = xml.replace("HighestAvailable", "LeastPrivilege");
        assert!(task_matches(&limited, &current), "權限等級不同仍算已啟用");
        let disabled = xml.replace("<Enabled>true</Enabled>", "<Enabled>false</Enabled>");
        assert!(!task_matches(&disabled, &current), "排程被停用不應視為已啟用");
        let other = xml.replace(&current.display().to_string(), r"C:\Windows\notepad.exe");
        assert!(!task_matches(&other, &current), "排程指向別支程式要重寫");
    }

    #[test]
    fn dev_and_stable_channels_use_separate_tasks() {
        // 兩軌排程名稱一定不同，否則正式版重裝會把開發版的開機啟動改寫掉。
        assert_ne!(TASK_NAME, DEV_TASK_NAME);
        assert!([TASK_NAME, DEV_TASK_NAME].contains(&task_name()));
    }

    #[test]
    fn task_xml_values_are_unescaped() {
        let xml = "<Command>C:\\A&amp;B\\kuidao.exe</Command>";
        assert_eq!(xml_value(xml, "Command"), Some("C:\\A&amp;B\\kuidao.exe"));
        assert_eq!(xml_unescape(xml_value(xml, "Command").unwrap()), r"C:\A&B\kuidao.exe");
    }

    #[test]
    fn labels_are_fixed_chinese() {
        assert_eq!(labels(), ["開機啟動", "吉祥物", "極簡劉海", "關於鬼島", "退出", "設定…"]);
    }

    #[test]
    fn icon_resource_is_embedded() {
        // 託盤圖標必須來自 exe 資源 #1（rc.exe 編入），不是臨時畫的
        assert!(load_resource_icon().is_some(), "RT_GROUP_ICON #1 取不到");
    }

    #[test]
    fn embedded_icon_still_parsable_as_fallback() {
        let ico: &[u8] = include_bytes!("../assets/kuidao.ico");
        assert_eq!(&ico[..4], &[0, 0, 1, 0]);
        assert!(load_embedded_icon().is_some());
    }

    #[test]
    fn menu_ids_match_original() {
        assert_eq!(
            [CMD_EXIT, CMD_START, CMD_MASCOT, CMD_ABOUT, CMD_MINIMAL],
            [1, 2, 3, 4, 5]
        );
    }
}

/// 重複啟動時請求現有實例打開窗口，限制等待時間以免跟隨掛起。
fn request_existing_window(hwnd:HWND,calendar:bool)->bool {unsafe{
    if hwnd.0.is_null(){return false;}
    let mut reply=0usize;
    SendMessageTimeoutW(hwnd,if calendar{WM_APP+5}else{WM_APP+4},WPARAM(0),LPARAM(0),
        SMTO_ABORTIFHUNG|SMTO_ERRORONEXIT,1500,Some(&mut reply)).0!=0 && reply==1
}}

pub fn activate_existing(calendar:bool)->bool {unsafe{
    let Ok(tray)=FindWindowW(w!("KuidaoTray"),PCWSTR::null()) else{return false;};
    let Ok(window)=FindWindowW(PCWSTR::null(),w!("鬼島")) else{return false;};
    let(mut tray_pid,mut window_pid)=(0,0);
    GetWindowThreadProcessId(tray,Some(&mut tray_pid));
    GetWindowThreadProcessId(window,Some(&mut window_pid));
    if tray_pid==0 || tray_pid!=window_pid{return false;}
    // 託盤有獨立線程，能接收訊息不代表界面線程仍可響應。
    if SendMessageTimeoutW(window,WM_NULL,WPARAM(0),LPARAM(0),
        SMTO_ABORTIFHUNG|SMTO_ERRORONEXIT,1500,None).0==0{return false;}
    // 使用者再次啟動時，把新進程的前台激活權限交給現有實例，無需模擬按鍵。
    let _=AllowSetForegroundWindow(tray_pid);
    request_existing_window(tray,calendar)
}}
