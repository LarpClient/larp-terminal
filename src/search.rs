//! Szukanie po treści wszystkich plików, w pasku bocznym (Ctrl+Shift+F).

use crate::project::read_text;
use crate::theme;
use eframe::egui::{self, text::LayoutJob, Color32, FontId, RichText, Sense, TextFormat, Vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_RESULTS: usize = 300;
const MAX_TEXT: usize = 32 * 1024 * 1024;

/// (ścieżka, oryginał, małymi literami)
type Texts = Vec<(PathBuf, String, String)>;

fn load(root: &Path) -> Texts {
    let mut total = 0;
    let mut out = Vec::new();
    for (_, path) in crate::palette::project_files(root) {
        if total > MAX_TEXT {
            break;
        }
        if let Some(text) = read_text(&path) {
            total += text.len();
            let lower = text.to_lowercase();
            out.push((path, text, lower));
        }
    }
    out
}

/// Trafienia pogrupowane po plikach: (numer linii od 0, jej skrót).
fn find(texts: &Texts, needle: &str) -> Vec<(PathBuf, Vec<(usize, String)>)> {
    let mut out = Vec::new();
    let mut total = 0;
    for (path, text, lower) in texts {
        let mut lines = Vec::new();
        for (i, (line, low)) in text.lines().zip(lower.lines()).enumerate() {
            if low.contains(needle) {
                lines.push((i, line.trim().chars().take(120).collect()));
                total += 1;
                if total >= MAX_RESULTS {
                    break;
                }
            }
        }
        if !lines.is_empty() {
            out.push((path.clone(), lines));
        }
        if total >= MAX_RESULTS {
            break;
        }
    }
    out
}

#[derive(Default)]
pub struct SearchPanel {
    pub query: String,
    /// Ustawić kursor w polu.
    pub focus: bool,
    searched: (String, PathBuf),
    texts: Option<(PathBuf, Instant, Texts)>,
    hits: Vec<(PathBuf, Vec<(usize, String)>)>,
    folded: HashSet<PathBuf>,
}

impl SearchPanel {
    fn run(&mut self, root: &Path) {
        self.searched = (self.query.clone(), root.to_path_buf());
        self.hits.clear();
        let needle = self.query.to_lowercase();
        if needle.chars().count() < 2 {
            return;
        }
        let stale = self
            .texts
            .as_ref()
            .is_none_or(|(of, at, _)| of != root || at.elapsed() > Duration::from_secs(15));
        if stale {
            self.texts = Some((root.to_path_buf(), Instant::now(), load(root)));
        }
        if let Some((_, _, texts)) = &self.texts {
            self.hits = find(texts, &needle);
        }
    }

    /// Zwraca (plik, linia), gdy coś kliknięto.
    pub fn ui(&mut self, ui: &mut egui::Ui, root: &Path) -> Option<(PathBuf, usize)> {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .id(egui::Id::NULL.with("search-files"))
                .hint_text("Szukaj w plikach…")
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut self.focus) {
            edit.request_focus();
        }
        if self.searched.0 != self.query || self.searched.1 != root {
            self.run(root);
        }
        let total: usize = self.hits.iter().map(|h| h.1.len()).sum();
        let summary = if self.query.chars().count() < 2 {
            "Wpisz co najmniej 2 litery.".to_string()
        } else if total == 0 {
            "Nic nie znaleziono.".to_string()
        } else {
            let more = if total >= MAX_RESULTS { "+" } else { "" };
            format!("{total}{more} trafień, plików: {}", self.hits.len())
        };
        ui.label(RichText::new(summary).size(12.0).color(theme::MUTED));
        let mut open = None;
        egui::ScrollArea::vertical().id_salt("search-hits").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (path, lines) in &self.hits {
                let name = crate::name_of(path);
                let folded = self.folded.contains(path);
                let (color, _) = theme::file_style(&name);
                let mut head = LayoutJob::default();
                let font = FontId::proportional(13.5);
                head.append(if folded { "▸ " } else { "▾ " }, 0.0, TextFormat::simple(font.clone(), theme::MUTED));
                head.append(&name, 0.0, TextFormat::simple(font, color));
                head.append(&format!("{}", lines.len()), 8.0, TextFormat::simple(FontId::proportional(11.5), theme::MUTED));
                let row = ui.add(egui::Label::new(head).truncate().selectable(false).sense(Sense::click()));
                let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
                if row.on_hover_text(rel).clicked() && !self.folded.remove(path) {
                    self.folded.insert(path.clone());
                }
                if folded {
                    continue;
                }
                for (line, text) in lines {
                    let (rect, row) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    if row.hovered() {
                        painter.rect_filled(rect, 5.0, Color32::from_white_alpha(16));
                    }
                    painter.text(
                        rect.left_center() + Vec2::new(14.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        text,
                        FontId::monospace(12.0),
                        theme::MUTED,
                    );
                    if row.on_hover_text(format!("linia {}", line + 1)).clicked() {
                        open = Some((path.clone(), *line));
                    }
                }
            }
        });
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_hits_by_file() {
        let text = |name: &str, body: &str| (PathBuf::from(name), body.to_string(), body.to_lowercase());
        let texts = vec![text("a", "Kot\npies\nkot"), text("b", "nic"), text("c", "KOT")];
        let hits = find(&texts, "kot");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].1.iter().map(|h| h.0).collect::<Vec<_>>(), vec![0, 2]);
    }
}
