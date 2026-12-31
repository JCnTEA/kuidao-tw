#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(unused_must_use)]
//! 極小安裝啟動器：安裝包本體不含主程式。
//!
//! 第一次開啟時查詢 GitHub 最新 Release，下載發佈 zip、驗證 SHA-256、
//! 解壓到安裝目錄後啟動主程式（正式版 `kuidao.exe`／開發版 `鬼島 Kuidao 開發版.exe`）。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const REPOSITORY: &str = "https://github.com/JCnTEA/kuidao-tw";
const API: &str = "https://api.github.com/repos/JCnTEA/kuidao-tw/releases/latest";
/// 開發版走另一條發布線：最新一個帶 `-tw-dev` 的 prerelease，每次啟動都比版本、自動換新版。
const API_DEV: &str = "https://api.github.com/repos/JCnTEA/kuidao-tw/releases?per_page=20";
const APP_EXE: &str = "kuidao.exe";
/// 同一份啟動器原始碼，靠建置時的 `KUIDAO_BOOTSTRAP_CHANNEL=dev` 切成開發版啟動器。
fn is_dev() -> bool {
    option_env!("KUIDAO_BOOTSTRAP_CHANNEL") == Some("dev")
}
/// 開發版主程式在發佈包裡的檔名（中文名，跟正式版的 kuidao.exe 分開）。
const APP_EXE_DEV: &str = "鬼島 Kuidao 開發版.exe";

fn app_name() -> &'static str {
    if is_dev() {
        APP_EXE_DEV
    } else {
        APP_EXE
    }
}

fn channel_title() -> &'static str {
    if is_dev() {
        "鬼島 · 開發版"
    } else {
        "鬼島 · 首次啟動"
    }
}

/// 啟動器每天凌晨檢查更新的工作名稱；開發版與正式版各自獨立。
fn midnight_task_name() -> &'static str {
    if is_dev() {
        "KuidaoDevMidnightUpdate"
    } else {
        "KuidaoMidnightUpdate"
    }
}

fn version(value: &str) -> Option<[u64; 4]> {
    let mut parts = value.strip_prefix('v').unwrap_or(value).split('.');
    let mut numbers = [0; 4];
    let mut count = 0;
    for number in &mut numbers {
        let Some(part) = parts.next() else { break };
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        *number = digits.parse().ok()?;
        count += 1;
    }
    (count >= 3 && parts.next().is_none()).then_some(numbers)
}

