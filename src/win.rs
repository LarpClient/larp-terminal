//! Drobiazgi wprost z Windowsa: przezroczystość okna.

use std::path::PathBuf;
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    GetLayeredWindowAttributes, GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, GWL_EXSTYLE,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, WS_EX_LAYERED,
};

/// Ustawia, jak bardzo okno kryje to, co pod nim (255 = wcale nie prześwituje).
pub fn set_opacity(window: &impl raw_window_handle::HasWindowHandle, alpha: u8) {
    let Ok(handle) = window.window_handle() else { return };
    let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    // SAFETY: uchwyt własnego, istniejącego okna.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let layered = WS_EX_LAYERED.0 as isize;
        if style & layered == 0 {
            if alpha == 255 {
                return;
            }
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | layered);
        } else {
            let (mut now, mut flags) = (0u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS::default());
            if GetLayeredWindowAttributes(hwnd, None, Some(&mut now), Some(&mut flags)).is_ok() && now == alpha {
                return;
            }
        }
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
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
