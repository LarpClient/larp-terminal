//! Lewy panel IDE: drzewo plików, szukanie, zmiany z Gitem, spis pliku i rozmowy.

use crate::files::{self, Action};
use crate::git;
use crate::project::{self, Project};
use crate::theme::{self, Icon};
use crate::topbar::{self, icon_button};
use crate::{name_of, App};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, RichText, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Files,
    Search,
    Changes,
    Outline,
    Chats,
    Tasks,
}

impl Side {
    fn title(self) -> &'static str {
        match self {
            Side::Files => "PLIKI",
            Side::Search => "SZUKAJ",
            Side::Changes => "ZMIANY",
            Side::Outline => "SPIS PLIKU",
            Side::Chats => "CZATY",
            Side::Tasks => "ZADANIA",
        }
    }
}

/// Litera i kolor stanu pliku w Gicie.
fn mark(letter: char) -> Color32 {
    match letter {
        'U' | 'A' => theme::ADDED,
        'D' => theme::REMOVED,
        'R' => theme::FOLDER,
        _ => theme::CHANGED,
    }
}

fn letter_at(ui: &egui::Ui, row: &egui::Response, letter: char) {
    let right = ui.clip_rect().right().min(row.rect.right());
    ui.painter().text(
        egui::pos2(right - 9.0, row.rect.center().y),
        Align2::CENTER_CENTER,
        letter,
        FontId::monospace(12.0),
        mark(letter),
    );
}

