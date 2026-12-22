//! Drobiazgi wprost z Windowsa: rozmycie tła i schowek z plikami.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{s, w};
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
use windows::Win32::UI::Shell::{DefSubclassProc, DragQueryFileW, SetWindowSubclass, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowRect, IsIconic, IsWindowVisible, RegisterClassW,
    SetLayeredWindowAttributes, SetWindowPos, ShowWindow, LWA_ALPHA, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    WM_WINDOWPOSCHANGED, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

/// Krycie warstwy z rozmyciem. Windows ma jedną, mocną siłę rozmycia, więc lekkie robimy tak,
/// że ostry obraz częściowo przez nią przebija.
const MIST: u8 = 165;

static LAYER: AtomicIsize = AtomicIsize::new(0);
static WANTED: AtomicBool = AtomicBool::new(false);

/// Lekkie rozmycie tego, co jest za oknem. Robi je osobne, puste okienko trzymane tuż pod programem,
/// więc widać je też na streamie ekranu. Wołać z wątku okna.
pub fn set_blur(window: &impl raw_window_handle::HasWindowHandle, on: bool) {
    let Ok(handle) = window.window_handle() else { return };
    let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let main = HWND(handle.hwnd.get() as *mut _);
    WANTED.store(on, Ordering::Relaxed);
    if LAYER.load(Ordering::Relaxed) == 0 {
        if !on {
            return;
        }
        let Some(layer) = create_layer() else { return };
        LAYER.store(layer.0 as isize, Ordering::Relaxed);
        // odtąd warstwa sama chodzi za oknem: przesuwanie, rozmiar, minimalizacja, kolejność
        // SAFETY: okno jest nasze i jesteśmy w jego wątku.
        unsafe {
            let _ = SetWindowSubclass(main, Some(follow), 1, 0);
        }
    }
    place(main);
}

unsafe extern "system" fn follow(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    // SAFETY: przekazujemy komunikat dalej bez zmian.
    let result = unsafe { DefSubclassProc(window, message, w, l) };
    if message == WM_WINDOWPOSCHANGED {
        place(window);
    }
    result
}

/// Ustawia warstwę dokładnie pod oknem albo ją chowa.
fn place(main: HWND) {
    let layer = HWND(LAYER.load(Ordering::Relaxed) as *mut _);
    if layer.0.is_null() {
        return;
    }
    // SAFETY: oba okna są nasze; czytamy prostokąt do bufora właściwego rozmiaru.
    unsafe {
        if !WANTED.load(Ordering::Relaxed) || !IsWindowVisible(main).as_bool() || IsIconic(main).as_bool() {
            let _ = ShowWindow(layer, SW_HIDE);
            return;
        }
        let mut r = RECT::default();
        // widoczny obrys, bez niewidzialnych ramek, które Windows dolicza przy powiększeniu
        let size = std::mem::size_of::<RECT>() as u32;
        if DwmGetWindowAttribute(main, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size).is_err() {
            let _ = GetWindowRect(main, &mut r);
        }
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let _ = SetWindowPos(layer, Some(main), r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
    }
}

fn create_layer() -> Option<HWND> {
    #[repr(C)]
    struct Accent {
        state: u32,
        flags: u32,
        tint: u32,
        animation: u32,
    }
    #[repr(C)]
    struct Data {
        attribute: u32,
        data: *mut Accent,
        size: usize,
    }
    type Set = unsafe extern "system" fn(HWND, *mut Data) -> i32;
    const WCA_ACCENT_POLICY: u32 = 19;
    const BLUR_BEHIND: u32 = 3;
    // SAFETY: rejestrujemy własną klasę i puste okno; funkcja z user32 ma zgodną sygnaturę.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(plain),
            hInstance: module.into(),
            lpszClassName: w!("LarpTerminalBlur"),
            // czarne tło: tam Windows pokazuje rozmycie
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        let layer = CreateWindowExW(
            style,
            w!("LarpTerminalBlur"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )
        .ok()?;
        let _ = SetLayeredWindowAttributes(layer, COLORREF(0), MIST, LWA_ALPHA);
        // funkcja bez oficjalnego opisu, więc bierzemy ją w trakcie działania
        let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
        let address = GetProcAddress(user32, s!("SetWindowCompositionAttribute"))?;
        let set: Set = std::mem::transmute(address);
        let mut accent = Accent { state: BLUR_BEHIND, flags: 0, tint: 0, animation: 0 };
        let mut data = Data { attribute: WCA_ACCENT_POLICY, data: &mut accent, size: std::mem::size_of::<Accent>() };
        set(layer, &mut data);
        Some(layer)
    }
}

unsafe extern "system" fn plain(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: zwykłe okno bez własnej obsługi.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Czy w Windowsie są włączone „Efekty przezroczystości”. Bez nich system zamiast rozmycia rysuje czerń.
pub fn transparency_enabled() -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some((at, on)) = *last
        && at.elapsed() < Duration::from_secs(2)
    {
        return on;
    }
    let mut value = 1u32;
    let mut size = 4u32;
    // SAFETY: czytamy jedną liczbę do bufora o podanym rozmiarze.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    let on = read.is_err() || value != 0;
    *last = Some((Instant::now(), on));
    on
}

/// Pliki i foldery skopiowane w Eksploratorze (Ctrl+C na plikach); pusto, gdy w schowku jest co innego.
pub fn clipboard_files() -> Vec<PathBuf> {
    const CF_HDROP: u32 = 15;
    let mut out = Vec::new();
    // SAFETY: schowek otwieramy na chwilę i zawsze zamykamy; uchwyt z niego czytamy tylko w tym czasie.
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP).is_err() || OpenClipboard(None).is_err() {
            return out;
        }
        if let Ok(handle) = GetClipboardData(CF_HDROP) {
            let drop = HDROP(handle.0 as _);
            let count = DragQueryFileW(drop, u32::MAX, None);
            for i in 0..count {
                let length = DragQueryFileW(drop, i, None) as usize;
                let mut name = vec![0u16; length + 1];
                let got = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                out.push(PathBuf::from(String::from_utf16_lossy(&name[..got])));
            }
        }
        let _ = CloseClipboard();
    }
    let _ = HANDLE::default();
    out
}

#[cfg(test)]
mod tests {
    /// Szybki test na żywym schowku: zostawia go tak, jak był, o ile to zwykły tekst.
    #[test]
    #[ignore]
    fn reads_files_copied_in_explorer() {
        let files = super::clipboard_files();
        println!("pliki w schowku: {files:?}");
        assert!(files.iter().all(|f| f.exists()));
    }
}
