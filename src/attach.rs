//! Załączniki do wiadomości: zdjęcia, pliki i foldery. W polu widać miniaturki, a asystent dostaje
//! w wiadomości ścieżki, bo otwiera pliki z dysku.

use crate::theme;
use eframe::egui::{self, Color32, FontId, Sense, Stroke, TextureHandle, Vec2};
use std::path::{Path, PathBuf};

/// Po tym nagłówku w wiadomości idą ścieżki, po jednej w linijce.
const MARK: &str = "Załączone pliki:";

pub fn add(list: &mut Vec<PathBuf>, paths: impl IntoIterator<Item = PathBuf>) {
    for path in paths {
        if !list.contains(&path) {
            list.push(path);
        }
    }
}

/// Wiadomość dla asystenta: tekst, a pod nim lista załączników.
pub fn message(text: &str, files: &[PathBuf]) -> String {
    let text = text.trim();
    if files.is_empty() {
        return text.to_string();
    }
    let text = if text.is_empty() { "Zobacz załączone pliki." } else { text };
    let list: Vec<String> = files.iter().map(|p| format!("\"{}\"", p.display())).collect();
    format!("{text}\n\n{MARK}\n{}", list.join("\n"))
}

/// Z powrotem na tekst i załączniki, żeby w dymku pokazać miniaturki zamiast ścieżek.
pub fn split(message: &str) -> (&str, Vec<PathBuf>) {
    let Some((text, list)) = message.rsplit_once(&format!("\n\n{MARK}\n")) else { return (message, Vec::new()) };
    let files = list.lines().map(|l| PathBuf::from(l.trim().trim_matches('"'))).filter(|p| !p.as_os_str().is_empty());
    (text, files.collect())
}

/// Ctrl+V w polu: zrzut ekranu i obrazek z przeglądarki zapisujemy jako plik, a pliki skopiowane
/// w Eksploratorze dodajemy wprost. Zwykły tekst wkleja samo pole.
pub fn paste(ui: &egui::Ui, field: egui::Id, list: &mut Vec<PathBuf>) {
    if !ui.memory(|m| m.has_focus(field)) {
        return;
    }
    // Ctrl bywa puszczany chwilę przed V, więc pamiętamy, kiedy ostatnio był wciśnięty
    let ctrl_id = field.with("ctrl");
    let now = ui.input(|i| i.time);
    if ui.input(|i| i.modifiers.command) {
        ui.data_mut(|d| d.insert_temp(ctrl_id, now));
    }
    let ctrl_just = ui.data(|d| d.get_temp::<f64>(ctrl_id)).is_some_and(|at| now - at < 0.5);
    let (images, released) = ui.input(|i| {
        let mut images = Vec::new();
        let mut released = false;
        for event in &i.events {
            match event {
                egui::Event::PasteImage(image) => images.push(image.clone()),
                // gdy w schowku są same pliki, egui nie zgłasza wklejenia, więc patrzymy na puszczenie V
                egui::Event::Key { key: egui::Key::V, pressed: false, modifiers, .. } if modifiers.command || ctrl_just => {
                    released = true;
                }
                _ => {}
            }
        }
        (images, released)
    });
    if released {
        add(list, crate::win::clipboard_files());
    }
    for picture in images {
        let folder = crate::store::dir().with_file_name("paste");
        let file = folder.join(format!("{}.png", crate::store::new_id()));
        let bytes: Vec<u8> = picture.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
        let (w, h) = (picture.width() as u32, picture.height() as u32);
        let saved = std::fs::create_dir_all(&folder).is_ok()
            && image::save_buffer(&file, &bytes, w, h, image::ExtendedColorType::Rgba8).is_ok();
        if saved {
            add(list, [file]);
        }
    }
}

fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp"))
}

/// Miniaturka zdjęcia, wczytywana raz i w tle (duże zdjęcie nie zacina okna); `None`, dopóki się
/// wczytuje, albo gdy to nie zdjęcie.
fn thumbnail(ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
    if !is_picture(path) {
        return None;
    }
    let id = egui::Id::NULL.with(("thumbnail", path));
    if let Some(known) = ctx.data(|d| d.get_temp::<Option<TextureHandle>>(id)) {
        return known;
    }
    ctx.data_mut(|d| d.insert_temp(id, None::<TextureHandle>));
    let (ctx, path) = (ctx.clone(), path.to_path_buf());
    std::thread::spawn(move || {
        let Ok(picture) = image::open(&path) else { return };
        let small = picture.thumbnail(480, 480).to_rgba8();
        let size = [small.width() as usize, small.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw());
        let texture = ctx.load_texture(path.to_string_lossy(), color, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, Some(texture)));
        ctx.request_repaint();
    });
    None
}