/// 只差一個修訂號時不自動重啟；超過一個或跨次版本／主版本才強制更新。
/// 開發版之間一次只前進一個修訂號（0.8.5.23 → 0.8.5.24），這種情況仍然留給使用者按。
fn requires_forced_update(current: [u64; 4], latest: [u64; 4]) -> bool {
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

fn local_version(install_dir: &Path) -> Option<String> {
    ["dev-version.txt", "installed-version.txt"]
        .iter()
        .filter(|name| is_dev() || **name == "installed-version.txt")
        .find_map(|name| {
            std::fs::read_to_string(install_dir.join(name))
                .ok()
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
        })
}

fn release_is_newer(install_dir: &Path, release: &Release) -> bool {
    let Some(local) = local_version(install_dir).and_then(|value| version(&value)) else {
        return true;
    };
    version(&release.version).is_some_and(|latest| latest > local)
}

static PERCENT: AtomicU32 = AtomicU32::new(0);
static QUIT: AtomicBool = AtomicBool::new(false);
static STATUS: Mutex<String> = Mutex::new(String::new());
static DETAIL: Mutex<String> = Mutex::new(String::new());
static TARGET: Mutex<String> = Mutex::new(String::new());
static FAILED: AtomicBool = AtomicBool::new(false);

fn set_target(version: &str) {
    if let Ok(mut text) = TARGET.lock() {
        *text = version.to_owned();
    }
}

fn set_status(status: impl Into<String>, detail: impl Into<String>, percent: u32) {
    if let Ok(mut text) = STATUS.lock() {
        *text = status.into();
    }
    if let Ok(mut text) = DETAIL.lock() {
        *text = detail.into();
    }
    PERCENT.store(percent.min(100), Ordering::Relaxed);
    repaint();
}

#[cfg(windows)]
mod gui {
    use super::{channel_title, is_dev, DETAIL, FAILED, PERCENT, QUIT, STATUS, TARGET};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
        FillRect, RoundRect, SetBkMode, SetTextColor, UpdateWindow, DRAW_TEXT_FORMAT, HDC,
        PAINTSTRUCT, PS_SOLID, TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetSystemMetrics, IsDialogMessageW, PeekMessageW, PostQuitMessage, RegisterClassW,
        SetForegroundWindow, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, MSG, PM_REMOVE,
        SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY,
        WM_ERASEBKGND, WM_PAINT,
        WM_QUIT, WNDCLASSW, WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU,
    };

    const W: i32 = 600;
    const H: i32 = 286;

    pub fn scale() -> f32 {
        (unsafe { GetDpiForSystem() } as f32 / 96.0).clamp(1.0, 3.0)
    }

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CLOSE => {
                QUIT.store(true, std::sync::atomic::Ordering::Relaxed);
                let _ = unsafe { DestroyWindow(hwnd) };
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                unsafe { paint(hwnd) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
        COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
    }

    // DrawTextW 旗標：垂直置中、單行、超長自動省略。
    const FMT_LEFT: u32 = 0x0004 | 0x0020 | 0x8000;
    const FMT_CENTER: u32 = 0x0001 | 0x0004 | 0x0020 | 0x8000;
    const FMT_RIGHT: u32 = 0x0002 | 0x0004 | 0x0020 | 0x8000;

    unsafe fn text(
        hdc: HDC,
        value: &str,
        rect: &mut RECT,
        size: i32,
        bold: bool,
        color: COLORREF,
        format: u32,
    ) {
        let s = scale();
        let font = unsafe {
            CreateFontW(
                -((size as f32 * s) as i32),
                0,
                0,
                0,
                if bold { 600 } else { 400 },
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                windows::core::w!("Microsoft JhengHei UI"),
            )
        };
        let old = unsafe { windows::Win32::Graphics::Gdi::SelectObject(hdc, font) };
        unsafe {
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, color);
            let mut wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
            DrawTextW(hdc, &mut wide, rect, DRAW_TEXT_FORMAT(format));
            windows::Win32::Graphics::Gdi::SelectObject(hdc, old);
            DeleteObject(font);
        }
    }

    /// 圓角長條。radius 給高度就是完整膠囊兩端。
    unsafe fn pill(
        hdc: HDC,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        radius: i32,
        color: COLORREF,
    ) {
        let brush = unsafe { CreateSolidBrush(color) };
        let pen = unsafe { CreatePen(PS_SOLID, 1, color) };
        let old_brush = unsafe { windows::Win32::Graphics::Gdi::SelectObject(hdc, brush) };
        let old_pen = unsafe { windows::Win32::Graphics::Gdi::SelectObject(hdc, pen) };
        unsafe { RoundRect(hdc, left, top, right, bottom, radius, radius) };
        unsafe {
            windows::Win32::Graphics::Gdi::SelectObject(hdc, old_brush);
            windows::Win32::Graphics::Gdi::SelectObject(hdc, old_pen);
            DeleteObject(brush);
            DeleteObject(pen);
        }
    }

    unsafe fn paint(hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
        let mut client = RECT::default();
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client) };
        let s = scale();
        let px = |value: f32| (value * s) as i32;

        // 背景：接近黑的中性深色，跟島的深色面板同一個調性。
        let bg = unsafe { CreateSolidBrush(rgb(19, 20, 24)) };
        unsafe { FillRect(hdc, &client, bg) };
        unsafe { DeleteObject(bg) };
        // 視窗上緣一條極淡的分隔線，有形狀但不搶焦點。
        let hairline = RECT {
            left: 0,
            top: 0,
            right: client.right,
            bottom: px(1.0),
        };
        let hair = unsafe { CreateSolidBrush(rgb(38, 40, 48)) };
        unsafe { FillRect(hdc, &hairline, hair) };
        unsafe { DeleteObject(hair) };

        let pad = px(40.0);
        let right = client.right - pad;
        let channel = if is_dev() { "開發版" } else { "正式版" };
        let failed = FAILED.load(std::sync::atomic::Ordering::Relaxed);
        let percent = PERCENT.load(std::sync::atomic::Ordering::Relaxed).min(100);
        let accent = if failed { rgb(235, 112, 112) } else { rgb(110, 226, 190) };

        // 品牌與頻道。
        let mut chip = RECT {
            left: pad,
            top: px(24.0),
            right,
            bottom: px(44.0),
        };
        unsafe {
            text(
                hdc,
                &format!("鬼島 Kuidao · {channel}"),
                &mut chip,
                11,
                false,
                rgb(112, 120, 134),
                FMT_CENTER,
            )
        };

        // 目前動作：查詢、下載、驗證、安裝、完成。
        let status = STATUS.lock().map(|value| value.clone()).unwrap_or_default();
        let mut title = RECT {
            left: pad,
            top: px(54.0),
            right,
            bottom: px(96.0),
        };
        unsafe { text(hdc, &status, &mut title, 23, true, rgb(240, 243, 248), FMT_CENTER) };

        // 這次要換上的版本。
        let target = TARGET.lock().map(|value| value.clone()).unwrap_or_default();
        let version_line_text = if target.is_empty() {
            "正在確認最新版本".to_owned()
        } else {
            format!("新版本 {target}")
        };
        let mut version_line = RECT {
            left: pad,
            top: px(100.0),
            right,
            bottom: px(124.0),
        };
        unsafe {
            text(
                hdc,
                &version_line_text,
                &mut version_line,
                12,
                false,
                rgb(138, 147, 163),
                FMT_CENTER,
            )
        };

        // 進度槽與填滿的膠囊。
        let track_top = px(150.0);
        let track_bottom = px(156.0);
        unsafe {
            pill(
                hdc,
                pad,
                track_top,
                right,
                track_bottom,
                track_bottom - track_top,
                rgb(34, 36, 44),
            )
        };
        let width = (right - pad).max(1);
        let filled = (width as i64 * percent as i64 / 100) as i32;
        if filled > 1 {
            let radius = (track_bottom - track_top).min(filled);
            unsafe { pill(hdc, pad, track_top, pad + filled, track_bottom, radius, accent) };
        }

        // 左邊是下載量或檔名，右邊是百分比。
        let detail_text = DETAIL.lock().map(|value| value.clone()).unwrap_or_default();
        let mut detail = RECT {
            left: pad,
            top: px(168.0),
            right: right - px(56.0),
            bottom: px(188.0),
        };
        unsafe {
            text(
                hdc,
                &detail_text,
                &mut detail,
                11,
                false,
                rgb(120, 129, 143),
                FMT_LEFT,
            )
        };
        let mut percent_text = RECT {
            left: right - px(64.0),
            top: px(168.0),
            right,
            bottom: px(188.0),
        };
        unsafe {
            text(
                hdc,
                &format!("{percent}%"),
                &mut percent_text,
                12,
                true,
                if failed { accent } else { rgb(199, 207, 220) },
                FMT_RIGHT,
            )
        };

        // 這支啟動器在做什麼，以及檔案來源。
        let mut note = RECT {
            left: pad,
            top: px(206.0),
            right,
            bottom: px(226.0),
        };
        unsafe {
            text(
                hdc,
                if is_dev() {
                    "開發版啟動器：每次開啟自動更新到最新開發版"
                } else {
                    "正式版啟動器：安裝完成後自動開啟，之後從捷徑直接開啟"
                },
                &mut note,
                10,
                false,
                rgb(94, 102, 116),
                FMT_CENTER,
            )
        };
        let mut footer = RECT {
            left: pad,
            top: px(244.0),
            right,
            bottom: px(262.0),
        };
        unsafe {
            text(
                hdc,
                "下載自 GitHub · JCnTEA/kuidao-tw",
                &mut footer,
                10,
                false,
                rgb(70, 77, 90),
                FMT_CENTER,
            )
        };

        unsafe { EndPaint(hwnd, &ps) };
    }

    pub fn create() -> Option<HWND> {
        let instance = unsafe { GetModuleHandleW(None) }.ok()?;
        let class_name = windows::core::w!("KuidaoBootstrapWindow");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        unsafe { RegisterClassW(&wc) };
        let s = scale();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: (W as f32 * s) as i32,
            bottom: (H as f32 * s) as i32,
        };
        unsafe {
            AdjustWindowRectExForDpi(
                &mut rect,
                WS_CAPTION | WS_OVERLAPPED | WS_SYSMENU,
                false,
                WINDOW_EX_STYLE(0),
                (s * 96.0) as u32,
            )
        };
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let x = (unsafe { GetSystemMetrics(SM_CXSCREEN) } - width) / 2;
        let y = (unsafe { GetSystemMetrics(SM_CYSCREEN) } - height) / 2 - (24.0 * s) as i32;
        let title = windows::core::HSTRING::from(channel_title());
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                windows::core::PCWSTR(title.as_ptr()),
                WS_CAPTION | WS_OVERLAPPED | WS_SYSMENU,
                x,
                y,
                width,
                height,
                None,
                None,
                instance,
                None,
            )
        }
        .ok()?;
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
            SetForegroundWindow(hwnd);
        }
        Some(hwnd)
    }

    pub fn pump() {
        let mut msg = MSG::default();
        loop {
            let found = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) };
            if !found.as_bool() {
                break;
            }
            if msg.message == WM_QUIT {
                QUIT.store(true, std::sync::atomic::Ordering::Relaxed);
                break;
            }
            unsafe {
                if !IsDialogMessageW(msg.hwnd, &msg).as_bool() {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }

    pub fn repaint() {
        if let Some(hwnd) = window() {
            unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(hwnd, None, false) };
            pump();
        }
    }

    static HWND_ATOM: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    pub fn set_window(hwnd: HWND) {
        HWND_ATOM.store(hwnd.0 as isize, std::sync::atomic::Ordering::Relaxed);
    }

    fn window() -> Option<HWND> {
        let raw = HWND_ATOM.load(std::sync::atomic::Ordering::Relaxed);
        (raw != 0).then(|| HWND(raw as *mut std::ffi::c_void))
    }

    pub fn message(text: &str, title: &str, flags: u32) -> u32 {
        let text = windows::core::HSTRING::from(text);
        let title = windows::core::HSTRING::from(title);
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                window().unwrap_or_default(),
                &text,
                &title,
                windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(flags),
            )
            .0 as u32
        }
    }

    pub fn run_loop<F: FnOnce()>(work: F) {
        work();
        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("鬼島啟動器僅支援 Windows。");
}

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let midnight = args.iter().any(|arg| arg == "--midnight");
    let force_update = args
        .iter()
        .any(|arg| arg == "--update" || arg == "--repair" || arg == "--midnight");
    let no_launch = args.iter().any(|arg| arg == "--no-launch");
    let forwarded: Vec<String> = args
        .into_iter()
        .filter(|arg| !matches!(arg.as_str(), "--update" | "--repair" | "--no-launch" | "--midnight"))
        .collect();
    let install_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let app = install_dir.join(app_name());
    ensure_midnight_task();

    // 凌晨排程：先確認線上真的比較新，沒有更新就安靜結束，不重新開啟程式。
    let mut preloaded = None;
    if midnight && app.is_file() {
        match fetch_release() {
            Ok(release) if release_is_newer(&install_dir, &release) => {
                preloaded = Some(release);
                close_running_app();
            }
            _ => return,
        }
    }

    if app.is_file() && !force_update {
        // 正式版：主程式存在就直接開，日常開啟不經過網路。
        // 開發版：每次啟動都先問一次最新開發版，版本不同就自動換掉全部檔案（程式＋素材）。
        let needs_update = is_dev() && dev_update_needed(&install_dir);
        if !needs_update {
            if !no_launch {
                launch(&app, &install_dir, &forwarded);
            }
            return;
        }
        // 開發版要換整包檔案前，先把自己正在跑的舊開發版關掉，避免 exe 被佔用換不掉。
        close_running_app();
    }
    // 手動修復、開機強制更新或凌晨排程都要先關閉主程式，否則檔案會被鎖住。
    if force_update && app.is_file() {
        close_running_app();
    }

    let Some(hwnd) = gui::create() else {
        return;
    };
    gui::set_window(hwnd);
    set_status(
        "正在準備下載",
        "安裝包只包含啟動器，主程式會在背景補齊。",
        0,
    );
    gui::run_loop(|| {
        let mut pending = preloaded;
        loop {
            match update(&install_dir, &app, pending.take()) {
                Ok(()) => {
                    set_status("下載完成", "正在開啟鬼島…", 100);
                    gui::repaint();
                    if !no_launch {
                        launch(&app, &install_dir, &forwarded);
                    }
                    unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd) };
                    break;
                }
                Err(error) => {
                    if QUIT.load(Ordering::Relaxed) {
                        break;
                    }
                    FAILED.store(true, Ordering::Relaxed);
                    set_status("下載失敗", &error, PERCENT.load(Ordering::Relaxed));
                    gui::repaint();
                    if app.is_file() {
                        // MB_YESNO | MB_ICONERROR = 0x00000014，IDYES = 6
                        let choice = gui::message(
                            &format!("{error}\n\n目前已安裝的版本仍可開啟。要改用已安裝版本嗎？"),
                            channel_title(),
                            0x0000_0014,
                        );
                        if choice == 6 {
                            FAILED.store(false, Ordering::Relaxed);
                            launch(&app, &install_dir, &forwarded);
                            unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd) };
                            break;
                        }
                    } else {
                        // MB_RETRYCANCEL | MB_ICONERROR = 0x00000015，IDRETRY = 4
                        let choice = gui::message(
                            &format!("{error}\n\n請確認網路連線後再試一次。"),
                            channel_title(),
                            0x0000_0015,
                        );
                        if choice == 4 {
                            continue;
                        }
                    }
                    unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd) };
                    break;
                }
            }
        }
    });
}

