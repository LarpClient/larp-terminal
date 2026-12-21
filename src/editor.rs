//! Otwarte pliki: edytor z numerami linii i widok zmian.

use crate::project::{diff, Diff, Kind};
use crate::theme;
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, Vec2};
use egui_extras::syntax_highlighting::{highlight, CodeTheme};
use std::path::PathBuf;

pub struct Document {
    pub path: PathBuf,
    pub text: String,
    /// Treść na dysku, do wykrywania niezapisanych zmian.
    pub saved: String,
    /// Wersja sprzed zmian, z nią porównujemy.
    pub base: String,
    pub crlf: bool,
    pub diff: Diff,
    /// Linia, do której przewinąć edytor.
    pub jump: Option<usize>,
    /// Wiersz widoku zmian, do którego przewinąć.
    pub diff_jump: Option<usize>,
    pub show_diff: bool,
    /// Plik zmienił się na dysku, a w edytorze są niezapisane poprawki.
    pub conflict: bool,
    pub deleted: bool,
}

impl Document {
    pub fn new(path: PathBuf, raw: &str, base: &str, deleted: bool) -> Self {
        let text = raw.replace("\r\n", "\n");
        let base = base.replace("\r\n", "\n");
        let mut doc = Self {
            path,
            saved: text.clone(),
            crlf: raw.contains("\r\n"),
            diff: diff(&base, &text),
            text,
            base,
            jump: None,
            diff_jump: None,
            show_diff: false,
            conflict: false,
            deleted,
        };
        doc.jump = doc.diff.added.first().copied();
        doc.diff_jump = doc.hunks().first().copied();
        doc
    }

    pub fn dirty(&self) -> bool {
        self.text != self.saved
    }

    pub fn refresh_diff(&mut self) {
        self.diff = diff(&self.base, &self.text);
    }

    pub fn counts(&self) -> (usize, usize) {
        counts(&self.diff)
    }

    /// Początki kolejnych bloków zmian w widoku zmian.
    pub fn hunks(&self) -> Vec<usize> {
        let l = &self.diff.lines;
        (0..l.len())
            .filter(|&i| l[i].0 != Kind::Same && (i == 0 || l[i - 1].0 == Kind::Same))
            .collect()
    }
}

pub fn counts(d: &Diff) -> (usize, usize) {
    let added = d.lines.iter().filter(|l| l.0 == Kind::Added).count();
    let removed = d.lines.iter().filter(|l| l.0 == Kind::Removed).count();
    (added, removed)
}