/// Jeden kafelek załącznika. Zwraca `true`, gdy kliknięto jego krzyżyk.
fn tile(ui: &mut egui::Ui, path: &Path, size: f32, removable: bool) -> bool {
    let picture = thumbnail(ui.ctx(), path);
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let width = match &picture {
        Some(t) => {
            let real = t.resolution_vec2();
            (real.x / real.y.max(1.0) * size).clamp(size * 0.6, size * 2.4)
        }
        None => 170.0,
    };
    let height = if picture.is_some() { size } else { 44.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, Color32::from_white_alpha(14));
    match &picture {
        Some(t) => {
            egui::Image::new(t).corner_radius(10.0).paint_at(ui, rect);
        }
        None => {
            let (color, badge) = theme::file_style(&name);
            let icon = rect.left_center() + Vec2::new(20.0, 0.0);
            if path.is_dir() {
                let folder = egui::Rect::from_center_size(icon, Vec2::new(18.0, 13.0));
                painter.rect_filled(folder, 3.0, theme::FOLDER);
            } else {
                theme::file_icon(painter, icon, color, &badge);
            }
            let mut job =
                egui::text::LayoutJob::simple_singleline(name.clone(), FontId::proportional(12.5), theme::TEXT);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 46.0);
            let galley = painter.layout_job(job);
            let at = egui::Pos2::new(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0);
            painter.galley(at, galley, theme::TEXT);
        }
    }
    painter.rect_stroke(rect, 10.0, Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);

    let mut removed = false;
    if removable {
        let close = egui::Rect::from_center_size(rect.right_top() + Vec2::new(-11.0, 11.0), Vec2::splat(18.0));
        let button = ui.interact(close, response.id.with("x"), Sense::click());
        let painter = ui.painter();
        let fill = if button.hovered() { theme::REMOVED } else { Color32::from_black_alpha(190) };
        painter.circle_filled(close.center(), 9.0, fill);
        let c = close.center();
        let ink = Stroke::new(1.4, Color32::WHITE);
        painter.line_segment([c + Vec2::splat(-3.5), c + Vec2::splat(3.5)], ink);
        painter.line_segment([c + Vec2::new(-3.5, 3.5), c + Vec2::new(3.5, -3.5)], ink);
        removed = button.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    }
    if !removed && response.on_hover_text(path.display().to_string()).clicked() {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
    removed
}

/// Rząd załączników nad polem pisania, z krzyżykami.
pub fn pending(ui: &mut egui::Ui, list: &mut Vec<PathBuf>) {
    if list.is_empty() {
        return;
    }
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        for (i, path) in list.iter().enumerate() {
            ui.push_id(i, |ui| {
                if tile(ui, path, 64.0, true) {
                    remove = Some(i);
                }
            });
        }
    });
    if let Some(i) = remove {
        list.remove(i);
    }
    ui.add_space(4.0);
}

/// Załączniki w dymku wysłanej wiadomości.
pub fn sent(ui: &mut egui::Ui, files: &[PathBuf]) {
    ui.horizontal_wrapped(|ui| {
        for (i, path) in files.iter().enumerate() {
            ui.push_id(i, |ui| tile(ui, path, 130.0, false));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_round_trips_attachments() {
        let files = vec![PathBuf::from("C:\\a b\\c.png"), PathBuf::from("D:\\folder")];
        let sent = message("zobacz to", &files);
        assert_eq!(split(&sent), ("zobacz to", files.clone()));
        assert!(message("", &files).starts_with("Zobacz załączone"));
        assert_eq!(message(" hej ", &[]), "hej");
        assert_eq!(split("hej"), ("hej", Vec::new()));
    }

    /// Schowek Windows naprawdę działa: tekst i obrazek wracają przez bibliotekę, której używa egui.
    #[test]
    #[ignore]
    fn windows_clipboard_round_trip() {
        let mut clipboard = arboard::Clipboard::new().unwrap();
        let before = clipboard.get_text().ok();
        clipboard.set_text("zażółć gęślą jaźń").unwrap();
        assert_eq!(clipboard.get_text().unwrap(), "zażółć gęślą jaźń");
        let pixels = vec![200u8; 4 * 4 * 4];
        clipboard
            .set_image(arboard::ImageData { width: 4, height: 4, bytes: pixels.into() })
            .unwrap();
        let back = clipboard.get_image().unwrap();
        assert_eq!((back.width, back.height), (4, 4));
        if let Some(text) = before {
            clipboard.set_text(text).unwrap();
        }
    }
}
