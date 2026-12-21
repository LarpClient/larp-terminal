//! Lista modeli w stylu Antigravity: płaskie wiersze, poziom myślenia w wysuwanym menu,
//! niedostępne niżej, a na dole zużycie i limit.

use crate::agents::{self, Agent};
use crate::topbar::{draw, Icon};
use crate::{fx, theme, App};
use eframe::egui::{
    self, containers::menu::SubMenu, Color32, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, Vec2,
};

pub const EFFORTS: [(&str, &str); 5] =
    [("low", "Niski"), ("medium", "Średni"), ("high", "Wysoki"), ("xhigh", "Bardzo wysoki"), ("max", "Max")];

/// Czy narzędzie pozwala ustawić, jak długo model ma myśleć.
pub fn has_effort(agent: &str) -> bool {
    matches!(agent, "Claude Code" | "Codex")
}

pub fn effort_label(effort: Option<&String>) -> &'static str {
    effort.and_then(|e| EFFORTS.iter().find(|(id, _)| id == e)).map_or("", |(_, name)| name)
}

pub fn icon(agent: &str) -> Icon {
    match agent {
        "Claude Code" => Icon::Burst,
        "Codex" => Icon::Hex,
        "OpenCode" => Icon::Square,
        "PowerShell" => Icon::Logo,
        _ => Icon::Spark,
    }
}

fn capital(word: &str) -> String {
    let mut c = word.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Ładna nazwa modelu i czy jest darmowy.
pub fn pretty(agent: &str, model: Option<&str>) -> (String, bool) {
    let Some(model) = model else {
        let name = match agent {
            "Claude Code" => "Claude",
            "Codex" => "GPT",
            "PowerShell" => return ("Zwykła konsola".into(), false),
            other => other,
        };
        return (format!("{name} (domyślny)"), false);
    };
    let short = model.rsplit('/').next().unwrap_or(model);
    if agent == "Claude Code" {
        return (format!("Claude {}", capital(short)), false);
    }
    if let Some(rest) = short.strip_prefix("gpt-") {
        let parts: Vec<String> = rest.split('-').map(capital).collect();
        return (format!("GPT-{}", parts.join(" ")), false);
    }
    let free = short.ends_with("-free");
    let words: Vec<String> = short.trim_end_matches("-free").split(['-', '_']).map(capital).collect();
    (words.join(" "), free)
}

struct Row<'a> {
    icon: Option<(Icon, Color32)>,
    name: &'a str,
    note: &'a str,
    badge: &'a str,
    /// Tekst po prawej, np. „Zainstaluj ↗”.
    side: &'a str,
    chosen: bool,
    arrow: bool,
    muted: bool,
}

impl Default for Row<'_> {
    fn default() -> Self {
        Self { icon: None, name: "", note: "", badge: "", side: "", chosen: false, arrow: false, muted: false }
    }
}