fn launch(app: &Path, install_dir: &Path, args: &[String]) {
    let mut command = std::process::Command::new(app);
    command.current_dir(install_dir).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP.0);
    }
    let _ = command.spawn();
}

fn update(install_dir: &Path, app: &Path, preloaded: Option<Release>) -> Result<(), String> {
    set_status("正在查詢最新版本", "連線 GitHub Release…", 1);
    let release = match preloaded {
        Some(release) => release,
        None => fetch_release()?,
    };
    set_target(&release.version);
    if QUIT.load(Ordering::Relaxed) {
        return Err("已取消".into());
    }
    let work = cache_dir()?;
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|_| "無法建立下載暫存資料夾".to_owned())?;
    let result = (|| {
        set_status(
            "正在下載更新".to_owned(),
            format!("{} MB · 下載後會自動解壓", release.size / 1024 / 1024),
            2,
        );
        let zip = work.join("update.zip");
        download(&release, &zip)?;
        if QUIT.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
        set_status("正在驗證檔案", "確認下載內容完整且未被替換…", 92);
        verify(&zip, &release)?;
        set_status("正在解壓縮", "展開主程式與素材…", 94);
        let stage = work.join("stage");
        extract(&zip, &stage)?;
        let source = find_app(&stage).ok_or_else(|| format!("下載內容中找不到 {}", app_name()))?;
        set_status("正在安裝", "寫入安裝資料夾…", 97);
        copy_tree(source.parent().unwrap_or(&stage), install_dir)?;
        if !app.is_file() {
            return Err("安裝後仍找不到主程式，請重新安裝".into());
        }
        set_status("安裝完成", "正在開啟鬼島…", 100);
        let _ = std::fs::write(install_dir.join("installed-version.txt"), &release.version);
        if is_dev() {
            let _ = std::fs::write(install_dir.join("dev-version.txt"), &release.version);
        }
        update_uninstall_version(&release.version);
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&work);
    }
    result
}