impl App {
    pub fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.label(RichText::new(self.side.title()).size(11.5).strong().color(theme::MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if self.side == Side::Files {
                    let root = self.project.root.clone();
                    if icon_button(ui, topbar::Icon::Collapse, false, theme::MUTED, "Zwiń foldery").clicked() {
                        self.expanded.clear();
                    }
                    if icon_button(ui, topbar::Icon::NewFolder, false, theme::MUTED, "Nowy folder").clicked() {
                        self.file_action(ui.ctx(), Action::NewFolder, root.clone());
                    }
                    if icon_button(ui, topbar::Icon::NewFile, false, theme::MUTED, "Nowy plik (Ctrl+N)").clicked() {
                        self.file_action(ui.ctx(), Action::NewFile, root);
                    }
                }
                if self.side == Side::Changes
                    && icon_button(ui, topbar::Icon::Refresh, false, theme::MUTED, "Odśwież").clicked()
                {
                    self.project.git.stale();
                }
            });
        });
        ui.add_space(2.0);
        match self.side {
            Side::Files => self.files_view(ui),
            Side::Search => {
                if let Some((path, line)) = self.search.ui(ui, &self.project.root) {
                    self.open_file(&path);
                    let query = self.search.query.clone();
                    if let Some(doc) = self.docs.get_mut(self.active) {
                        doc.go_to(line);
                        // zaznaczamy samo trafienie, żeby było je widać
                        let start = crate::edit::index_of(&doc.text, line, 0);
                        if let Some(found) = crate::edit::find_all(&doc.text, &query).into_iter().find(|m| m.0 >= start) {
                            doc.select = Some(found);
                        }
                    }
                }
            }
            Side::Changes => self.changes_view(ui),
            Side::Outline => self.outline_view(ui),
            Side::Chats => self.nav_panel(ui),
            Side::Tasks => self.tasks_view(ui),
        }
    }

    fn files_view(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        let mut action = None;
        let can_paste = self.clipboard.is_some();
        let current = self.docs.get(self.active).map(|d| d.path.clone());
        // po przejściu na inny plik rozwijamy drzewo do niego
        if current != self.revealed {
            if let Some(path) = &current {
                let root = self.project.root.clone();
                for parent in path.ancestors().skip(1).take_while(|p| *p != root) {
                    if parent.starts_with(&root) {
                        self.expanded.insert(parent.to_path_buf());
                    }
                }
            }
            self.revealed = current.clone();
        }
        egui::ScrollArea::both().id_salt("tree").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let root = self.project.root.clone();
            let title = egui::Label::new(RichText::new(name_of(&root)).size(13.0).strong()).sense(egui::Sense::click());
            files::menu(&ui.add(title), &root, true, can_paste, &mut action);
            let git = self.project.git.state.lock().unwrap();
            let mut view = TreeView {
                project: &self.project,
                git: &git,
                current: current.as_deref(),
                expanded: &mut self.expanded,
                open: &mut open,
                can_paste,
                action: &mut action,
                cache: &mut self.dir_cache,
            };
            view.folder(ui, &root, 0);
            // puste miejsce pod drzewem też ma menu
            let rest = ui.allocate_response(ui.available_size().max(Vec2::new(0.0, 40.0)), egui::Sense::click());
            files::menu(&rest, &root, true, can_paste, &mut action);
        });
        if let Some((action, path)) = action {
            // głównego folderu projektu nie ruszamy z tego menu
            let root = path == self.project.root;
            let safe = matches!(action, Action::Reveal | Action::Paste | Action::CopyPath | Action::NewFile | Action::NewFolder);
            if !root || safe {
                self.file_action(ui.ctx(), action, path);
            }
        }
        if let Some(path) = open {
            self.open_file(&path);
        }
    }

    fn changes_view(&mut self, ui: &mut egui::Ui) {
        let current = self.docs.get(self.active).map(|d| d.path.clone());
        let root = self.project.root.clone();
        let (repo, branch, files, note) = {
            let state = self.project.git.state.lock().unwrap();
            let files: Vec<(PathBuf, char)> = state.files.iter().map(|(p, c)| (p.clone(), *c)).collect();
            (state.repo, state.branch.clone(), files, state.note.clone())
        };
        let busy = self.project.git.busy();
        let mut open_git = None;
        let mut open_session = None;
        egui::ScrollArea::vertical().id_salt("changes").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            self.points_view(ui);
            ui.add_space(10.0);
            if repo {
                ui.label(RichText::new(format!("Gałąź: {branch}")).size(12.5).color(theme::MUTED));
                if !files.is_empty() {
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.commit_text)
                            .id_salt("commit-message")
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .hint_text("Co się zmieniło? (opis wersji)"),
                    );
                    let ready = !self.commit_text.trim().is_empty() && !busy;
                    let save = ui.add_enabled_ui(ready, |ui| theme::primary(ui, "Zapisz wersję (commit)")).inner;
                    if save.on_hover_text("Zapisuje wszystkie poniższe pliki jako nową wersję w Gicie").clicked() {
                        if self.docs.iter().any(crate::editor::Document::dirty) {
                            self.status = "Najpierw zapisz otwarte pliki (Ctrl+Shift+S).".into();
                        } else {
                            let message = std::mem::take(&mut self.commit_text);
                            self.project.git.commit(ui.ctx(), &root, message.trim().to_string());
                        }
                    }
                }
                if let Some((ok, text)) = &note {
                    ui.colored_label(if *ok { theme::ADDED } else { theme::REMOVED }, text);
                }
                ui.add_space(6.0);
                theme::heading(ui, &format!("NIEZAPISANE W GICIE ({})", files.len()));
                if files.is_empty() {
                    ui.colored_label(theme::MUTED, "Wszystko zapisane.");
                }
                for (path, letter) in files.iter().take(300) {
                    let selected = current.as_ref() == Some(path);
                    let rel = path.strip_prefix(&root).unwrap_or(path).to_string_lossy();
                    let row = theme::row(ui, 0, &name_of(path), Icon::File, selected, false);
                    letter_at(ui, &row, *letter);
                    if row.on_hover_text(rel).clicked() {
                        open_git = Some(path.clone());
                    }
                }
                ui.add_space(10.0);
            }
            theme::heading(ui, &format!("OD OTWARCIA FOLDERU ({})", self.project.changed.len()));
            if self.project.changed.is_empty() {
                ui.colored_label(theme::MUTED, "Jeszcze nic się nie zmieniło.");
            }
            for path in &self.project.changed {
                let selected = current.as_ref() == Some(path);
                let rel = path.strip_prefix(&root).unwrap_or(path);
                if theme::row(ui, 0, &name_of(path), Icon::File, selected, true)
                    .on_hover_text(rel.to_string_lossy())
                    .clicked()
                {
                    open_session = Some(path.clone());
                }
            }
            if !self.history.is_empty() {
                ui.add_space(10.0);
                egui::CollapsingHeader::new(RichText::new("HISTORIA").size(12.0).strong().color(theme::MUTED))
                    .id_salt("history")
                    .show(ui, |ui| {
                        for entry in self.history.iter().rev() {
                            let selected = current.as_ref() == Some(&entry.path);
                            if theme::row(ui, 0, &name_of(&entry.path), Icon::File, selected, false).clicked() {
                                open_session = Some(entry.path.clone());
                            }
                            ui.horizontal(|ui| {
                                ui.add_space(20.0);
                                let small = |t: String| RichText::new(t).size(11.5);
                                ui.label(small(format!("+{}", entry.added)).color(theme::ADDED));
                                ui.label(small(format!("−{}", entry.removed)).color(theme::REMOVED));
                                ui.label(small(ago(entry.at.elapsed().as_secs())).color(theme::MUTED));
                            });
                        }
                    });
            }
        });
        if let Some(path) = open_git {
            // różnica względem ostatniej zapisanej wersji, nie względem otwarcia folderu
            let base = git::head_text(&root, &path);
            self.open_file(&path);
            if let Some(doc) = self.docs.get_mut(self.active)
                && doc.path == path
                && doc.picture.is_none()
            {
                doc.set_base(&base);
                doc.show_diff = true;
                doc.preview = false;
                doc.diff_jump = doc.hunks().first().copied();
            }
        }
        if let Some(path) = open_session {
            self.open_file(&path);
            if let Some(doc) = self.docs.get_mut(self.active)
                && doc.picture.is_none()
            {
                doc.show_diff = true;
                doc.diff_jump = doc.hunks().first().copied();
            }
        }
    }

    fn outline_view(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            ui.colored_label(theme::MUTED, "Otwórz plik, a tu pojawią się jego funkcje i nagłówki.");
            return;
        };
        if doc.symbols.is_empty() {
            ui.colored_label(theme::MUTED, "W tym pliku nie widzę funkcji ani nagłówków.");
            return;
        }
        // ostatnia pozycja przed kursorem to miejsce, w którym jesteśmy
        let here = doc.symbols.iter().rposition(|s| s.line <= doc.cursor.0);
        let mut go = None;
        egui::ScrollArea::both().id_salt("outline").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (i, symbol) in doc.symbols.iter().enumerate() {
                let (rect, row) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), egui::Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let painter = ui.painter();
                if here == Some(i) || row.hovered() {
                    painter.rect_filled(rect, 6.0, if here == Some(i) { theme::HOVER } else { theme::SURFACE });
                }
                let x = rect.left() + 8.0 + symbol.depth as f32 * 14.0;
                let (glyph, color) = match symbol.kind {
                    'f' => ("ƒ", Color32::from_rgb(190, 140, 255)),
                    'T' => ("T", theme::CHANGED),
                    _ => ("#", theme::FOLDER),
                };
                painter.text(egui::pos2(x + 5.0, rect.center().y), Align2::CENTER_CENTER, glyph, FontId::monospace(13.0), color);
                painter.text(
                    egui::pos2(x + 18.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    &symbol.name,
                    FontId::proportional(13.5),
                    theme::TEXT,
                );
                if row.on_hover_text(format!("linia {}", symbol.line + 1)).clicked() {
                    go = Some(symbol.line);
                }
            }
        });
        if let Some(line) = go {
            doc.go_to(line);
        }
    }
}

