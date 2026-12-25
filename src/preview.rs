//! Podgląd strony HTML obok kodu: silnik Edge (WebView2) wstawiony w nasze okno.

use eframe::egui;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{WebContext, WebView, WebViewBuilder};

#[derive(Default)]
pub struct Preview {
    view: Option<WebView>,
    context: Option<WebContext>,
    page: PathBuf,
    changed: Option<SystemTime>,
    looked: Option<Instant>,
    bounds: Option<egui::Rect>,
    visible: bool,
    pub error: Option<String>,
}

/// Adres `file://` ze spacjami i polskimi literami zapisanymi procentami.
pub fn file_url(path: &Path) -> String {
    let mut url = String::from("file:///");
    for byte in path.to_string_lossy().replace('\\', "/").bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-_.~".contains(&byte) {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

impl Preview {
    /// Raz na klatkę: `want` to strona i miejsce na nią, `None` chowa podgląd.
    pub fn sync(&mut self, ctx: &egui::Context, frame: &eframe::Frame, want: Option<(&Path, egui::Rect)>) {
        let Some((page, rect)) = want else {
            if self.visible && let Some(view) = &self.view {
                let _ = view.set_visible(false);
                let _ = view.focus_parent();
                self.visible = false;
            }
            return;
        };
        let scale = ctx.pixels_per_point();
        let bounds = || wry::Rect {
            position: PhysicalPosition::new((rect.left() * scale).round() as i32, (rect.top() * scale).round() as i32).into(),
            size: PhysicalSize::new((rect.width() * scale).round() as u32, (rect.height() * scale).round() as u32).into(),
        };
        if self.view.is_none() {
            if self.error.is_some() {
                return;
            }
            let data = crate::disk::home().join("webview");
            let context = self.context.insert(WebContext::new(Some(data)));
            let built = WebViewBuilder::new_with_web_context(context)
                .with_url(file_url(page))
                .with_bounds(bounds())
                .with_focused(false)
                .with_devtools(false)
                .build_as_child(frame);
            match built {
                Ok(view) => {
                    self.view = Some(view);
                    self.page = page.into();
                    self.changed = std::fs::metadata(page).and_then(|m| m.modified()).ok();
                    self.bounds = Some(rect);
                    self.visible = true;
                }
                Err(e) => {
                    self.error = Some(format!("Nie udało się włączyć podglądu: {e}"));
                    ctx.request_repaint();
                }
            }
            return;
        }
        let Some(view) = &self.view else { return };
        // kliknięcie poza stroną oddaje klawiaturę edytorowi
        let clicked_outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)));
        if clicked_outside {
            let _ = view.focus_parent();
        }
        if self.bounds != Some(rect) {
            let _ = view.set_bounds(bounds());
            self.bounds = Some(rect);
        }
        if !self.visible {
            let _ = view.set_visible(true);
            self.visible = true;
        }
        if self.page != page {
            let _ = view.load_url(&file_url(page));
            self.page = page.into();
            self.changed = std::fs::metadata(page).and_then(|m| m.modified()).ok();
        } else if self.looked.is_none_or(|at| at.elapsed() > Duration::from_millis(400)) {
            // po zapisaniu pliku (też przez asystenta) strona wczytuje się od nowa
            self.looked = Some(Instant::now());
            let now = std::fs::metadata(page).and_then(|m| m.modified()).ok();
            if now != self.changed {
                self.changed = now;
                let _ = view.reload();
            }
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_url_escapes_spaces_and_polish_letters() {
        assert_eq!(file_url(Path::new("C:\\a b\\ą#.html")), "file:///C:/a%20b/%C4%85%23.html");
    }
}