fn row(ui: &mut egui::Ui, r: Row<'_>) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 33.0), Sense::click());
    let painter = ui.painter();
    if r.chosen || response.hovered() {
        painter.rect_filled(rect, 8.0, Color32::from_white_alpha(if r.chosen { 20 } else { 13 }));
    }
    let y = rect.center().y;
    let mut x = rect.left() + 10.0;
    if let Some((icon, color)) = r.icon {
        draw(painter, icon, Pos2::new(x + 8.0, y), color);
        x += 26.0;
    }
    let ink = if r.muted { theme::MUTED } else { theme::TEXT };
    let name = painter.text(Pos2::new(x, y), egui::Align2::LEFT_CENTER, r.name, FontId::proportional(14.0), ink);
    x = name.right() + 7.0;
    if !r.note.is_empty() {
        let font = FontId::proportional(13.0);
        x = painter.text(Pos2::new(x, y), egui::Align2::LEFT_CENTER, r.note, font, theme::MUTED).right() + 7.0;
    }
    if !r.badge.is_empty() {
        let label = painter.layout_no_wrap(r.badge.to_string(), FontId::proportional(11.0), theme::TEXT);
        let pill = Rect::from_min_size(Pos2::new(x, y - 9.0), Vec2::new(label.size().x + 14.0, 18.0));
        painter.rect_filled(pill, 9.0, Color32::from_white_alpha(26));
        painter.galley(pill.center() - label.size() / 2.0, label, theme::TEXT);
    }
    let mut right = rect.right() - 10.0;
    let line = Stroke::new(1.6, theme::MUTED);
    if r.arrow {
        let c = Pos2::new(right - 4.0, y);
        painter.line_segment([c + Vec2::new(-2.0, -4.5), c + Vec2::new(2.5, 0.0)], line);
        painter.line_segment([c + Vec2::new(2.5, 0.0), c + Vec2::new(-2.0, 4.5)], line);
        right -= 18.0;
    }
    if r.chosen {
        let c = Pos2::new(right - 6.0, y);
        let tick = Stroke::new(1.8, theme::TEXT);
        painter.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(-1.5, 3.5)], tick);
        painter.line_segment([c + Vec2::new(-1.5, 3.5), c + Vec2::new(5.0, -4.0)], tick);
    }
    if !r.side.is_empty() {
        painter.text(Pos2::new(right, y), egui::Align2::RIGHT_CENTER, r.side, FontId::proportional(12.5), theme::MUTED);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Co użytkownik kliknął na liście.
struct Choice {
    agent: usize,
    model: Option<String>,
    effort: Option<Option<String>>,
}

/// Wiersz modelu; dla narzędzi z poziomem myślenia wysuwa obok jego wybór.
fn model_entry(ui: &mut egui::Ui, a: &Agent, index: usize, model: Option<String>, current: bool, out: &mut Option<Choice>) {
    let (name, free) = pretty(a.name, model.as_deref());
    let chosen = current && a.selected == model;
    let effort = has_effort(a.name);
    let response = row(
        ui,
        Row {
            icon: Some((icon(a.name), theme::brand(a.name))),
            name: &name,
            note: if effort { effort_label(a.effort.as_ref()) } else { "" },
            badge: if free { "Free" } else { "" },
            chosen,
            arrow: effort,
            ..Default::default()
        },
    );
    if response.clicked() {
        *out = Some(Choice { agent: index, model: model.clone(), effort: None });
    }
    if effort {
        SubMenu::new().show(ui, &response, |ui| {
            ui.set_width(180.0);
            ui.label(RichText::new("Poziom myślenia").size(12.5).color(theme::MUTED));
            let options = std::iter::once((None, "Domyślny"))
                .chain(EFFORTS.iter().map(|(id, label)| (Some(id.to_string()), *label)));
            for (value, label) in options {
                let on = chosen && a.effort == value;
                if row(ui, Row { name: label, chosen: on, ..Default::default() }).clicked() {
                    *out = Some(Choice { agent: index, model: model.clone(), effort: Some(value) });
                }
            }
        });
    }
}

fn separator(ui: &mut egui::Ui) {
    ui.add_space(3.0);
    ui.separator();
    ui.add_space(3.0);
}

impl App {
    /// Przycisk z wybranym modelem pod polem tekstowym; klik otwiera listę.
    pub fn model_button(&mut self, ui: &mut egui::Ui) {
        let a = &self.agents[self.pick];
        let (name, _) = pretty(a.name, a.selected.as_deref());
        let effort = if has_effort(a.name) { effort_label(a.effort.as_ref()) } else { "" };
        let font = FontId::proportional(13.5);
        let width = |ui: &mut egui::Ui, text: &str| {
            ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), theme::TEXT).size().x)
        };
        let (name_width, effort_width) = (width(ui, &name), width(ui, effort));
        let total = 28.0 + name_width + if effort.is_empty() { 0.0 } else { effort_width + 7.0 } + 30.0;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(total, 30.0), Sense::click());
        let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
        let painter = ui.painter();
        painter.rect_filled(rect, 9.0, Color32::from_white_alpha((18.0 * hover) as u8));
        draw(painter, icon(a.name), rect.left_center() + Vec2::new(15.0, 0.0), theme::brand(a.name));
        let y = rect.center().y;
        let mut x = rect.left() + 28.0;
        painter.text(Pos2::new(x, y), egui::Align2::LEFT_CENTER, &name, font.clone(), theme::TEXT);
        x += name_width + 7.0;
        if !effort.is_empty() {
            painter.text(Pos2::new(x, y), egui::Align2::LEFT_CENTER, effort, font.clone(), theme::MUTED);
            x += effort_width + 7.0;
        }
        let c = Pos2::new(x + 8.0, y);
        let line = Stroke::new(1.5, theme::MUTED);
        painter.line_segment([c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.5)], line);
        painter.line_segment([c + Vec2::new(0.0, 2.5), c + Vec2::new(4.0, -2.0)], line);
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.model_list(ui));
    }

    fn model_list(&mut self, ui: &mut egui::Ui) {
        ui.set_width(318.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let logins = self.auth.logins.lock().unwrap().clone();
        let logged_out = |name: &str| logins.0.get(name).is_some_and(|l| !l.logged_in);
        let mut choice = None;
        let (mut rescan, mut install, mut login) = (false, false, None);

        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Model").size(13.0).color(theme::MUTED));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, 6.0, Color32::from_white_alpha(18));
                }
                draw(ui.painter(), Icon::Refresh, rect.center(), theme::MUTED);
                rescan = response.on_hover_text("Sprawdź modele jeszcze raz").clicked();
            });
        });

        egui::ScrollArea::vertical().max_height(330.0).auto_shrink([false, true]).show(ui, |ui| {
            for (i, a) in self.agents.iter().enumerate() {
                if logged_out(a.name) {
                    continue;
                }
                let models = a.models.lock().unwrap().clone();
                let current = self.pick == i;
                if models.len() <= 8 {
                    if models.is_empty() {
                        model_entry(ui, a, i, None, current, &mut choice);
                    }
                    for m in models {
                        model_entry(ui, a, i, Some(m), current, &mut choice);
                    }
                    continue;
                }
                // długa lista (OpenCode): kilka na wierzchu, reszta w wysuwanym menu
                let mut shown: Vec<&String> = models.iter().filter(|m| a.selected.as_ref() == Some(m)).collect();
                for m in models.iter().filter(|m| m.ends_with("-free")) {
                    if shown.len() < 3 && !shown.contains(&m) {
                        shown.push(m);
                    }
                }
                for m in shown {
                    model_entry(ui, a, i, Some(m.clone()), current, &mut choice);
                }
                let title = format!("Więcej modeli {}", a.name);
                let more = row(
                    ui,
                    Row {
                        icon: Some((icon(a.name), theme::brand(a.name))),
                        name: &title,
                        arrow: true,
                        ..Default::default()
                    },
                );
                let filter_text = &mut self.model_filter;
                SubMenu::new().show(ui, &more, |ui| {
                    ui.set_width(300.0);
                    ui.add(egui::TextEdit::singleline(filter_text).hint_text("Szukaj modelu…").desired_width(f32::INFINITY));
                    let filter = filter_text.to_lowercase();
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for m in models.iter().filter(|m| m.to_lowercase().contains(&filter)) {
                            model_entry(ui, a, i, Some(m.clone()), current, &mut choice);
                        }
                    });
                });
            }

            let needs_agy = !self.agents.iter().any(|a| a.name == "Antigravity");
            let signed_out: Vec<usize> = (0..self.agents.len()).filter(|&i| logged_out(self.agents[i].name)).collect();
            if needs_agy || !signed_out.is_empty() {
                separator(ui);
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new("Jeszcze niedostępne na tym komputerze.").size(12.5).color(theme::MUTED),
                        )
                        .wrap(),
                    );
                });
                if needs_agy {
                    for name in ["Gemini (Antigravity)", "Claude i GPT w Antigravity"] {
                        let entry = Row {
                            icon: Some((Icon::Spark, theme::brand("Antigravity"))),
                            name,
                            side: "Zainstaluj ↗",
                            muted: true,
                            ..Default::default()
                        };
                        install |= row(ui, entry).clicked();
                    }
                }
                for i in signed_out {
                    let a = &self.agents[i];
                    let entry = Row {
                        icon: Some((icon(a.name), theme::brand(a.name))),
                        name: a.name,
                        side: "Zaloguj ↗",
                        muted: true,
                        ..Default::default()
                    };
                    if row(ui, entry).clicked() {
                        login = Some(i);
                    }
                }
            }
        });

        separator(ui);
        let entry = Row { icon: Some((Icon::Chart, theme::MUTED)), name: "Zobacz zużycie", arrow: true, ..Default::default() };
        let mut usage = row(ui, entry).clicked();

        // limit wybranego narzędzia, jeśli je znamy
        let name = self.agents[self.pick].name;
        let report = self.usage.report.lock().unwrap().clone();
        if let Some(limit) = report.limits.get(name).and_then(|l| l.iter().max_by(|a, b| a.used.total_cmp(&b.used))) {
            separator(ui);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let plan = logins.0.get(name).map(|l| l.detail.as_str()).filter(|d| !d.is_empty());
                    let title = plan.map_or_else(|| format!("Limit {name}"), |p| format!("Limit {name} · {p}"));
                    ui.label(RichText::new(title).size(13.5).strong());
                    let text = format!("{:.0}% · {}", limit.used, limit.label.to_lowercase());
                    ui.label(RichText::new(text).size(12.0).color(theme::MUTED));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    usage |= fx::button(ui, "Szczegóły").clicked();
                });
            });
        }

        let mut close = false;
        if let Some(c) = choice {
            self.pick = c.agent;
            self.agents[c.agent].selected = c.model;
            if let Some(effort) = c.effort {
                self.agents[c.agent].effort = effort;
            }
            self.settings.last_agent = self.agents[c.agent].name.to_string();
            self.settings.save();
            close = true;
        }
        if rescan {
            let old = std::mem::replace(&mut self.agents, agents::detect(ui.ctx()));
            for a in &mut self.agents {
                if let Some(before) = old.iter().find(|b| b.name == a.name) {
                    a.selected = before.selected.clone();
                    a.effort = before.effort.clone();
                }
            }
            self.pick = self.pick.min(self.agents.len().saturating_sub(1));
        }
        if usage {
            self.show_usage = true;
            close = true;
        }
        if close {
            self.model_filter.clear();
            self.focus_composer = true;
            egui::Popup::close_all(ui.ctx());
        }
        if install {
            egui::Popup::close_all(ui.ctx());
            self.type_agy_install(ui.ctx());
        }
        if let Some(i) = login {
            // narzędzie samo poprosi o zalogowanie po uruchomieniu
            egui::Popup::close_all(ui.ctx());
            self.start(ui.ctx(), i);
        }
    }
}
