//! Zadania, punkty cofania, błędy, „popraw to”, podpowiedzi, drugi edytor i pamięć kart.

use crate::ai;
use crate::checkpoint;
use crate::disk::{self, Tabs};
use crate::editor::{self, code_view, Ghost, Look};
use crate::review::Review;
use crate::theme;
use crate::topbar::Icon;
use crate::{fx, name_of, App};
use eframe::egui::{self, Align, Key, Layout, RichText};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Task {
    pub text: String,
    /// Który asystent i model; puste = ten z ekranu nowej rozmowy.
    pub agent: String,
    pub model: Option<String>,
    pub done: bool,
}

/// Kawałek pliku wysłany do poprawienia.
struct Target {
    path: PathBuf,
    first: usize,
    old: String,
}

#[derive(Default)]
pub struct Extras {
    pub tasks: BTreeMap<String, Vec<Task>>,
    new_task: String,
    ideas: Option<(ai::Job, String)>,
    tabs: disk::AllTabs,
    tabs_looked: Option<Instant>,
    /// Plik -> wersja, którą już sprawdziliśmy.
    checked: HashMap<PathBuf, u64>,
    /// Polecenie do „popraw to”, gdy okienko jest otwarte.
    pub ask: Option<String>,
    fixing: Option<(ai::Job, Target)>,
    review: Option<(Target, Review)>,
    suggesting: Option<(ai::Job, PathBuf, u64, usize)>,
    pub split: Option<PathBuf>,
    /// Gdzie w tej klatce ma stać podgląd strony.
    pub preview_at: Option<(PathBuf, egui::Rect)>,
    points: Vec<checkpoint::Point>,
    points_of: PathBuf,
    points_at: Option<Instant>,
    confirm_point: Option<u64>,
}

impl Extras {
    pub fn load() -> Self {
        Self { tasks: disk::load("tasks.json"), tabs: disk::load("tabs.json"), ..Default::default() }
    }
}

/// Temat rozmowy, po którym poznajemy, którego zadania dotyczy.
fn topic(text: &str) -> String {
    text.lines().next().unwrap_or_default().chars().take(60).collect()
}

fn ago(at: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match now.saturating_sub(at) {
        s @ 0..=59 => format!("{s} s temu"),
        s @ 60..=3599 => format!("{} min temu", s / 60),
        s @ 3600..=86_399 => format!("{} godz. temu", s / 3600),
        s => format!("{} dni temu", s / 86_400),
    }
}

impl App {
    fn key(&self) -> String {
        self.project.root.to_string_lossy().into_owned()
    }

    // ---------- karty po ponownym uruchomieniu ----------

    pub fn restore_tabs(&mut self) {
        let Some(tabs) = self.extras.tabs.get(&self.key()).cloned() else { return };
        for (path, line) in &tabs.files {
            if path.is_file() {
                self.open_file(path);
                if let Some(doc) = self.docs.iter_mut().find(|d| &d.path == path)
                    && doc.picture.is_none()
                    && *line > 0
                {
                    doc.go_to(*line);
                    doc.focus = false;
                }
            }
        }
        self.active = tabs.active.min(self.docs.len().saturating_sub(1));
    }

    /// Zapisuje układ kart, gdy się zmienił (sprawdza co 2 s).
    pub fn remember_tabs(&mut self, now: bool) {
        if !now && self.extras.tabs_looked.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.extras.tabs_looked = Some(Instant::now());
        let tabs = Tabs {
            files: self.docs.iter().filter(|d| !d.deleted).map(|d| (d.path.clone(), d.cursor.0)).collect(),
            active: self.active,
        };
        let key = self.key();
        if self.extras.tabs.get(&key) != Some(&tabs) {
            self.extras.tabs.insert(key, tabs);
            disk::save("tabs.json", &self.extras.tabs);
        }
    }

    // ---------- zadania ----------

    fn save_tasks(&self) {
        disk::save("tasks.json", &self.extras.tasks);
    }

