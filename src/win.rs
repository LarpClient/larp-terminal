//! Drobiazgi wprost z Windowsa: przezroczystość okna.

use windows::Win32::Foundation::{COLORREF, HWND};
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
