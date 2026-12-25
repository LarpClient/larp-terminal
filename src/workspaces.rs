//! Kilka projektów naraz: karty, przełączanie i podgląd wszystkich asystentów.
//!
//! Aktywny projekt leży w polach `App`; pozostałe czekają tu z całym swoim stanem,
//! a ich asystenci pracują dalej w tle.

use crate::build::Build;
use crate::project::Project;
use crate::session::Session;
use crate::{editor::Document, fx, name_of, sidebar, theme, App, Change};
use eframe::egui::{self, Color32, RichText, Sense, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct Parked {
    pub project: Project,
    pub docs: Vec<Document>,
    pub active: usize,
    pub terminals: Vec<Session>,
    pub active_term: usize,
    pub history: Vec<Change>,
    pub last_seen: HashMap<PathBuf, String>,
    pub expanded: HashSet<PathBuf>,
    pub dir_cache: sidebar::DirCache,
    pub quiet: Vec<(PathBuf, Instant)>,
    pub build: Build,
    /// Asystent skończył, a jeszcze tu nie zajrzano.
    pub done: bool,
}

impl App {
    fn swap(&mut self, other: &mut Parked) {
        std::mem::swap(&mut self.project, &mut other.project);
        std::mem::swap(&mut self.docs, &mut other.docs);
        std::mem::swap(&mut self.active, &mut other.active);
        std::mem::swap(&mut self.terminals, &mut other.terminals);
        std::mem::swap(&mut self.active_term, &mut other.active_term);
        std::mem::swap(&mut self.history, &mut other.history);
        std::mem::swap(&mut self.last_seen, &mut other.last_seen);
        std::mem::swap(&mut self.expanded, &mut other.expanded);
        std::mem::swap(&mut self.dir_cache, &mut other.dir_cache);
        std::mem::swap(&mut self.quiet, &mut other.quiet);
        std::mem::swap(&mut self.build, &mut other.build);
    }

    /// Pokazuje projekt: z kart, a jeśli go tam nie ma, otwiera nową.
    pub fn open_folder(&mut self, ctx: &egui::Context, root: PathBuf) {
        self.overview = false;
        self.remember(&root);
        if root == self.project.root {
            return;
        }
        self.remember_tabs(true);
        self.extras.split = None;
        let mut fresh = false;
        let mut next = match self.parked.iter().position(|p| p.project.root == root) {
            Some(i) => self.parked.remove(i),
            None => {
                self.tabs.push(root.clone());
                fresh = true;
                Parked {
                    project: Project::open(ctx, root),
                    docs: Vec::new(),
                    active: 0,
                    terminals: Vec::new(),
                    active_term: 0,
                    history: Vec::new(),
                    last_seen: HashMap::new(),
                    expanded: HashSet::new(),
                    dir_cache: Default::default(),
                    quiet: Vec::new(),
                    build: Build::default(),
                    done: false,
                }
            }
        };
        self.swap(&mut next);
        next.done = false;
        self.parked.push(next);
        if let Some(t) = self.terminals.get_mut(self.active_term) {
            t.focus();
        }
        self.confirm_revert = None;
        self.find = None;
        self.closing = None;
        self.commit_text.clear();
        self.checker.found.lock().unwrap().clear();
        if fresh {
            self.restore_tabs();
        }
        self.home = self.terminals.is_empty();
        self.status = format!("Projekt: {}", name_of(&self.project.root));
    }

    fn close_project(&mut self, ctx: &egui::Context, root: &Path) {
        if self.tabs.len() < 2 {
            return;
        }
        let dirty = if self.project.root == root {
            self.docs.iter().any(Document::dirty)
        } else {
            self.parked.iter().any(|p| p.project.root == root && p.docs.iter().any(Document::dirty))
        };
        if dirty {
            self.status = "W tym projekcie są niezapisane pliki (Ctrl+S).".into();
            return;
        }
        if self.project.root == root {
            let other = self.tabs.iter().find(|t| *t != root).cloned();
            if let Some(other) = other {
                self.open_folder(ctx, other);
            }
        }
        self.parked.retain(|p| p.project.root != root);
        self.tabs.retain(|t| t != root);
        self.confirm_close = None;
    }

    /// (liczba działających asystentów, czy któryś teraz pracuje, czy skończył)
    fn tab_state(&mut self, root: &Path) -> (usize, bool, bool) {
        let (terminals, done) = if self.project.root == root {
            (&mut self.terminals, false)
        } else {
            match self.parked.iter_mut().find(|p| p.project.root == root) {
                Some(p) => (&mut p.terminals, p.done),
                None => return (0, false, false),
            }
        };
        let mut alive = 0;
        let mut busy = false;
        for t in terminals {
            if !t.exited() {
                alive += 1;
                busy |= t.busy();
            }
        }
        (alive, busy, done)
    }

    pub fn project_tabs(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        let mut close = None;
        for root in self.tabs.clone() {
            let (alive, busy, done) = self.tab_state(&root);
            let current = !self.overview && root == self.project.root;
            let confirm = self.confirm_close.as_ref() == Some(&root);
            let label = if confirm { "Zamknąć?".to_string() } else { name_of(&root) };
            let dot = if busy {
                theme::CHANGED
            } else if done {
                theme::ADDED
            } else if alive > 0 {
                theme::FOLDER
            } else {
                Color32::from_gray(110)
            };
            let (response, closed) = fx::tab(ui, &label, current, dot, busy, self.tabs.len() > 1);
            if closed || response.middle_clicked() {
                if alive == 0 || confirm {
                    close = Some(root.clone());
                } else {
                    self.confirm_close = Some(root.clone());
                }
            } else if response.clicked() {
                open = Some(root.clone());
            }
            response.on_hover_text(root.to_string_lossy());
        }
        if let Some(root) = open {
            self.confirm_close = None;
            self.open_folder(ui.ctx(), root);
        }
        if let Some(root) = close {
            self.close_project(ui.ctx(), &root);
        }
    }

    /// Siatka wszystkich asystentów ze wszystkich projektów; można w nich od razu pisać.
    pub fn overview_panel(&mut self, ui: &mut egui::Ui) {
        let here = name_of(&self.project.root);
        let mut cells: Vec<(PathBuf, String, &mut Session)> = Vec::new();
        for t in &mut self.terminals {
            cells.push((self.project.root.clone(), format!("{here}  ·  {}", t.title), t));
        }
        for p in &mut self.parked {
            let name = name_of(&p.project.root);
            for t in &mut p.terminals {
                cells.push((p.project.root.clone(), format!("{name}  ·  {}", t.title), t));
            }
        }
        if cells.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("Nie ma jeszcze żadnych asystentów.\nOtwórz projekt, uruchom asystenta i wróć tutaj.")
                        .color(theme::MUTED),
                );
            });
            return;
        }
        let mut open = None;
        let area = ui.available_rect_before_wrap();
        let n = cells.len();
        let columns = ((n as f32).sqrt().ceil() as usize).clamp(1, ((area.width() / 420.0) as usize).max(1));
        let rows = n.div_ceil(columns);
        let cell = Vec2::new(area.width() / columns as f32, area.height() / rows as f32);
        for (i, (root, title, terminal)) in cells.into_iter().enumerate() {
            let min = area.min + Vec2::new((i % columns) as f32 * cell.x, (i / columns) as f32 * cell.y);
            let rect = egui::Rect::from_min_size(min, cell).shrink(4.0);
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("all", i)).max_rect(rect));
            let header = child.add(egui::Label::new(RichText::new(title).size(12.5).strong()).sense(Sense::click()));
            if header.on_hover_text("Przejdź do tego projektu").clicked() {
                open = Some(root);
            }
            terminal.ui(&mut child, &self.agents);
        }
        if let Some(root) = open {
            self.open_folder(ui.ctx(), root);
        }
    }
}