struct Release {
    version: String,
    url: String,
    size: u64,
    hash: String,
}

/// API 限流時的備援：從發布頁取得最新標籤，再抓 SHA256SUMS.txt 與下載檔大小。
/// 全程只讀 github.com 網頁與 release 資產，不再打 GitHub API。
fn fetch_release_from_web() -> Result<Release, String> {
    let agent = agent(20)?;
    let response = agent
        .get(&format!("{REPOSITORY}/releases/latest"))
        .set(
            "User-Agent",
            concat!("KuidaoBootstrap/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|_| "更新服務暫時限流，請稍後再試".to_owned())?;
    let page = response.get_url().to_owned();
    let tag = page
        .split("/releases/tag/")
        .nth(1)
        .map(|tag| tag.split(|c| c == '?' || c == '#').next().unwrap_or(tag))
        .filter(|tag| !tag.is_empty())
        .ok_or_else(|| "找不到可用的正式版本".to_owned())?;
    let name = format!("Kuidao-v{}-windows-x64.zip", tag.trim_start_matches('v'));
    let url = format!("{REPOSITORY}/releases/download/{tag}/{name}");
    let sums = agent
        .get(&format!(
            "{REPOSITORY}/releases/download/{tag}/SHA256SUMS.txt"
        ))
        .set(
            "User-Agent",
            concat!("KuidaoBootstrap/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|_| "無法取得更新校驗檔".to_owned())?
        .into_string()
        .map_err(|_| "無法讀取更新校驗檔".to_owned())?;
    let hash = checksum_for(&sums, &name).ok_or_else(|| "更新校驗檔缺少安裝包".to_owned())?;
    let response = agent
        .head(&url)
        .set(
            "User-Agent",
            concat!("KuidaoBootstrap/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|_| "無法查詢更新包大小".to_owned())?;
    let size = response
        .header("content-length")
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|size| *size > 0 && *size <= 200 * 1024 * 1024)
        .ok_or_else(|| "更新包大小不符".to_owned())?;
    Ok(Release {
        version: tag.to_owned(),
        url,
        size,
        hash: hash.to_ascii_lowercase(),
    })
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

fn fetch_release() -> Result<Release, String> {
    if is_dev() {
        return fetch_dev_release();
    }
    let response = match agent(20)?
        .get(API)
        .set(
            "User-Agent",
            concat!("KuidaoBootstrap/", env!("CARGO_PKG_VERSION")),
        )
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(response) => response,
        // GitHub API 匿名額度用完時改走發布頁與資產檔，避免第一次啟動就被限流卡住。
        Err(ureq::Error::Status(403 | 429, _)) => return fetch_release_from_web(),
        Err(error) => {
            return Err(match error {
                ureq::Error::Status(404, _) => "找不到可用的正式版本".to_owned(),
                _ => "無法連線更新服務，請檢查網路或代理".to_owned(),
            })
        }
    };
    let value: serde_json::Value = serde_json::from_reader(response.into_reader())
        .map_err(|_| "更新資訊格式異常".to_owned())?;
    if value["draft"].as_bool() == Some(true) || value["prerelease"].as_bool() == Some(true) {
        return Err("最新版本尚未正式發布".into());
    }
    let tag = value["tag_name"]
        .as_str()
        .ok_or_else(|| "更新資訊缺少版本號".to_owned())?;
    let version = tag.trim_start_matches('v').to_owned();
    let name = format!("Kuidao-v{version}-windows-x64.zip");
    let expected = format!("{REPOSITORY}/releases/download/{tag}/{name}");
    let asset = value["assets"]
        .as_array()
        .and_then(|assets| {
            assets
                .iter()
                .find(|asset| asset["name"].as_str() == Some(&name))
        })
        .ok_or_else(|| "最新版本沒有提供 Windows 下載包".to_owned())?;
    let url = asset["browser_download_url"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let size = asset["size"].as_u64().unwrap_or_default();
    let hash = asset["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if url != expected || !url.starts_with("https://") || size == 0 || size > 200 * 1024 * 1024 {
        return Err("下載網址或檔案大小不符".into());
    }
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("更新資訊缺少校驗碼".into());
    }
    Ok(Release {
        version: tag.to_owned(),
        url,
        size,
        hash,
    })
}

/// 開發版發布：`releases` 清單裡最新一個 prerelease、標籤結尾是 `-tw-dev`，
/// 資產固定叫 `Kuidao-Dev-v<版本>-tw-windows-x64.zip`，下載後整包換上去（程式＋素材）。
fn fetch_dev_release() -> Result<Release, String> {
    let response = agent(20)?
        .get(API_DEV)
        .set(
            "User-Agent",
            concat!("KuidaoDevBootstrap/", env!("CARGO_PKG_VERSION")),
        )
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(403 | 429, _) => "更新服務暫時限流，請稍後再試".to_owned(),
            _ => "無法連線更新服務，請檢查網路或代理".to_owned(),
        })?;
    let list: serde_json::Value = serde_json::from_reader(response.into_reader())
        .map_err(|_| "更新資訊格式異常".to_owned())?;
    let releases = list
        .as_array()
        .ok_or_else(|| "更新資訊格式異常".to_owned())?;
    for value in releases {
        if value["draft"].as_bool() == Some(true) {
            continue;
        }
        let Some(tag) = value["tag_name"].as_str() else {
            continue;
        };
        if !tag.ends_with("-tw-dev") {
            continue;
        }
        let stem = tag.trim_start_matches('v').trim_end_matches("-tw-dev");
        if stem.is_empty() {
            continue;
        }
        let name = if stem.ends_with("-tw") {
            format!("Kuidao-Dev-v{stem}-windows-x64.zip")
        } else {
            format!("Kuidao-Dev-v{stem}-tw-windows-x64.zip")
        };
        let expected = format!("{REPOSITORY}/releases/download/{tag}/{name}");
        let Some(asset) = value["assets"].as_array().and_then(|assets| {
            assets
                .iter()
                .find(|asset| asset["name"].as_str() == Some(&name))
        }) else {
            continue;
        };
        let url = asset["browser_download_url"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let size = asset["size"].as_u64().unwrap_or_default();
        let hash = asset["digest"]
            .as_str()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        if url != expected || !url.starts_with("https://") || size == 0 || size > 200 * 1024 * 1024
        {
            return Err("開發版下載網址或檔案大小不符".into());
        }
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("開發版缺少校驗碼".into());
        }
        return Ok(Release {
            version: tag.to_owned(),
            url,
            size,
            hash,
        });
    }
    Err("目前沒有可用的開發版".into())
}

/// 換版前先結束目前正在執行的開發版（只關程式，不動設定與歌詞庫）。
fn close_running_app() {
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/T", "/IM", app_name()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    std::thread::sleep(std::time::Duration::from_millis(500));
}

/// 開發版版本記在這台電腦的安裝資料夾；跟線上最新開發版不同就換新版。
fn dev_update_needed(install_dir: &Path) -> bool {
    let Some(local) = local_version(install_dir).and_then(|value| version(&value)) else {
        return true;
    };
    match fetch_dev_release() {
        // 開機只處理差距超過一個修訂號的版本；只差一版時照常開啟，交給程式內更新按鈕。
        Ok(release) => version(&release.version)
            .is_some_and(|latest| requires_forced_update(local, latest)),
        // 離線或服務掛掉時照常開目前版本，不要卡在啟動器。
        Err(_) => false,
    }
}

/// 安裝後建立每天 00:00 的更新排程；已存在就不重複寫入。
fn ensure_midnight_task() {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(exe) = std::env::current_exe() else { return };
        let task = midnight_task_name();
        let marker = exe.parent().unwrap_or(Path::new(".")).join("midnight-update-task.txt");
        let recorded = std::fs::read_to_string(&marker).ok().map(|text| text.trim().to_owned());
        let exists = std::process::Command::new("schtasks")
            .args(["/Query", "/TN", task])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        let expected = exe.display().to_string();
        if exists && recorded.as_deref() == Some(expected.as_str()) {
            return;
        }
        let action = format!("\"{expected}\" --midnight");
        if std::process::Command::new("schtasks")
            .args([
                "/Create", "/TN", task, "/TR", &action, "/SC", "DAILY", "/ST", "00:00", "/F",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
        {
            let _ = std::fs::write(marker, expected);
        }
    }
}

fn agent(timeout: u64) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(timeout))
        .timeout_write(Duration::from_secs(timeout));
    let proxy = [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ]
    .iter()
    .find_map(|key| {
        std::env::var(key)
            .ok()
            .filter(|value| !value.trim().is_empty())
    });
    if let Some(proxy) = proxy {
        let proxy = ureq::Proxy::new(proxy.trim()).map_err(|_| "代理設定格式不正確".to_owned())?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build())
}

fn download(release: &Release, target: &Path) -> Result<(), String> {
    let response = agent(30)?
        .get(&release.url)
        .call()
        .map_err(|_| "下載連線中斷，請重試".to_owned())?;
    if !response.get_url().starts_with("https://") {
        return Err("下載未使用安全連線".into());
    }
    let mut input = response.into_reader();
    let mut output = std::fs::File::create(target).map_err(|_| "無法寫入下載暫存檔".to_owned())?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0u8; 65536];
    let mut total = 0u64;
    loop {
        if QUIT.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
        let length = input
            .read(&mut buffer)
            .map_err(|_| "下載逾時或中斷，請重試".to_owned())?;
        if length == 0 {
            break;
        }
        total += length as u64;
        if total > release.size {
            return Err("下載檔案大小不符".into());
        }
        output
            .write_all(&buffer[..length])
            .map_err(|_| "無法寫入下載檔，請確認磁碟空間".to_owned())?;
        hash.update(&buffer[..length]);
        let percent = 2 + (total as f32 / release.size as f32 * 88.0) as u32;
        set_status(
            "正在下載更新".to_owned(),
            format!(
                "{:.1} MB / {:.1} MB",
                total as f64 / 1048576.0,
                release.size as f64 / 1048576.0
            ),
            percent,
        );
    }
    if total != release.size {
        return Err("下載檔案不完整，請重試".into());
    }
    if QUIT.load(Ordering::Relaxed) {
        return Err("已取消".into());
    }
    Ok(())
}

fn verify(path: &Path, release: &Release) -> Result<(), String> {
    let mut file = std::fs::File::open(path).map_err(|_| "無法讀取下載檔".to_owned())?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0u8; 65536];
    loop {
        let length = file
            .read(&mut buffer)
            .map_err(|_| "無法讀取下載檔".to_owned())?;
        if length == 0 {
            break;
        }
        hash.update(&buffer[..length]);
    }
    let digest: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if digest != release.hash {
        return Err("下載內容校驗失敗，請重試".into());
    }
    Ok(())
}

