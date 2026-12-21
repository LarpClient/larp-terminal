//! Rozmowy: lista po lewej, ekran nowej rozmowy z wyborem modelu i widok rozmowy.

use crate::past::PastChat;
use crate::session::{Body, Session};
use crate::settings::Member;
use crate::topbar::{draw, Icon};
use crate::usage::short;
use crate::{fx, limits, name_of, theme, App, PROMPTS};
use eframe::egui::{
    self, Align, Color32, FontId, Key, Layout, Modifiers, Pos2, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};

/// Wiersz listy: ikonka albo sam tekst, dopisek po prawej.
pub(crate) fn item(ui: &mut egui::Ui, icon: Option<(Icon, Color32)>, text: &str, side: &str, selected: bool) -> Response {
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

/// Nagłówek grupy na liście: nazwa projektu i strzałka zwijania.
pub(crate) fn group_heading(ui: &mut egui::Ui, name: &str, folded: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
    let ink = if response.hovered() { theme::TEXT } else { theme::MUTED };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let text = painter.text(
        rect.left_center() + Vec2::new(10.0, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
        FontId::proportional(12.5),
        ink,
    );
    let c = Pos2::new(text.right() + 12.0, rect.center().y);
    let line = Stroke::new(1.4, ink);
    let points = if folded {
        [c + Vec2::new(-2.0, -4.0), c + Vec2::new(2.0, 0.0), c + Vec2::new(-2.0, 4.0)]
    } else {
        [c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)]
    };
    painter.add(egui::Shape::line(points.to_vec(), line));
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

pub(crate) fn age(chat: &PastChat) -> String {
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

fn first_member(session: &Session) -> Option<Member> {
    let Body::Talk(talk) = &session.body else { return None };
    talk.seats.first().map(|s| Member { agent: s.agent.clone(), model: s.model.clone(), effort: s.effort.clone() })
}

/// Modele poza pierwszym, czyli to, co zapamiętujemy dla projektu.
fn members(session: &Session) -> Vec<Member> {
    let Body::Talk(talk) = &session.body else { return Vec::new() };
    talk.seats
        .iter()
        .skip(1)
        .map(|s| Member { agent: s.agent.clone(), model: s.model.clone(), effort: s.effort.clone() })
        .collect()
}

impl App {
    /// Lewy pasek: nowa rozmowa, otwarte i wcześniejsze rozmowy, ustawienia.
    pub fn nav_panel(&mut self, ui: &mut egui::Ui) {
        if new_chat_button(ui, self.home && !self.overview).clicked() {
            self.home = true;
            self.overview = false;
            self.show_plugins = false;
            self.focus_composer = true;
        }
        ui.add_space(4.0);
        let muted = theme::MUTED;
        if item(ui, Some((Icon::Grid, muted)), "Wszystkie naraz", "", self.overview).clicked() {
            self.overview = !self.overview;
            self.show_plugins = false;
        }
        if item(ui, Some((Icon::Chart, muted)), "Konta i limity", "", self.show_usage).clicked() {
            self.show_usage = !self.show_usage;
        }
        if item(ui, Some((Icon::Hex, muted)), "Pluginy", "", self.show_plugins).clicked() {
            self.show_plugins = !self.show_plugins;
            self.overview = false;
        }
        if item(ui, Some((Icon::Folder, muted)), "Pliki projektu", "", self.show_side).clicked() {
            self.show_side = !self.show_side;
        }

        let height = (ui.available_height() - 38.0).max(60.0);
        self.chat_list(ui, height);
        if item(ui, Some((Icon::Gear, theme::MUTED)), "Ustawienia", "", self.show_settings).clicked() {
            self.show_settings = !self.show_settings;
        }
    }

    pub(crate) fn resume(&mut self, ctx: &egui::Context, chat: &PastChat) {
        // już otwarta: przełączamy na nią zamiast otwierać kopię
        if let Some(i) = self.terminals.iter().position(|t| t.holds(&chat.id)) {
            self.active_term = i;
            self.home = false;
            self.overview = false;
            self.terminals[i].focus();
            return;
        }
        let Some(index) = self.agents.iter().position(|a| a.name == chat.agent) else { return };
        self.launch(ctx, index, Some(chat.title.clone()), None, Some(chat));
    }

    /// Ekran nowej rozmowy: powitanie, pole na polecenie i wybór modelu.
    pub fn home_view(&mut self, ui: &mut egui::Ui) {
        self.pick = self.pick.min(self.agents.len().saturating_sub(1));
        let width = (ui.available_width() - 40.0).min(760.0);
        let area = ui.available_rect_before_wrap();
        let left = area.center().x - width / 2.0;
        // wysokość z poprzedniej klatki: rośnie, gdy przyciski modeli się zawijają
        let size_id = egui::Id::NULL.with("composer-height");
        let composer_height = ui.data(|d| d.get_temp::<f32>(size_id)).unwrap_or(188.0);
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
        let shown = outer.show(&mut bottom, |ui| {
            ui.set_width(width - 14.0);
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                if flat_button(ui, Icon::Monitor, theme::MUTED, "Ten komputer")
                    .on_hover_text("Otwórz folder projektu w Eksploratorze")
                    .clicked()
                {
                    let _ = std::process::Command::new("explorer.exe").arg(&self.project.root).spawn();
                }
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
            let field = inner.show(ui, |ui| {
                ui.set_width(ui.available_width());
                crate::attach::paste(ui, egui::Id::NULL.with("composer"), &mut self.attachments);
                crate::attach::pending(ui, &mut self.attachments);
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
                ui.horizontal_wrapped(|ui| {
                    self.model_button(ui);
                    self.team_chips(ui);
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if crate::talk::supports(self.agents[self.pick].name) {
                        crate::talk_view::permission_menu(ui, &mut self.settings.permission);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ready = !self.composer.trim().is_empty() || !self.attachments.is_empty();
                        send |= send_button(ui, ready).clicked();
                        crate::voice::mic_button(ui, id, &mut self.composer);
                        let used =
                            self.usage.report.lock().unwrap().for_project(&self.project.root, self.agents[self.pick].name);
                        // licznik tylko wtedy, gdy się zmieści
                        if used.main() > 0 && ui.available_width() > 170.0 {
                            let text = format!("{} tokenów w projekcie", short(used.main()));
                            ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
                        }
                    });
                });
            });
            theme::glass_slab(ui.painter(), field.response.rect, 18.0);
        });
        theme::glass_slab(bottom.painter(), shown.response.rect, 24.0);
        let needed = shown.response.rect.height();
        if (needed - composer_height).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(size_id, needed));
            ui.ctx().request_repaint();
        }

        if send && (!self.composer.trim().is_empty() || !self.attachments.is_empty()) {
            let text = std::mem::take(&mut self.composer);
            let prompt = crate::attach::message(&text, &std::mem::take(&mut self.attachments));
            self.send_new(ui.ctx(), prompt);
        }
    }

    /// Kto jeszcze pracuje w tym projekcie, i przycisk dodawania.
    fn team_chips(&mut self, ui: &mut egui::Ui) {
        if !crate::talk::supports(self.agents[self.pick].name) {
            return;
        }
        let mut team = self.team();
        let mut changed = false;
        let mut remove = None;
        for (i, m) in team.iter().enumerate() {
            let name = crate::picker::pretty(&m.agent, m.model.as_deref()).0;
            let mut label = egui::text::LayoutJob::default();
            let font = FontId::proportional(13.5);
            label.append("●", 0.0, egui::TextFormat::simple(font.clone(), theme::brand(&m.agent)));
            label.append(&format!("{name}  ×"), 7.0, egui::TextFormat::simple(font, theme::TEXT));
            if fx::button(ui, label).on_hover_text("Usuń z projektu").clicked() {
                remove = Some(i);
            }
        }
        if let Some(i) = remove {
            team.remove(i);
            changed = true;
        }
        let button = fx::button(ui, "+ Dodaj AI").on_hover_text("Zespół: dzielą się rolami i pracują jednocześnie");
        if let Some((index, model)) = crate::talk_view::model_menu(&button, &self.agents, &mut self.model_filter) {
            let a = &self.agents[index];
            team.push(Member { agent: a.name.into(), model, effort: None });
            changed = true;
        }
        if changed {
            self.set_team(team);
        }
    }

    /// Nowa rozmowa od razu z poleceniem.
    fn send_new(&mut self, ctx: &egui::Context, prompt: String) {
        let topic: String = prompt.lines().next().unwrap_or_default().chars().take(60).collect();
        let index = self.pick;
        self.launch(ctx, index, Some(topic), Some(prompt), None);
    }

    /// Otwarta rozmowa: nagłówek z modelem i czat.
    pub fn chat_view(&mut self, ui: &mut egui::Ui) {
        self.active_term = self.active_term.min(self.terminals.len().saturating_sub(1));
        let report = self.usage.report.lock().unwrap().clone();
        let mut close = false;
        let Some(terminal) = self.terminals.get_mut(self.active_term) else { return };
        let agent = terminal.agent.clone();
        ui.horizontal(|ui| {
            fx::dot(ui, theme::brand(&agent));
            let title = terminal.topic.clone().unwrap_or_else(|| terminal.title.clone());
            ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = fx::button(ui, "Zamknij").clicked();
            });
        });
        if matches!(agent.as_str(), "Claude Code" | "Codex" | "Antigravity") {
            limits(ui, &report, &agent);
        }
        ui.add_space(4.0);
        if close {
            self.terminals.remove(self.active_term);
            self.active_term = self.active_term.saturating_sub(1);
            self.home = self.terminals.is_empty();
            return;
        }
        let mut team = None;
        let mut leader = None;
        if let Some(t) = self.terminals.get_mut(self.active_term) {
            let first = first_member(t);
            let before = members(t);
            t.ui(ui, &self.agents);
            if let Body::Talk(talk) = &t.body {
                self.settings.permission.clone_from(&talk.permission);
            }
            // skład zmieniony w czacie zostaje w projekcie
            let after = members(t);
            if after != before {
                team = Some(after);
            }
            let now = first_member(t);
            if now != first {
                leader = now;
            }
        }
        if let Some(m) = leader
            && let Some(i) = self.agents.iter().position(|a| a.name == m.agent)
        {
            self.pick = i;
            self.agents[i].selected = m.model;
            self.agents[i].effort = m.effort;
            self.settings.last_agent = m.agent;
        }
        if let Some(team) = team {
            self.set_team(team);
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