fn ago(secs: u64) -> String {
    match secs {
        0..=59 => "przed chwilą".into(),
        60..=3599 => format!("{} min temu", secs / 60),
        _ => format!("{} godz. temu", secs / 3600),
    }
}

/// (czy plik, nazwa, ścieżka)
type Entries = Arc<Vec<(bool, String, PathBuf)>>;
pub type DirCache = HashMap<PathBuf, (Instant, Entries)>;

fn list(dir: &Path) -> Vec<(bool, String, PathBuf)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut entries: Vec<(bool, String, PathBuf)> = read
        .flatten()
        .map(|e| {
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            (!is_dir, e.file_name().to_string_lossy().into_owned(), e.path())
        })
        .filter(|(is_file, name, path)| {
            if *is_file {
                !crate::settings::is_own(path)
            } else {
                !project::skipped(name)
            }
        })
        .collect();
    entries.sort_by_key(|(is_file, name, _)| (*is_file, name.to_lowercase()));
    entries
}

struct TreeView<'a> {
    project: &'a Project,
    git: &'a git::State,
    current: Option<&'a Path>,
    expanded: &'a mut HashSet<PathBuf>,
    open: &'a mut Option<PathBuf>,
    can_paste: bool,
    action: &'a mut Option<(Action, PathBuf)>,
    cache: &'a mut DirCache,
}

impl TreeView<'_> {
    fn folder(&mut self, ui: &mut egui::Ui, dir: &Path, depth: usize) {
        let fresh = self.cache.get(dir).is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(1));
        if !fresh {
            self.cache.insert(dir.to_path_buf(), (Instant::now(), Arc::new(list(dir))));
        }
        let entries = self.cache[dir].1.clone();
        for (is_file, name, path) in entries.iter().cloned() {
            if is_file {
                let letter = self.git.files.get(&path).copied();
                let changed = letter.is_none() && self.project.changed.contains(&path);
                let selected = self.current == Some(path.as_path());
                let row = theme::row(ui, depth, &name, Icon::File, selected, changed);
                if let Some(letter) = letter {
                    letter_at(ui, &row, letter);
                }
                files::menu(&row, &path, false, self.can_paste, self.action);
                if row.clicked() {
                    *self.open = Some(path);
                }
            } else {
                let is_open = self.expanded.contains(&path);
                let changed = !is_open
                    && (self.project.changed.iter().any(|c| c.starts_with(&path))
                        || self.git.files.keys().any(|c| c.starts_with(&path)));
                let row = theme::row(ui, depth, &name, Icon::Folder(is_open), false, changed);
                files::menu(&row, &path, true, self.can_paste, self.action);
                if row.clicked() {
                    if is_open {
                        self.expanded.remove(&path);
                    } else {
                        self.expanded.insert(path.clone());
                    }
                }
                if is_open {
                    self.folder(ui, &path, depth + 1);
                }
            }
        }
    }
}
