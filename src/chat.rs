//! Rozmowy: lista po lewej, ekran nowej rozmowy z wyborem modelu i widok rozmowy.

use crate::past::PastChat;
use crate::term::Terminal;
use crate::topbar::{draw, Icon};
use crate::usage::short;
use crate::{fx, limits, name_of, theme, App, PROMPTS};
use eframe::egui::{
    self, Align, Color32, FontId, Key, Layout, Modifiers, Pos2, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};
use std::path::PathBuf;

/// Wiersz listy: ikonka albo sam tekst, dopisek po prawej.
fn item(ui: &mut egui::Ui, icon: Option<(Icon, Color32)>, text: &str, side: &str, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 33.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
    let painter = ui.painter();
    let fill = if selected { 20.0 } else { 12.0 * hover };
    painter.rect_filled(rect, 9.0, Color32::from_white_alpha(fill as u8));
    let mut left = 10.0;
    if let Some((icon, color)) = icon {
        draw(painter, icon, rect.left_center() + Vec2::new(18.0, 0.0), color);
        left = 36.0;
    }
    let right = painter.text(
        rect.right_center() - Vec2::new(8.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        side,
        FontId::proportional(11.5),
        theme::MUTED,
    );
    let room = Rect::from_min_max(rect.left_top() + Vec2::new(left, 0.0), Pos2::new(right.left() - 6.0, rect.bottom()));
    painter.with_clip_rect(room).text(
        room.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.0),
        theme::TEXT,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Wyraźny przycisk „nowa rozmowa” na górze paska.
fn new_chat_button(ui: &mut egui::Ui, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
    let painter = ui.painter();
    let fill = if selected { theme::SURFACE } else { theme::PANEL }.lerp_to_gamma(theme::HOVER, hover);
    painter.rect_filled(rect, 10.0, fill);
    painter.rect_stroke(rect, 10.0, Stroke::new(1.0, theme::edge()), StrokeKind::Inside);
    draw(painter, Icon::Plus, rect.left_center() + Vec2::new(18.0, 0.0), theme::TEXT);
    painter.text(
        rect.left_center() + Vec2::new(36.0, 0.0),
        egui::Align2::LEFT_CENTER,
        "Nowa rozmowa",
        FontId::proportional(14.0),
        theme::TEXT,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Podpowiedź na ekranie startowym: kolorowa ikonka i zdanie.
fn suggestion(ui: &mut egui::Ui, icon: Icon, color: Color32, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, Color32::from_white_alpha((14.0 * hover) as u8));
    draw(painter, icon, rect.left_center() + Vec2::new(18.0, 0.0), color);
    painter.text(
        rect.left_center() + Vec2::new(40.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.5),
        theme::TEXT,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Przycisk bez tła: ikonka i tekst, tło pojawia się pod myszką.
fn flat_button(ui: &mut egui::Ui, icon: Icon, color: Color32, text: &str) -> Response {
    let font = FontId::proportional(13.5);
    let width = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), theme::TEXT).size().x);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width + 42.0, 30.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, Color32::from_white_alpha((18.0 * hover) as u8));
    draw(painter, icon, rect.left_center() + Vec2::new(17.0, 0.0), color);
    painter.text(rect.left_center() + Vec2::new(32.0, 0.0), egui::Align2::LEFT_CENTER, text, font, theme::MUTED);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn age(chat: &PastChat) -> String {
    let secs = chat.at.elapsed().unwrap_or_default().as_secs();
    match secs {
        0..=3599 => format!("{}m", secs / 60),
        3600..=86_399 => format!("{}g", secs / 3600),
        _ => format!("{}d", secs / 86_400),
    }
}

/// Okrągły przycisk ze strzałką.
fn send_button(ui: &mut egui::Ui, ready: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered() && ready, 0.15);
    let painter = ui.painter();
    let fill = if ready { theme::accent() } else { Color32::from_white_alpha(20) };
    painter.circle_filled(rect.center(), 16.0 + hover, fill);
    let ink = Stroke::new(2.0, if ready { theme::on_accent() } else { theme::MUTED });
    let c = rect.center();
    painter.line_segment([c + Vec2::new(-6.0, 0.0), c + Vec2::new(6.0, 0.0)], ink);
    painter.line_segment([c + Vec2::new(1.0, -5.0), c + Vec2::new(6.0, 0.0)], ink);
    painter.line_segment([c + Vec2::new(1.0, 5.0), c + Vec2::new(6.0, 0.0)], ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Enter")
}

fn model_label(model: Option<&String>) -> String {
    model.map_or_else(|| "domyślny".into(), |m| m.rsplit('/').next().unwrap_or(m).to_string())
}

/// Wiersz modelu na liście wyboru, z ptaszkiem przy zaznaczonym.
fn model_row(ui: &mut egui::Ui, text: &str, chosen: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 27.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() || chosen {
        let alpha = if chosen { 24 } else { 14 };
        painter.rect_filled(rect, 7.0, Color32::from_white_alpha(alpha));
    }
    painter.text(
        rect.left_center() + Vec2::new(30.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(13.5),
        theme::TEXT,
    );
    if chosen {
        let c = rect.right_center() - Vec2::new(16.0, 0.0);
        let ink = Stroke::new(1.8, theme::TEXT);
        painter.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(-1.5, 3.5)], ink);
        painter.line_segment([c + Vec2::new(-1.5, 3.5), c + Vec2::new(5.0, -4.0)], ink);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl App {
    /// Lewy pasek: nowa rozmowa, otwarte i wcześniejsze rozmowy, ustawienia.
    pub fn nav_panel(&mut self, ui: &mut egui::Ui) {
        if new_chat_button(ui, self.home && !self.overview).clicked() {
            self.home = true;
            self.overview = false;
            self.focus_composer = true;
        }
        ui.add_space(4.0);
        let muted = theme::MUTED;
        if item(ui, Some((Icon::Grid, muted)), "Wszystkie naraz", "", self.overview).clicked() {
            self.overview = !self.overview;
        }
        if item(ui, Some((Icon::Chart, muted)), "Zużycie i limity", "", self.show_usage).clicked() {
            self.show_usage = !self.show_usage;
        }
        if item(ui, Some((Icon::Folder, muted)), "Pliki projektu", "", self.show_side).clicked() {
            self.show_side = !self.show_side;
        }

        let height = (ui.available_height() - 38.0).max(60.0);
        let mut open: Option<(PathBuf, usize)> = None;
        let mut close = None;
        let mut resume = None;
        egui::ScrollArea::vertical().id_salt("chats").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let groups = std::iter::once((&self.project.root, &mut self.terminals, true))
                .chain(self.parked.iter_mut().map(|p| (&p.project.root, &mut p.terminals, false)));
            let mut heading = false;
            for (root, terminals, current) in groups {
                for (i, t) in terminals.iter_mut().enumerate() {
                    if !heading {
                        ui.add_space(10.0);
                        theme::heading(ui, "Otwarte");
                        heading = true;
                    }
                    // znaczek tylko przy rozmowie, która właśnie pracuje
                    let dot = t.busy().then_some((Icon::Spark, theme::CHANGED));
                    let selected = current && !self.home && !self.overview && i == self.active_term;
                    let side = if current { String::new() } else { name_of(root) };
                    let label = t.topic.clone().unwrap_or_else(|| t.title.clone());
                    let row = item(ui, dot, &label, &side, selected).on_hover_text(&t.title);
                    row.context_menu(|ui| {
                        if ui.button("Zamknij rozmowę").clicked() {
                            close = Some((root.clone(), i));
                            ui.close();
                        }
                    });
                    if row.middle_clicked() {
                        close = Some((root.clone(), i));
                    } else if row.clicked() {
                        open = Some((root.clone(), i));
                    }
                }
            }

            let past = self.past.for_project(&self.project.root);
            if !past.is_empty() {
                ui.add_space(10.0);
                theme::heading(ui, "Wcześniej");
                for chat in past {
                    if item(ui, None, &chat.title, &age(&chat), false)
                        .on_hover_text(format!("{} · kliknij, żeby wznowić\n{}", chat.agent, chat.title))
                        .clicked()
                    {
                        resume = Some(chat);
                    }
                }
            }
        });
        if item(ui, Some((Icon::Gear, theme::MUTED)), "Ustawienia", "", self.show_settings).clicked() {
            self.show_settings = !self.show_settings;
        }

        if let Some((root, i)) = close {
            if root == self.project.root {
                if i < self.terminals.len() {
                    self.terminals.remove(i);
                    if self.active_term > i {
                        self.active_term -= 1;
                    }
                }
            } else if let Some(p) = self.parked.iter_mut().find(|p| p.project.root == root)
                && i < p.terminals.len()
            {
                p.terminals.remove(i);
                p.active_term = p.active_term.min(p.terminals.len().saturating_sub(1));
            }
        }
        if let Some((root, i)) = open {
            self.open_folder(ui.ctx(), root);
            self.active_term = i;
            self.home = false;
            if let Some(t) = self.terminals.get_mut(i) {
                t.focus_next = true;
            }
        }
        if let Some(chat) = resume {
            self.resume(ui.ctx(), &chat);
        }
    }

    fn resume(&mut self, ctx: &egui::Context, chat: &PastChat) {
        let Some(index) = self.agents.iter().position(|a| a.name == chat.agent) else { return };
        let extra = if chat.agent == "Codex" {
            vec!["resume".to_string(), chat.id.clone()]
        } else {
            vec!["--resume".to_string(), chat.id.clone()]
        };
        self.launch(ctx, index, extra, Some(chat.title.clone()), None);
    }

    /// Ekran nowej rozmowy: powitanie, pole na polecenie i wybór modelu.
    pub fn home_view(&mut self, ui: &mut egui::Ui) {
        self.pick = self.pick.min(self.agents.len().saturating_sub(1));
        let width = (ui.available_width() - 40.0).min(760.0);
        let area = ui.available_rect_before_wrap();
        let left = area.center().x - width / 2.0;
        let composer_height = 172.0;
        let composer = Rect::from_min_size(
            Pos2::new(left, area.bottom() - composer_height - 4.0),
            Vec2::new(width, composer_height),
        );

        // powitanie i podpowiedzi nad polem
        let above = Rect::from_min_max(Pos2::new(left, area.top()), Pos2::new(left + width, composer.top() - 12.0));
        let mut top = ui.new_child(egui::UiBuilder::new().id_salt("welcome").max_rect(above));
        top.set_clip_rect(above);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut top, |ui| {
            let block = 116.0 + 62.0 + PROMPTS.len().min(3) as f32 * 34.0;
            ui.add_space(((above.height() - block) * 0.55).max(8.0));
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(96.0), Sense::hover());
                big_logo(ui.painter(), rect);
                ui.add_space(18.0);
                let name = std::env::var("USERNAME").unwrap_or_default();
                let hello = format!("Witaj z powrotem, {name}. Od czego zaczynamy?");
                ui.label(RichText::new(hello).size(23.0));
            });
            ui.add_space(30.0);
            let icons = [(Icon::Search, theme::FOLDER), (Icon::Hammer, theme::CHANGED), (Icon::Play, theme::ADDED)];
            for ((icon, color), (_, prompt)) in icons.into_iter().zip(PROMPTS) {
                if suggestion(ui, icon, color, prompt.split('.').next().unwrap_or(prompt)).clicked() {
                    self.composer = prompt.to_string();
                    self.focus_composer = true;
                }
            }
        });

        let mut send = false;
        let mut bottom = ui.new_child(egui::UiBuilder::new().id_salt("compose").max_rect(composer));
        let outer = egui::Frame::new()
            .fill(if theme::solid() { theme::PANEL } else { theme::card_fill() })
            .stroke((1.0, theme::edge()))
            .corner_radius(22.0)
            .inner_margin(egui::Margin::same(6));
        outer.show(&mut bottom, |ui| {
            ui.set_width(width - 14.0);
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                flat_button(ui, Icon::Monitor, theme::MUTED, "Ten komputer");
                let project = format!("{}  ▾", name_of(&self.project.root));
                if flat_button(ui, Icon::Folder, theme::MUTED, &project).on_hover_text("Otwórz inny projekt").clicked() {
                    self.pick_folder(ui.ctx());
                }
            });
            let inner = egui::Frame::new()
                .fill(if theme::solid() { theme::SURFACE } else { theme::card_fill() })
                .stroke((1.0, theme::edge()))
                .corner_radius(17.0)
                .inner_margin(egui::Margin::symmetric(12, 10));
            inner.show(ui, |ui| {
                ui.set_width(ui.available_width());
                // Enter wysyła, Shift+Enter to nowa linia
                let id = egui::Id::NULL.with("composer");
                if ui.memory(|m| m.has_focus(id)) {
                    send = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                }
                egui::ScrollArea::vertical().id_salt("text").max_height(50.0).min_scrolled_height(50.0).show(ui, |ui| {
                    let edit = ui.add(
                        egui::TextEdit::multiline(&mut self.composer)
                            .id(id)
                            .frame(egui::Frame::NONE)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .font(FontId::proportional(15.0))
                            .hint_text("Napisz, co mam zrobić…"),
                    );
                    if self.focus_composer {
                        edit.request_focus();
                        self.focus_composer = false;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    self.model_button(ui);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        send |= send_button(ui, !self.composer.trim().is_empty()).clicked();
                        let used =
                            self.usage.report.lock().unwrap().for_project(&self.project.root, self.agents[self.pick].name);
                        if used.main() > 0 {
                            let text = format!("{} tokenów w projekcie", short(used.main()));
                            ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
                        }
                    });
                });
            });
        });

        if send && !self.composer.trim().is_empty() {
            let prompt = std::mem::take(&mut self.composer).trim().to_string();
            self.send_new(ui.ctx(), prompt);
        }
    }

    /// Nowa rozmowa od razu z poleceniem.
    fn send_new(&mut self, ctx: &egui::Context, prompt: String) {
        let topic: String = prompt.lines().next().unwrap_or_default().chars().take(60).collect();
        let index = self.pick;
        // tam, gdzie narzędzie przyjmuje polecenie przy starcie, przekazujemy je argumentem
        let (extra, later) = match self.agents[index].name {
            "Claude Code" | "Codex" => (vec!["--".to_string(), prompt], None),
            "OpenCode" => (vec!["--prompt".to_string(), prompt], None),
            _ => (Vec::new(), Some(prompt)),
        };
        self.launch(ctx, index, extra, Some(topic), later);
    }

    /// Przycisk „model” i rozwijana lista wszystkich asystentów.
    fn model_button(&mut self, ui: &mut egui::Ui) {
        let agent = &self.agents[self.pick];
        let text = if agent.model_flag.is_empty() {
            format!("{}  ▾", agent.name)
        } else {
            format!("{}  {}  ▾", agent.name, model_label(agent.selected.as_ref()))
        };
        let response = flat_button(ui, Icon::Spark, theme::brand(agent.name), &text);
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.model_list(ui));
    }

    fn model_list(&mut self, ui: &mut egui::Ui) {
        ui.set_width(330.0);
        ui.label(RichText::new("Model").size(12.5).color(theme::MUTED));
        ui.add(egui::TextEdit::singleline(&mut self.model_filter).hint_text("Szukaj modelu…").desired_width(f32::INFINITY));
        let filter = self.model_filter.to_lowercase();
        let logins = self.auth.logins.lock().unwrap().clone();
        let mut picked = false;
        let mut install = false;
        egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (i, a) in self.agents.iter_mut().enumerate() {
                let models = a.models.lock().unwrap().clone();
                let total = models.len();
                let shown: Vec<String> = models
                    .into_iter()
                    .filter(|m| {
                        if !filter.is_empty() {
                            m.to_lowercase().contains(&filter)
                        } else {
                            // długą listę skracamy do darmowych i wybranego
                            total <= 12 || m.ends_with("-free") || a.selected.as_ref() == Some(m)
                        }
                    })
                    .collect();
                if !filter.is_empty() && shown.is_empty() && !a.name.to_lowercase().contains(&filter) {
                    continue;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    draw(ui.painter(), Icon::Spark, icon.center(), theme::brand(a.name));
                    ui.label(RichText::new(a.name).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(l) = logins.0.get(a.name) {
                            let (text, color) = if l.logged_in {
                                (l.detail.clone(), theme::MUTED)
                            } else {
                                ("niezalogowany".into(), theme::CHANGED)
                            };
                            ui.label(RichText::new(text).size(11.0).color(color));
                        }
                    });
                });
                let default = if a.model_flag.is_empty() { "Zwykła konsola" } else { "Domyślny" };
                if filter.is_empty() && model_row(ui, default, self.pick == i && a.selected.is_none()).clicked() {
                    a.selected = None;
                    self.pick = i;
                    picked = true;
                }
                for m in &shown {
                    if model_row(ui, m, self.pick == i && a.selected.as_ref() == Some(m)).clicked() {
                        a.selected = Some(m.clone());
                        self.pick = i;
                        picked = true;
                    }
                }
                if filter.is_empty() && shown.len() < total {
                    let more = format!("jeszcze {} modeli: wpisz nazwę wyżej", total - shown.len());
                    ui.label(RichText::new(more).size(11.0).color(theme::MUTED));
                }
            }
            if filter.is_empty() && !self.agents.iter().any(|a| a.name == "Antigravity") {
                ui.add_space(8.0);
                ui.label(RichText::new("Antigravity").strong());
                install = model_row(ui, "Zainstaluj wersję do terminala…", false).clicked();
            }
        });
        ui.separator();
        let name = self.agents[self.pick].name;
        if matches!(name, "Claude Code" | "Codex") {
            let report = self.usage.report.lock().unwrap().clone();
            limits(ui, &report, name);
        }
        if model_row(ui, "Zobacz zużycie  ›", false).clicked() {
            self.show_usage = true;
            picked = true;
        }
        if picked {
            self.settings.last_agent = self.agents[self.pick].name.to_string();
            self.settings.save();
            self.model_filter.clear();
            self.focus_composer = true;
            ui.close();
        }
        if install {
            ui.close();
            self.type_agy_install(ui.ctx());
        }
    }

    /// Otwarta rozmowa: nagłówek z modelem i terminal.
    pub fn chat_view(&mut self, ui: &mut egui::Ui) {
        self.active_term = self.active_term.min(self.terminals.len().saturating_sub(1));
        let report = self.usage.report.lock().unwrap().clone();
        let mut switch = None;
        let mut close = false;
        let Some(terminal) = self.terminals.get_mut(self.active_term) else { return };
        let agent = terminal.agent.clone();
        ui.horizontal(|ui| {
            fx::dot(ui, theme::brand(&agent));
            let title = terminal.topic.clone().unwrap_or_else(|| terminal.title.clone());
            ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = fx::button(ui, "Zamknij").clicked();
                if let Some(index) = self.agents.iter().position(|a| a.name == agent) {
                    let a = &self.agents[index];
                    let models = a.models.lock().unwrap().clone();
                    if !models.is_empty() {
                        let button = fx::button(ui, format!("Model: {}  ▾", model_label(a.selected.as_ref())));
                        egui::Popup::menu(&button).show(|ui| {
                            ui.set_width(300.0);
                            let live = agent == "Claude Code";
                            theme::heading(ui, if live { "PRZEŁĄCZ W TEJ ROZMOWIE" } else { "NOWA ROZMOWA Z MODELEM" });
                            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                                for m in &models {
                                    if model_row(ui, m, a.selected.as_ref() == Some(m)).clicked() {
                                        switch = Some((index, m.clone(), live));
                                        ui.close();
                                    }
                                }
                            });
                        });
                    }
                }
            });
        });
        if matches!(agent.as_str(), "Claude Code" | "Codex") {
            limits(ui, &report, &agent);
        }
        ui.add_space(4.0);
        if let Some((index, model, live)) = switch {
            self.agents[index].selected = Some(model.clone());
            if live {
                if let Some(t) = self.terminals.get_mut(self.active_term) {
                    t.run_command(&format!("/model {model}"));
                }
            } else {
                self.start(ui.ctx(), index);
            }
            return;
        }
        if close {
            self.terminals.remove(self.active_term);
            self.active_term = self.active_term.saturating_sub(1);
            self.home = self.terminals.is_empty();
            return;
        }
        if let Some(t) = self.terminals.get_mut(self.active_term) {
            Terminal::ui(t, ui);
        }
    }

    /// Prawy panel: drzewo plików, a obok otwarty plik ze zmianami.
    pub fn side_panel(&mut self, ui: &mut egui::Ui) {
        if self.docs.is_empty() {
            self.sidebar(ui);
            return;
        }
        egui::Panel::left("tree")
            .frame(egui::Frame::new().inner_margin(egui::Margin { right: 8, ..Default::default() }))
            .resizable(true)
            .default_size(200.0)
            .size_range(140.0..=360.0)
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(4.0)).show(ui, |ui| self.editor(ui));
    }

}

/// Duży, przygaszony znak programu na ekranie startowym.
fn big_logo(painter: &egui::Painter, rect: Rect) {
    let ink = Color32::from_rgb(52, 52, 60);
    let c = rect.center();
    let p = |x: f32, y: f32| c + Vec2::new(x, y);
    let line = Stroke::new(9.0, ink);
    painter.add(egui::Shape::line(vec![p(-34.0, -26.0), p(-6.0, 0.0), p(-34.0, 26.0)], line));
    painter.line_segment([p(6.0, 28.0), p(38.0, 28.0)], line);
}