pub fn diff_view(ui: &mut egui::Ui, doc: &mut Document) {
    if doc.counts() == (0, 0) {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.colored_label(theme::MUTED, "Nic się w tym pliku nie zmieniło.")
        });
        return;
    }
    let font = FontId::monospace(13.0);
    let (ch, cw) = ui.fonts_mut(|f| (f.row_height(&font) + 2.0, f.glyph_width(&font, 'M')));
    ui.spacing_mut().item_spacing.y = 0.0;

    // długości bloków, żeby podpisać "usunięto 3 linie"
    let lines = &doc.diff.lines;
    let mut old_no = vec![0usize; lines.len()];
    let mut new_no = vec![0usize; lines.len()];
    let (mut o, mut n, mut longest) = (0, 0, 0);
    for (i, (kind, text)) in lines.iter().enumerate() {
        if *kind != Kind::Added {
            o += 1;
            old_no[i] = o;
        }
        if *kind != Kind::Removed {
            n += 1;
            new_no[i] = n;
        }
        longest = longest.max(text.len());
    }

    let mut area = egui::ScrollArea::both().id_salt(("diff", &doc.path)).auto_shrink([false, false]);
    if let Some(row) = doc.diff_jump.take() {
        area = area.vertical_scroll_offset((row as f32 * ch - 4.0 * ch).max(0.0));
    }
    area.show_rows(ui, ch, lines.len(), |ui, range| {
        let width = (110.0 + longest as f32 * cw + 190.0).max(ui.available_width());
        for i in range {
            let (kind, text) = &lines[i];
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ch), Sense::hover());
            let painter = ui.painter();
            let (sign, color, fill) = match kind {
                Kind::Same => (" ", theme::MUTED, None),
                Kind::Added => ("+", theme::ADDED, Some(Color32::from_rgb(30, 52, 34))),
                Kind::Removed => ("−", theme::REMOVED, Some(Color32::from_rgb(58, 30, 33))),
            };
            if let Some(fill) = fill {
                painter.rect_filled(rect, 0.0, fill);
                painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, ch)), 0.0, color);
            }
            let y = rect.center().y;
            for (x, number) in [(36.0, old_no[i]), (74.0, new_no[i])] {
                if number > 0 {
                    painter.text(
                        egui::pos2(rect.left() + x, y),
                        Align2::RIGHT_CENTER,
                        number.to_string(),
                        font.clone(),
                        theme::MUTED,
                    );
                }
            }
            painter.text(egui::pos2(rect.left() + 86.0, y), Align2::LEFT_CENTER, sign, font.clone(), color);
            painter.text(
                egui::pos2(rect.left() + 104.0, y),
                Align2::LEFT_CENTER,
                text,
                font.clone(),
                if *kind == Kind::Same { theme::MUTED } else { theme::TEXT },
            );
            if *kind != Kind::Same && (i == 0 || lines[i - 1].0 != *kind) {
                let len = lines[i..].iter().take_while(|l| l.0 == *kind).count();
                let word = if *kind == Kind::Added { "DODANE" } else { "USUNIĘTE" };
                let right = ui.clip_rect().right().min(rect.right());
                let label = painter.layout_no_wrap(format!("{word}  {len}"), FontId::proportional(11.0), color);
                let tag = Rect::from_min_size(
                    egui::pos2(right - label.size().x - 18.0, rect.top() + 1.0),
                    Vec2::new(label.size().x + 12.0, ch - 2.0),
                );
                painter.rect(tag, 4.0, theme::BG, Stroke::new(1.0, color), egui::StrokeKind::Inside);
                painter.galley(tag.center() - label.size() / 2.0, label, color);
            }
        }
    });
}

pub fn code_view(ui: &mut egui::Ui, doc: &mut Document) {
    let font = FontId::monospace(13.0);
    let language = doc.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let code_theme = CodeTheme::dark(13.0);
    let jump = doc.jump.take();
    let mut edited = false;
    egui::ScrollArea::both()
        .id_salt(("code", &doc.path))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
                // podświetlanie składni bardzo dużych plików przycinałoby interfejs
                let lang = if text.as_str().len() > 200_000 { "txt" } else { language.as_str() };
                let mut job = highlight(ui.ctx(), ui.style(), &code_theme, text.as_str(), lang);
                job.wrap.max_width = f32::INFINITY;
                ui.fonts_mut(|f| f.layout_job(job))
            };
            ui.horizontal_top(|ui| {
                let gutter = 46.0;
                let gutter_left = ui.cursor().left();
                ui.add_space(gutter);
                let out = egui::TextEdit::multiline(&mut doc.text)
                    .id_salt(&doc.path)
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .layouter(&mut layouter)
                    .show(ui);
                edited = out.response.changed();

                // numery linii i zielone tło przy zmienionych
                let painter = ui.painter();
                let clip = ui.clip_rect();
                for (i, row) in out.galley.rows.iter().enumerate() {
                    let top = out.galley_pos.y + row.pos.y;
                    let height = row.row.size.y;
                    if jump == Some(i) {
                        let target = Rect::from_x_y_ranges(clip.x_range(), top..=top + height);
                        ui.scroll_to_rect(target, Some(egui::Align::Center));
                    }
                    if top + height < clip.top() || top > clip.bottom() {
                        continue;
                    }
                    let changed = doc.diff.added.contains(&i);
                    if changed {
                        painter.rect_filled(
                            Rect::from_x_y_ranges(gutter_left..=clip.right(), top..=top + height),
                            0.0,
                            Color32::from_rgba_unmultiplied(110, 190, 90, 34),
                        );
                    }
                    painter.text(
                        egui::pos2(gutter_left + gutter - 8.0, top),
                        Align2::RIGHT_TOP,
                        (i + 1).to_string(),
                        font.clone(),
                        if changed { theme::ADDED } else { theme::MUTED },
                    );
                }
            });
        });
    if edited {
        doc.refresh_diff();
    }
}
