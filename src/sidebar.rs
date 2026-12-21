//! Lewy panel: drzewo plików, zmienione pliki i historia zmian.

use crate::files::{self, Action};
use crate::fx;
use crate::project::{self, Project};
use crate::theme::{self, Icon};
use crate::{name_of, App};
use eframe::egui::{self, RichText};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Files,
    Changes,
    History,
}

impl App {
    pub fn sidebar(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        let mut action = None;
        let can_paste = self.clipboard.is_some();
        let mut from_changes = false;
        let current = self.docs.get(self.active).map(|d| d.path.clone());
        let count = self.project.changed.len();
        let changes = if count == 0 { "Zmiany".to_string() } else { format!("Zmiany {count}") };
        fx::segmented(
            ui,
            &mut self.side_tab,
            &[(Tab::Files, "Pliki".into()), (Tab::Changes, changes), (Tab::History, "Historia".into())],
        );
        ui.add_space(4.0);

        egui::ScrollArea::both().id_salt(self.side_tab as u8).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            match self.side_tab {
                Tab::Files => {
                    let root = self.project.root.clone();
                    let title = egui::Label::new(
                        RichText::new(name_of(&root).to_uppercase()).size(12.0).color(theme::MUTED).strong(),
                    )
                    .sense(egui::Sense::click());
                    files::menu(&ui.add(title), &root, can_paste, &mut action);
                    let mut view = TreeView {
                        project: &self.project,
                        current: current.as_deref(),
                        expanded: &mut self.expanded,
                        open: &mut open,
                        can_paste,
                        action: &mut action,
                        cache: &mut self.dir_cache,
                    };
                    view.folder(ui, &root, 0);
                }
                Tab::Changes => {
                    if self.project.changed.is_empty() {
                        ui.colored_label(theme::MUTED, "Jeszcze nic się nie zmieniło.");
                    }
                    for path in &self.project.changed {
                        let selected = current.as_ref() == Some(path);
                        let rel = path.strip_prefix(&self.project.root).unwrap_or(path);
                        if theme::row(ui, 0, &name_of(path), Icon::File, selected, true)
                            .on_hover_text(rel.to_string_lossy())
                            .clicked()
                        {
                            open = Some(path.clone());
                            from_changes = true;
                        }
                    }
                }
                Tab::History => {
                    if self.history.is_empty() {
                        ui.colored_label(theme::MUTED, "Tu pojawi się, co i kiedy się zmieniało.");
                    }
                    for entry in self.history.iter().rev() {
                        let selected = current.as_ref() == Some(&entry.path);
                        if theme::row(ui, 0, &name_of(&entry.path), Icon::File, selected, false).clicked() {
                            open = Some(entry.path.clone());
                            from_changes = true;
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(44.0);
                            let small = |t: String| RichText::new(t).size(11.5);
                            ui.label(small(format!("+{}", entry.added)).color(theme::ADDED));
                            ui.label(small(format!("−{}", entry.removed)).color(theme::REMOVED));
                            ui.label(small(ago(entry.at.elapsed().as_secs())).color(theme::MUTED));
                        });
                    }
                }
            }
        });
        if let Some((action, path)) = action {
            // głównego folderu projektu nie ruszamy z tego menu
            let root = path == self.project.root;
            if !root || matches!(action, Action::Reveal | Action::Paste | Action::CopyPath) {
                self.file_action(ui.ctx(), action, path);
            }
        }
        if let Some(path) = open {
            self.open_file(&path);
            if let (true, Some(doc)) = (from_changes, self.docs.get_mut(self.active)) {
                doc.show_diff = true;
                doc.diff_jump = doc.hunks().first().copied();
            }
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
                let changed = self.project.changed.contains(&path);
                let selected = self.current == Some(path.as_path());
                let row = theme::row(ui, depth, &name, Icon::File, selected, changed);
                files::menu(&row, &path, self.can_paste, self.action);
                if row.clicked() {
                    *self.open = Some(path);
                }
            } else {
                let is_open = self.expanded.contains(&path);
                let changed = !is_open && self.project.changed.iter().any(|c| c.starts_with(&path));
                let row = theme::row(ui, depth, &name, Icon::Folder(is_open), false, changed);
                files::menu(&row, &path, self.can_paste, self.action);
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