/// 背景解壓時不要閃出主控台視窗。
fn hidden_command(program: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn extract(zip: &Path, stage: &Path) -> Result<(), String> {
    std::fs::create_dir_all(stage).map_err(|_| "無法建立解壓資料夾".to_owned())?;
    let system_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    // Windows 內建 tar 對部分 ZIP（尤其含中文檔名）會回報失敗；
    // Expand-Archive 在部分 .NET 版本會呼叫不存在的三參數多載。
    // 因此直接用 .NET ZipArchive 逐筆解壓，保留 Unicode 檔名並自行檢查路徑。
    let powershell = system_root.join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let script = r#"$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip=[System.IO.Compression.ZipFile]::OpenRead($env:KUIDAO_ZIP)
try {
  $root=[System.IO.Path]::GetFullPath($env:KUIDAO_STAGE)
  foreach($entry in $zip.Entries){
    $name=$entry.FullName.Replace('\','/')
    if($name -match '(^/|^[A-Za-z]:|(^|/)\.\.(/|$))'){throw 'ZIP 內含異常路徑'}
    $dest=[System.IO.Path]::GetFullPath([System.IO.Path]::Combine($root,$name))
    if(-not $dest.StartsWith($root,[System.StringComparison]::OrdinalIgnoreCase)){throw 'ZIP 路徑超出解壓資料夾'}
    if($entry.Name -eq ''){
      New-Item -ItemType Directory -Force -Path $dest | Out-Null
    } else {
      New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
      if(Test-Path -LiteralPath $dest){Remove-Item -LiteralPath $dest -Force}
      [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$dest)
    }
  }
} finally {$zip.Dispose()}"#;
    let status = hidden_command(&powershell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .env("KUIDAO_ZIP", zip)
        .env("KUIDAO_STAGE", stage)
        .status()
        .map_err(|_| "無法啟動 Windows 解壓工具".to_owned())?;
    if status.success() {
        return Ok(());
    }
    let tar = system_root.join("System32/tar.exe");
    let status = hidden_command(&tar)
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(stage)
        .status()
        .map_err(|_| "無法啟動 Windows 解壓工具".to_owned())?;
    if !status.success() {
        return Err("解壓失敗，下載檔可能損壞或系統解壓元件無法使用".into());
    }
    Ok(())
}

fn find_app(root: &Path) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    let mut found = Vec::new();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(app_name()))
            {
                found.push(path);
            }
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

fn copy_tree(source: &Path, target: &Path) -> Result<(), String> {
    std::fs::create_dir_all(target).map_err(|_| "無法建立安裝資料夾".to_owned())?;
    let mut stack = vec![source.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|_| "無法讀取解壓內容".to_owned())?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            // 開發版整包裡另外附了一份固定檔名 kuidao.exe 給程式內更新腳本用，
            // 啟動器換版時不需要它，免得安裝資料夾多一份同名主程式。
            if is_dev() && path.file_name().and_then(|name| name.to_str()) == Some(APP_EXE) {
                continue;
            }
            let relative = path
                .strip_prefix(source)
                .map_err(|_| "解壓路徑異常".to_owned())?;
            let destination = target.join(relative);
            if meta.is_dir() {
                std::fs::create_dir_all(&destination)
                    .map_err(|_| "無法建立安裝子資料夾".to_owned())?;
                stack.push(path);
            } else if meta.is_file() {
                if let Some(parent) = destination.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|_| "無法建立安裝子資料夾".to_owned())?;
                }
                std::fs::copy(&path, &destination)
                    .map_err(|_| format!("無法寫入 {}", destination.display()))?;
            }
        }
    }
    Ok(())
}

