//! Ikonka przy zegarku: program po zamknięciu okna działa dalej, a stąd się go otwiera,
//! zamyka i dostaje powiadomienia w prawym dolnym rogu.

use eframe::egui;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::OnceLock;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_RESPECT_QUIET_TIME, NIIF_USER, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW, FindWindowW,
    GetCursorPos, GetMessageW, LoadIconW, PostMessageW, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    TrackPopupMenu, IDI_APPLICATION, MF_SEPARATOR, MF_STRING, MSG, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

/// Zdarzenia ikonki.
const WM_ICON: u32 = WM_APP + 1;
/// Drugie uruchomienie programu prosi pierwsze o pokazanie okna.
const WM_SHOW: u32 = WM_APP + 2;
const ID: u32 = 1;

static SHOW: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Explorer po restarcie prosi o dodanie ikonek od nowa.
static TASKBAR: AtomicU32 = AtomicU32::new(0);
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Osobne kopie programu (np. testowa) nie przeszkadzają sobie nawzajem.
fn class_name() -> HSTRING {
    let mut hash = DefaultHasher::new();
    std::env::current_exe().unwrap_or_default().to_string_lossy().to_lowercase().hash(&mut hash);
    HSTRING::from(format!("LarpTerminalTray-{:x}", hash.finish()))
}

/// `false`, gdy ten program już działa; wtedy tamten pokazuje swoje okno.
pub fn single() -> bool {
    let name = HSTRING::from(format!("Local\\{}", class_name()));
    // SAFETY: uchwyt celowo zostaje otwarty do końca programu.
    unsafe {
        let mutex = CreateMutexW(None, false, &name);
        if mutex.is_err() || GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        if let Ok(window) = FindWindowW(&class_name(), PCWSTR::null()) {
            let _ = PostMessageW(Some(window), WM_SHOW, WPARAM(0), LPARAM(0));
        }
    }
    false
}

fn wake(flag: &AtomicBool) {
    flag.store(true, Ordering::Relaxed);
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// Czy ktoś kliknął ikonkę, żeby wrócić do okna.
pub fn take_show() -> bool {
    SHOW.swap(false, Ordering::Relaxed)
}

pub fn take_quit() -> bool {
    QUIT.swap(false, Ordering::Relaxed)
}

fn copy(into: &mut [u16], text: &str) {
    let room = into.len() - 1;
    for (slot, unit) in into.iter_mut().zip(text.encode_utf16().take(room).chain([0])) {
        *slot = unit;
    }
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: ID, ..Default::default() }
}

/// Ikonka programu z pliku exe (dodaje ją `build.rs`).
fn icon() -> windows::Win32::UI::WindowsAndMessaging::HICON {
    // SAFETY: zasób o numerze 1 albo systemowa ikonka zastępcza.
    unsafe {
        let module = GetModuleHandleW(None).map(Into::into).ok();
        LoadIconW(module, PCWSTR(std::ptr::without_provenance(1)))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    }
}

fn add(window: HWND) {
    let mut d = data(window);
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    d.uCallbackMessage = WM_ICON;
    d.hIcon = icon();
    copy(&mut d.szTip, "Larp Terminal");
    // SAFETY: poprawnie wypełniona struktura.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &d);
    }
}

/// Powiadomienie Windows w prawym dolnym rogu.
pub fn notify(title: &str, text: &str) {
    let window = WINDOW.load(Ordering::Relaxed);
    if window == 0 {
        return;
    }
    let mut d = data(HWND(window as *mut _));
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_USER | NIIF_RESPECT_QUIET_TIME;
    d.hIcon = icon();
    copy(&mut d.szInfoTitle, title);
    copy(&mut d.szInfo, text);
    // SAFETY: jak wyżej.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

pub fn remove() {
    let window = WINDOW.swap(0, Ordering::Relaxed);
    if window != 0 {
        // SAFETY: jak wyżej.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data(HWND(window as *mut _)));
        }
    }
}

fn menu(window: HWND) {
    // SAFETY: menu tworzymy, pokazujemy i niszczymy w tym samym wątku.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("Otwórz"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, 2, w!("Zamknij Larp Terminal"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // bez tego menu nie znika po kliknięciu obok
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        match TrackPopupMenu(menu, flags, at.x, at.y, None, window, None).0 {
            1 => wake(&SHOW),
            2 => wake(&QUIT),
            _ => {}
        }
        let _ = DestroyMenu(menu);
    }
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_ICON => {
            match (l.0 & 0xFFFF) as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => wake(&SHOW),
                WM_RBUTTONUP => menu(window),
                _ => {}
            }
            LRESULT(0)
        }
        WM_SHOW => {
            wake(&SHOW);
            LRESULT(0)
        }
        m if m != 0 && m == TASKBAR.load(Ordering::Relaxed) => {
            add(window);
            LRESULT(0)
        }
        // SAFETY: pozostałe komunikaty obsługuje system.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

/// Ikonka żyje w osobnym wątku z własną pętlą komunikatów.
pub fn start(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
    std::thread::spawn(|| {
        let class = class_name();
        // SAFETY: rejestrujemy własną klasę i niewidoczne okno, które żyje razem z wątkiem.
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else { return };
            let description = WNDCLASSW {
                lpfnWndProc: Some(handle),
                hInstance: module.into(),
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&description);
            let Ok(window) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                &class,
                &class,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module.into()),
                None,
            ) else {
                return;
            };
            TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
            WINDOW.store(window.0 as isize, Ordering::Relaxed);
            add(window);
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                DispatchMessageW(&message);
            }
        }
    });
}

/// Czy ikonka jest gotowa. Bez niej schowane okno byłoby nie do odzyskania.
pub fn ready() -> bool {
    WINDOW.load(Ordering::Relaxed) != 0
}