    /// Nowa rozmowa z tym zadaniem u wybranego asystenta.
    fn start_task(&mut self, ctx: &egui::Context, task: &Task) {
        let index = self.agents.iter().position(|a| a.name == task.agent).unwrap_or(self.pick);
        let Some(agent) = self.agents.get_mut(index) else {
            self.status = "Nie mam żadnego asystenta, któremu można to dać.".into();
            return;
        };
        let before = std::mem::replace(&mut agent.selected, task.model.clone());
        // zadanie robi jeden wybrany model, nie cały zespół projektu
        let team = self.settings.teams.remove(&self.key());
        self.launch(ctx, index, Some(topic(&task.text)), Some(task.text.clone()), None);
        if let Some(team) = team {
            self.settings.teams.insert(self.key(), team);
        }
        self.agents[index].selected = before;
        self.show_chat = true;
    }

    pub fn tasks_view(&mut self, ui: &mut egui::Ui) {
        let key = self.key();
        self.poll_ideas();
        let add = ui.add(
            egui::TextEdit::multiline(&mut self.extras.new_task)
                .id_salt("new-task")
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("Co jest jeszcze do zrobienia?"),
        );
        let enter = add.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Enter));
        let mut start: Vec<usize> = Vec::new();
        ui.horizontal(|ui| {
            let ready = !self.extras.new_task.trim().is_empty();
            let clicked = ui.add_enabled_ui(ready, |ui| theme::primary(ui, "Dodaj")).inner.clicked();
            if ready && (clicked || enter) {
                let text = std::mem::take(&mut self.extras.new_task).trim().to_string();
                self.extras.tasks.entry(key.clone()).or_default().push(Task { text, ..Default::default() });
                self.save_tasks();
            }
            if self.extras.ideas.is_some() {
                ui.spinner();
                if fx::button(ui, "Przerwij").clicked() {
                    self.extras.ideas = None;
                }
            } else if fx::button(ui, "Pomysły od AI").on_hover_text("AI proponuje, co jeszcze zrobić (zużywa limit)").clicked() {
                self.ask_ideas(ui.ctx());
            }
        });
        let mut list = self.extras.tasks.get(&key).cloned().unwrap_or_default();
        let mut changed = false;
        let mut remove = None;
        egui::ScrollArea::vertical().id_salt("tasks").auto_shrink([false, false]).show(ui, |ui| {
            if list.is_empty() {
                ui.colored_label(theme::MUTED, "Dopisz zadanie i wybierz, który AI ma je zrobić.");
            } else if fx::button(ui, "Start wszystkich przydzielonych").clicked() {
                start = (0..list.len()).filter(|&i| !list[i].done && !list[i].agent.is_empty()).collect();
                if start.is_empty() {
                    self.status = "Najpierw przydziel zadaniom asystentów.".into();
                }
            }
            for (i, task) in list.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    egui::Frame::new().fill(theme::BG).stroke((1.0, theme::edge())).corner_radius(9.0).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            changed |= ui.checkbox(&mut task.done, "").changed();
                            let text = RichText::new(&task.text).color(if task.done { theme::MUTED } else { theme::TEXT });
                            ui.add(egui::Label::new(if task.done { text.strikethrough() } else { text }).wrap());
                        });
                        let running = self.terminals.iter().find(|t| t.topic.as_deref() == Some(topic(&task.text).as_str()));
                        if let Some(session) = running {
                            let (label, color) = if session.asking() {
                                ("czeka na Twoją zgodę", theme::CHANGED)
                            } else if session.busy() {
                                ("pracuje…", theme::accent())
                            } else {
                                ("skończył, sprawdź", theme::ADDED)
                            };
                            ui.label(RichText::new(label).size(12.0).color(color));
                        }
                        ui.horizontal_wrapped(|ui| {
                            let name = if task.agent.is_empty() {
                                "Kto? ▾".to_string()
                            } else {
                                format!("{} ▾", crate::picker::pretty(&task.agent, task.model.as_deref()).0)
                            };
                            let pick = fx::button(ui, name);
                            if let Some((index, model)) =
                                crate::talk_view::model_menu(&pick, &self.agents, &mut self.model_filter)
                            {
                                task.agent = self.agents[index].name.into();
                                task.model = model;
                                changed = true;
                            }
                            if !task.done && fx::button(ui, "Start").clicked() {
                                start.push(i);
                            }
                            if fx::button(ui, "×").on_hover_text("Usuń z listy").clicked() {
                                remove = Some(i);
                            }
                        });
                    });
                });
            }
        });
        if let Some(i) = remove {
            list.remove(i);
            changed = true;
        }
        if changed {
            self.extras.tasks.insert(key, list.clone());
            self.save_tasks();
        }
        for i in start {
            if let Some(task) = list.get(i).cloned() {
                self.start_task(ui.ctx(), &task);
            }
        }
    }

    fn ask_ideas(&mut self, ctx: &egui::Context) {
        let Some(agent) = self.agents.get(self.pick) else { return };
        let files: Vec<String> =
            crate::palette::project_files(&self.project.root).into_iter().take(150).map(|f| f.0).collect();
        let prompt = format!(
            "Projekt „{}”. Pliki:\n{}\n\nZaproponuj 5 konkretnych, małych rzeczy do zrobienia w tym projekcie. \
             Odpowiedz po polsku, każda w osobnej linii, bez numerów i bez wstępu.",
            name_of(&self.project.root),
            files.join("\n")
        );
        let job = ai::ask(ctx, agent, &self.project.root, prompt, false);
        self.extras.ideas = Some((job, self.key()));
    }

    fn poll_ideas(&mut self) {
        let Some(answer) = self.extras.ideas.as_ref().and_then(|i| i.0.take()) else { return };
        let Some((_, key)) = self.extras.ideas.take() else { return };
        match answer {
            Ok(text) => {
                let list = self.extras.tasks.entry(key).or_default();
                for line in text.lines() {
                    let line = line.trim().trim_start_matches(['-', '*', '•', ' ']).trim();
                    if line.len() > 8 && !line.ends_with(':') {
                        list.push(Task { text: line.chars().take(300).collect(), ..Default::default() });
                    }
                }
                self.save_tasks();
            }
            Err(e) => self.status = format!("Nie udało się: {e}"),
        }
    }

    // ---------- punkty cofania ----------

    pub fn points_view(&mut self, ui: &mut egui::Ui) {
        let root = self.project.root.clone();
        if self.extras.points_of != root || self.extras.points_at.is_none_or(|at| at.elapsed() > Duration::from_secs(3)) {
            self.extras.points = checkpoint::list(&root);
            self.extras.points_of = root.clone();
            self.extras.points_at = Some(Instant::now());
        }
        theme::heading(ui, "PUNKTY COFANIA");
        if fx::button(ui, "Zrób punkt teraz").clicked() {
            checkpoint::take(&root, "zrobiony ręcznie");
            self.extras.points_at = None;
        }
        if self.extras.points.is_empty() {
            ui.colored_label(theme::MUTED, "Powstają same przed każdym poleceniem do AI.");
        }
        let mut restore = None;
        for point in self.extras.points.iter().take(15) {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let sure = self.extras.confirm_point == Some(point.at);
                    let label = if sure { "Na pewno?" } else { "Wróć" };
                    if fx::button(ui, label).on_hover_text("Przywraca pliki do tego momentu").clicked() {
                        if sure {
                            restore = Some(point.at);
                        } else {
                            self.extras.confirm_point = Some(point.at);
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add(egui::Label::new(RichText::new(&point.label).size(12.5)).truncate());
                            ui.label(RichText::new(ago(point.at)).size(11.0).color(theme::MUTED));
                        });
                    });
                });
            });
        }
        if let Some(at) = restore {
            self.extras.confirm_point = None;
            self.extras.points_at = None;
            if self.docs.iter().any(crate::editor::Document::dirty) {
                self.status = "Najpierw zapisz otwarte pliki (Ctrl+Shift+S).".into();
            } else if self.terminals.iter().any(crate::session::Session::busy) {
                self.status = "Poczekaj, aż asystent skończy.".into();
            } else {
                self.status = match checkpoint::restore(&root, at) {
                    Ok((written, removed)) => format!("Cofnięto: przywrócone pliki {written}, do Kosza {removed}."),
                    Err(e) => format!("Nie udało się cofnąć: {e}"),
                };
            }
        }
    }

    // ---------- błędy ----------

    /// Sprawdza otwarte pliki po wczytaniu i zapisaniu i rozdaje im znalezione błędy.
    pub fn check_docs(&mut self, ctx: &egui::Context) {
        let found = self.checker.found.lock().unwrap().clone();
        for doc in &mut self.docs {
            if doc.picture.is_none() && !doc.dirty() && self.extras.checked.get(&doc.path) != Some(&doc.version) {
                self.extras.checked.insert(doc.path.clone(), doc.version);
                if matches!(doc.extension().as_str(), "json" | "py" | "js" | "mjs" | "cjs") {
                    self.checker.file(ctx, doc.path.clone());
                }
            }
            doc.problems = found.iter().filter(|p| p.path == doc.path).map(|p| (p.line, p.error, p.message.clone())).collect();
        }
    }

    /// Lista błędów pod kodem.
    pub fn problems_bar(&mut self, ui: &mut egui::Ui) {
        let found = self.checker.found.lock().unwrap().clone();
        if found.is_empty() {
            return;
        }
        let errors = found.iter().filter(|p| p.error).count();
        let (mut fix, mut go, mut clear) = (false, None, false);
        egui::Panel::bottom("problems")
            .frame(egui::Frame::new().fill(theme::SURFACE).corner_radius(10.0).inner_margin(8.0))
            .show_separator_line(false)
            .resizable(true)
            .default_size(110.0)
            .size_range(60.0..=320.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Błędy: {errors}   Ostrzeżenia: {}", found.len() - errors)).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        clear = fx::button(ui, "×").on_hover_text("Schowaj").clicked();
                        fix = theme::primary(ui, "Napraw z AI").clicked();
                    });
                });
                egui::ScrollArea::vertical().id_salt("problem-list").auto_shrink([false, false]).show(ui, |ui| {
                    for p in found.iter().take(100) {
                        let color = if p.error { theme::REMOVED } else { theme::CHANGED };
                        let message = p.message.lines().next().unwrap_or_default();
                        let text = format!("●  {}:{}   {message}", name_of(&p.path), p.line + 1);
                        let row = egui::Label::new(RichText::new(text).size(12.5).color(color)).truncate().sense(egui::Sense::click());
                        if ui.add(row).on_hover_text(&p.message).clicked() {
                            go = Some((p.path.clone(), p.line));
                        }
                    }
                });
            });
        if clear {
            self.checker.found.lock().unwrap().clear();
        }
        if fix {
            let mut text = String::from("Napraw te błędy w projekcie:\n");
            for p in found.iter().filter(|p| p.error || errors == 0).take(20) {
                let rel = p.path.strip_prefix(&self.project.root).unwrap_or(&p.path).to_string_lossy().replace('\\', "/");
                text.push_str(&format!("- {rel}, linia {}: {}\n", p.line + 1, p.message));
            }
            self.put_in_chat(&text);
        }
        if let Some((path, line)) = go {
            self.open_file(&path);
            if let Some(doc) = self.docs.get_mut(self.active) {
                doc.go_to(line);
            }
        }
    }

    pub fn check_project(&mut self, ctx: &egui::Context) {
        self.save_all();
        self.status = if self.checker.project(ctx, self.project.root.clone()) {
            "Sprawdzam projekt (cargo check)…".into()
        } else {
            "Cały projekt sprawdzam tylko w Ruście; pliki JSON, Pythona i JS same po zapisaniu.".into()
        };
    }

    // ---------- popraw to ----------

    /// Otwiera okienko z poleceniem dla zaznaczonego kodu.
    pub fn open_fix(&mut self) {
        match self.docs.get(self.active) {
            Some(doc) if doc.picture.is_none() && !doc.deleted => self.extras.ask = Some(String::new()),
            _ => self.status = "Otwórz plik i zaznacz kod do poprawienia.".into(),
        }
    }

    fn send_fix(&mut self, ctx: &egui::Context, instruction: &str) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let Some(agent) = self.agents.get(self.pick) else {
            self.status = "Nie mam żadnego asystenta.".into();
            return;
        };
        // zawsze całe linie; bez zaznaczenia cały plik
        let (first, old) = match doc.selected() {
            Some((_, first, last)) => {
                (first, doc.text.split('\n').skip(first).take(last - first + 1).collect::<Vec<_>>().join("\n"))
            }
            None => (0, doc.text.clone()),
        };
        if old.len() > 60_000 || !doc.folds.intact(&old) || old.contains('⟪') {
            self.status = "Ten kawałek jest za duży. Zaznacz mniejszy fragment (bez zwiniętych linii).".into();
            return;
        }
        let instruction = if instruction.trim().is_empty() { "Popraw błędy i uporządkuj ten kod." } else { instruction.trim() };
        let prompt = format!(
            "{instruction}\n\nPlik: {}. Oto fragment:\n```\n{old}\n```\n\nOdpowiedz tylko poprawionym fragmentem w jednym bloku ```, \
             z tymi samymi wcięciami, bez żadnych wyjaśnień. Niczego nie zmieniaj w plikach.",
            name_of(&doc.path)
        );
        let target = Target { path: doc.path.clone(), first, old };
        let job = ai::ask(ctx, agent, &self.project.root, prompt, false);
        self.extras.review = None;
        self.extras.fixing = Some((job, target));
    }

    /// Wstawia przyjęte kawałki do pliku (bez zapisywania na dysk).
    fn apply_review(&mut self) {
        let Some((target, review)) = self.extras.review.take() else { return };
        if review.accepted() == 0 {
            self.status = "Nic nie przyjęte, plik bez zmian.".into();
            return;
        }
        let Some(doc) = self.docs.iter_mut().find(|d| d.path == target.path) else { return };
        let start = crate::edit::index_of(&doc.text, target.first, 0);
        let byte = doc.text.char_indices().nth(start).map_or(doc.text.len(), |c| c.0);
        // fragment mógł się przesunąć, gdy w międzyczasie coś dopisano
        let at = if doc.text[byte..].starts_with(&target.old) { Some(byte) } else { doc.text.find(&target.old) };
        let Some(at) = at else {
            self.status = "Ten fragment zmienił się w międzyczasie. Zaznacz go i poproś jeszcze raz.".into();
            return;
        };
        doc.text.replace_range(at..at + target.old.len(), &review.result());
        doc.changed();
        self.status = format!("Przyjęte kawałki: {}. Ctrl+Z cofa, Ctrl+S zapisuje.", review.accepted());
    }

    /// Okienka „popraw to”: polecenie, czekanie i przegląd propozycji.
    pub fn fix_windows(&mut self, ctx: &egui::Context) {
        if let Some(mut instruction) = self.extras.ask.take() {
            let (mut send, mut cancel) = (false, false);
            let who = self.agents.get(self.pick).map(|a| a.name).unwrap_or("AI");
            let selected = self.docs.get(self.active).and_then(|d| d.selected()).map(|s| (s.1 + 1, s.2 + 1));
            let modal = egui::Modal::new(egui::Id::NULL.with("fix")).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(RichText::new("Popraw to").size(17.0).strong());
                let what = selected.map_or("cały plik".to_string(), |(a, b)| format!("linie {a}–{b}"));
                ui.colored_label(theme::MUTED, format!("{who} poprawi: {what}. Sam wybierzesz, co przyjąć."));
                ui.add(
                    egui::TextEdit::singleline(&mut instruction)
                        .hint_text("np. przyspiesz to / dodaj komentarze (puste = napraw błędy)")
                        .desired_width(f32::INFINITY),
                )
                .request_focus();
                send = ui.input(|i| i.key_pressed(Key::Enter));
                ui.horizontal(|ui| {
                    send |= theme::primary(ui, "Poproś").clicked();
                    cancel = fx::button(ui, "Anuluj").clicked();
                });
            });
            if send {
                self.send_fix(ctx, &instruction);
            } else if !cancel && !modal.should_close() {
                self.extras.ask = Some(instruction);
            }
        }
        if let Some(answer) = self.extras.fixing.as_ref().and_then(|f| f.0.take())
            && let Some((_, target)) = self.extras.fixing.take()
        {
            match answer {
                Ok(text) => {
                    let review = Review::new(&target.old, &ai::code_only(&text));
                    if review.hunks.is_empty() {
                        self.status = "AI nie widzi tu nic do zmiany.".into();
                    } else {
                        self.extras.review = Some((target, review));
                    }
                }
                Err(e) => self.status = format!("Nie udało się: {e}"),
            }
        }
        if let Some((_, since)) = self.extras.fixing.as_ref().map(|f| ((), f.0.since)) {
            let mut stop = false;
            egui::Modal::new(egui::Id::NULL.with("fixing")).show(ctx, |ui| {
                ui.set_width(320.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("AI poprawia… {} s", since.elapsed().as_secs()));
                    stop = fx::button(ui, "Przerwij").clicked();
                });
            });
            ctx.request_repaint_after(Duration::from_millis(200));
            if stop {
                self.extras.fixing = None;
            }
        }
        self.review_window(ctx);
    }

    fn review_window(&mut self, ctx: &egui::Context) {
        let Some((target, review)) = &mut self.extras.review else { return };
        let (mut apply, mut cancel) = (false, false);
        let height = ctx.content_rect().height() * 0.62;
        let width = (ctx.content_rect().width() * 0.6).min(900.0);
        egui::Modal::new(egui::Id::NULL.with("review")).show(ctx, |ui| {
            ui.set_width(width);
            ui.label(RichText::new(format!("Propozycja AI dla {}", name_of(&target.path))).size(17.0).strong());
            egui::ScrollArea::vertical().max_height(height).auto_shrink([false, true]).show(ui, |ui| {
                for i in 0..review.hunks.len() {
                    let before = review.before(i).to_vec();
                    let hunk = &mut review.hunks[i];
                    ui.push_id(i, |ui| {
                        egui::Frame::new().fill(theme::BG).stroke((1.0, theme::edge())).corner_radius(10.0).inner_margin(8.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 1.0;
                            let mono = |t: String, c| RichText::new(t).monospace().size(12.5).color(c);
                            for line in &before {
                                ui.add(egui::Label::new(mono(format!("  {line}"), theme::MUTED)).truncate());
                            }
                            for line in &hunk.old {
                                ui.add(egui::Label::new(mono(format!("− {line}"), theme::REMOVED)).wrap());
                            }
                            for line in &hunk.new {
                                ui.add(egui::Label::new(mono(format!("+ {line}"), theme::ADDED)).wrap());
                            }
                            ui.horizontal(|ui| {
                                if ui.selectable_label(hunk.decision == Some(true), "✓ Przyjmij").clicked() {
                                    hunk.decision = Some(true);
                                }
                                if ui.selectable_label(hunk.decision == Some(false), "✗ Odrzuć").clicked() {
                                    hunk.decision = Some(false);
                                }
                            });
                        });
                    });
                }
            });
            ui.horizontal(|ui| {
                if theme::primary(ui, "Przyjmij wszystko").clicked() {
                    review.hunks.iter_mut().for_each(|h| h.decision = Some(true));
                    apply = true;
                }
                if fx::button(ui, "Zastosuj wybrane").clicked() {
                    apply = true;
                }
                cancel = fx::button(ui, "Odrzuć wszystko").clicked();
            });
            apply |= review.decided();
        });
        if cancel {
            self.extras.review = None;
        } else if apply {
            self.apply_review();
        }
    }

    // ---------- podpowiedzi w trakcie pisania ----------

    pub fn suggest(&mut self, ctx: &egui::Context) {
        let Some(doc) = self.docs.get_mut(self.active).filter(|d| d.is_code()) else {
            self.status = "Podpowiedzi działają w otwartym pliku z kodem.".into();
            return;
        };
        let Some(agent) = self.agents.get(self.pick) else { return };
        doc.ghost = None;
        let at = doc.selection.1;
        let chars: Vec<char> = doc.text.chars().collect();
        let before: String = chars[at.saturating_sub(3000).min(chars.len())..at.min(chars.len())].iter().collect();
        let after: String = chars[at.min(chars.len())..(at + 1000).min(chars.len())].iter().collect();
        let prompt = format!(
            "Jesteś autouzupełnianiem kodu. Plik {}. Wstaw to, co najbardziej prawdopodobnie ma być w miejscu <KURSOR> \
             (najwyżej 12 linii).\n```\n{before}<KURSOR>{after}\n```\nOdpowiedz tylko wstawianym tekstem w bloku ```, bez powtarzania \
             tego, co już jest, i bez wyjaśnień.",
            name_of(&doc.path)
        );
        let job = ai::ask(ctx, agent, &self.project.root, prompt, true);
        self.extras.suggesting = Some((job, doc.path.clone(), doc.version, at));
        self.status = "AI myśli nad podpowiedzią…".into();
    }

    pub fn poll_suggestion(&mut self) {
        let Some(answer) = self.extras.suggesting.as_ref().and_then(|s| s.0.take()) else { return };
        let Some((_, path, version, at)) = self.extras.suggesting.take() else { return };
        match answer {
            Ok(text) => {
                let text = ai::code_only(&text);
                let doc = self.docs.iter_mut().find(|d| d.path == path && d.version == version && d.selection.1 == at);
                match doc {
                    Some(doc) if !text.is_empty() => {
                        doc.ghost = Some(Ghost { at, version, text });
                        doc.focus = true;
                        self.status = "Tab przyjmuje podpowiedź, Esc odrzuca.".into();
                    }
                    _ => self.status = "Podpowiedź przyszła za późno (kursor już gdzie indziej).".into(),
                }
            }
            Err(e) => self.status = format!("Nie udało się: {e}"),
        }
    }

    // ---------- dwa pliki obok siebie ----------

    pub fn toggle_split(&mut self) {
        if self.extras.split.take().is_some() {
            return;
        }
        if self.docs.len() < 2 {
            self.status = "Otwórz dwa pliki, żeby mieć je obok siebie.".into();
            return;
        }
        let other = (self.active + 1) % self.docs.len();
        self.extras.split = Some(self.docs[other].path.clone());
    }

    /// Prawa połowa edytora. Ten sam plik nie może być po obu stronach.
    pub fn split_pane(&mut self, ui: &mut egui::Ui, look: Look) {
        let Some(path) = self.extras.split.clone() else { return };
        let Some(index) = self.docs.iter().position(|d| d.path == path) else {
            self.extras.split = None;
            return;
        };
        if index == self.active {
            // wybrano kartę z prawej strony: przechodzi w lewo, a prawa bierze inną
            let other = (0..self.docs.len()).find(|&i| i != self.active);
            self.extras.split = other.map(|i| self.docs[i].path.clone());
            return;
        }
        let half = ui.available_width() / 2.0;
        let mut close = false;
        let mut save = false;
        let mut pick = None;
        egui::Panel::right("split")
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 8, ..Default::default() }))
            .resizable(true)
            .default_size(half)
            .size_range(220.0..=(half * 1.6).max(230.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(30.0);
                    let name = name_of(&path);
                    egui::ComboBox::from_id_salt("split-file").selected_text(name).show_ui(ui, |ui| {
                        for (i, doc) in self.docs.iter().enumerate() {
                            if i != self.active && ui.selectable_label(i == index, name_of(&doc.path)).clicked() {
                                pick = Some(doc.path.clone());
                            }
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = crate::topbar::icon_button(ui, Icon::Close, false, theme::MUTED, "Zamknij drugi plik").clicked();
                        if self.docs[index].dirty() {
                            save = theme::primary(ui, "Zapisz").clicked();
                        }
                    });
                });
                let doc = &mut self.docs[index];
                if doc.picture.is_some() {
                    editor::picture_view(ui, doc);
                } else if doc.deleted || doc.show_diff {
                    editor::diff_view(ui, doc, look);
                } else {
                    code_view(ui, doc, Look { minimap: false, ..look }, None);
                }
            });
        if save {
            self.save_doc(index);
        }
        if let Some(path) = pick {
            self.extras.split = Some(path);
        }
        if close {
            self.extras.split = None;
        }
    }

    /// Ctrl+S w prawym edytorze zapisuje prawy plik.
    pub fn focused_doc(&self, ctx: &egui::Context) -> usize {
        let focused = |path: &Path| ctx.memory(|m| m.has_focus(editor::code_id(path)));
        self.docs.iter().position(|d| focused(&d.path)).unwrap_or(self.active)
    }
}