fn cache_dir() -> Result<PathBuf, String> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("TEMP").map(PathBuf::from))
        .ok_or_else(|| "找不到暫存資料夾".to_owned())?
        .join(if is_dev() {
            "KuidaoDev/Bootstrap"
        } else {
            "Kuidao/Bootstrap"
        });
    std::fs::create_dir_all(&root).map_err(|_| "無法建立暫存資料夾".to_owned())?;
    Ok(root.join(std::process::id().to_string()))
}

#[cfg(windows)]
fn update_uninstall_version(version: &str) {
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_SET_VALUE, REG_SZ,
    };
    let key_path = if is_dev() {
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\KuidaoDev")
    } else {
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Kuidao")
    };
    let root = if is_dev() {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    };
    let mut key = HKEY::default();
    if unsafe { RegOpenKeyExW(root, key_path, 0, KEY_SET_VALUE, &mut key) } != ERROR_SUCCESS {
        return;
    }
    let mut value: Vec<u8> = version
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    value.extend_from_slice(&[0, 0]);
    unsafe {
        let _ = RegSetValueExW(key, w!("DisplayVersion"), 0, REG_SZ, Some(&value));
        let _ = RegCloseKey(key);
    }
}

#[cfg(windows)]
fn repaint() {
    gui::repaint();
}

