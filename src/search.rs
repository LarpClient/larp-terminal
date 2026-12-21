//! Okienko wyszukiwania: po nazwie pliku (Ctrl+P) i po treści (Ctrl+Shift+F).

use crate::project::{read_text, skipped};
use crate::theme;
use eframe::egui::{self, Key, RichText};
use std::path::{Path, PathBuf};

const MAX_RESULTS: usize = 60;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Files,
    Text,
}

struct Hit {
    path: PathBuf,
    line: Option<(usize, String)>,
}

const MAX_TEXT: usize = 32 * 1024 * 1024;

fn load(files: &[PathBuf]) -> Vec<(PathBuf, String, String)> {
    let mut total = 0;
    let mut out = Vec::new();
    for path in files {
        if total > MAX_TEXT {
            break;
        }
        if let Some(text) = read_text(path) {
            total += text.len();
            let lower = text.to_lowercase();
            out.push((path.clone(), text, lower));
        }
    }
    out
}

pub struct Search {
    mode: Mode,
    query: String,
    searched: String,
    files: Vec<PathBuf>,
    /// Treść plików wczytana raz: (ścieżka, oryginał, małymi literami).
    texts: Option<Vec<(PathBuf, String, String)>>,
    hits: Vec<Hit>,
    selected: usize,
}

pub enum Outcome {
    Keep,
    Close,
    /// Plik i ewentualnie numer linii (od 0).
    Open(PathBuf, Option<usize>),
}

impl Search {
    pub fn new(root: &Path, mode: Mode) -> Self {
        let files = ignore::WalkBuilder::new(root)
            .hidden(false)
            .filter_entry(|e| !skipped(&e.file_name().to_string_lossy()))
            .build()
            .flatten()
            .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
            .take(8000)
            .map(|e| e.into_path())
            .collect();
        let mut s = Self { mode, query: String::new(), searched: String::new(), files, texts: None, hits: Vec::new(), selected: 0 };
        s.run();
        s
    }

    fn run(&mut self) {
        self.searched = self.query.clone();
        self.selected = 0;
        self.hits.clear();
        let needle = self.query.to_lowercase();
        match self.mode {
            Mode::Files => {
                for path in &self.files {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                    if name.contains(&needle) {
                        self.hits.push(Hit { path: path.clone(), line: None });
                        if self.hits.len() >= MAX_RESULTS {
                            break;
                        }
                    }
                }
            }
            Mode::Text => {
                if needle.chars().count() < 2 {
                    return;
                }
                let files = &self.files;
                let texts = self.texts.get_or_insert_with(|| load(files));
                'files: for (path, text, lower) in texts.iter() {
                    for (i, (line, low)) in text.lines().zip(lower.lines()).enumerate() {
                        if low.contains(&needle) {
                            let short: String = line.trim().chars().take(90).collect();
                            self.hits.push(Hit { path: path.clone(), line: Some((i, short)) });
                            if self.hits.len() >= MAX_RESULTS {
                                break 'files;
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, root: &Path) -> Outcome {
        let mut outcome = Outcome::Keep;
        let title = if self.mode == Mode::Files { "Znajdź plik" } else { "Szukaj w plikach" };
        let modal = egui::Modal::new(egui::Id::NULL.with("search")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.label(RichText::new(title).size(17.0).strong());
            let hint = if self.mode == Mode::Files { "nazwa pliku…" } else { "czego szukasz (min. 2 litery)…" };
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.query).hint_text(hint).desired_width(f32::INFINITY),
            );
            edit.request_focus();
            if self.query != self.searched {
                self.run();
            }
            let (up, down, enter) = ui.input(|i| {
                (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::Enter))
            });
            if down {
                self.selected = (self.selected + 1).min(self.hits.len().saturating_sub(1));
            }
            if up {
                self.selected = self.selected.saturating_sub(1);
            }
            egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, hit) in self.hits.iter().enumerate() {
                    let rel = hit.path.strip_prefix(root).unwrap_or(&hit.path).to_string_lossy();
                    let text = match &hit.line {
                        Some((n, line)) => format!("{rel}:{}   {line}", n + 1),
                        None => rel.into_owned(),
                    };
                    let (color, _) = theme::file_style(&hit.path.to_string_lossy());
                    let row = ui.selectable_label(i == self.selected, RichText::new(text).color(color));
                    if (up || down) && i == self.selected {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() || (enter && i == self.selected) {
                        outcome = Outcome::Open(hit.path.clone(), hit.line.as_ref().map(|l| l.0));
                    }
                }
                if self.hits.is_empty() && !self.query.is_empty() {
                    ui.colored_label(theme::MUTED, "Nic nie znaleziono.");
                }
            });
        });
        if modal.should_close() && matches!(outcome, Outcome::Keep) {
            outcome = Outcome::Close;
        }
        outcome
    }
}