#[cfg(not(windows))]
fn repaint() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn launcher_only_forces_when_the_gap_exceeds_one_revision() {
        for (current, latest, forced) in [
            ("0.7.5", "0.7.6", false),
            ("0.7.6", "0.7.7", false),
            ("0.8.5", "0.8.5.1", true),
            ("0.8.5", "0.8.5.2", true),
            ("0.7.5", "0.7.7", true),
            ("0.7.5", "0.8.0", true),
            ("0.6.99", "0.7.0", true),
            ("0.7.6", "0.7.6", false),
            ("0.7.7", "0.7.6", false),
            ("0.8.5.23", "0.8.5.24", false),
            ("0.8.5.23", "0.8.5.25", true),
            ("0.8.5.23", "0.8.6", true),
        ] {
            let current = version(current).unwrap();
            let latest = version(latest).unwrap();
            assert_eq!(requires_forced_update(current, latest), forced);
        }
    }

    #[test]
    fn bootstrap_extracts_unicode_zip_without_tar() {
        if !cfg!(windows) {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "kuidao-bootstrap-extract-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let payload = root.join("payload");
        std::fs::create_dir_all(&payload).unwrap();
        std::fs::write(payload.join(APP_EXE), b"app").unwrap();
        std::fs::write(payload.join("收集島仔診斷.cmd"), b"diag").unwrap();
        let zip = root.join("update.zip");
        let system_root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let powershell = system_root.join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let status = Command::new(powershell)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "Compress-Archive -Path \"$env:KUIDAO_SRC\\*\" -DestinationPath $env:KUIDAO_ZIP -Force",
            ])
            .env("KUIDAO_SRC", &payload)
            .env("KUIDAO_ZIP", &zip)
            .status()
            .unwrap();
        assert!(status.success(), "Compress-Archive 失敗");

        let stage = root.join("stage");
        extract(&zip, &stage).expect("ZIP 應該可以直接解壓");
        assert_eq!(std::fs::read(stage.join(APP_EXE)).unwrap(), b"app".to_vec());
        assert!(stage.join("收集島仔診斷.cmd").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }
}
