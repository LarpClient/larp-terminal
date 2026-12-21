//! Widok czatu: dymki, czynności asystenta, pytania o zgodę i pole na wiadomość.

use crate::talk::{Ask, Item, Outcome, Talk, Tool};
use crate::{fx, theme};
use eframe::egui::{
    self, text::LayoutJob, Align, Color32, FontId, Key, Layout, Modifiers, RichText, Sense, Stroke, TextFormat, Vec2,
};

const WIDTH: f32 = 780.0;
const SIZE: f32 = 14.5;

pub const PERMISSIONS: [(&str, &str, &str); 3] = [
    ("manual", "Pyta o zgodę", "Przed zmianą pliku albo poleceniem zobaczysz przyciski „Zezwól” i „Odmów”"),
    ("acceptEdits", "Sam zmienia pliki", "Pliki w projekcie zmienia bez pytania, o polecenia nadal pyta"),
    ("plan", "Tylko planuje", "Czyta i planuje, niczego nie zmienia"),
];

pub fn show(ui: &mut egui::Ui, talk: &mut Talk, agent: &str, focus: bool) {
    let ctx = ui.ctx().clone();
    talk.pump(&ctx);
    let area = ui.available_rect_before_wrap();
    let width = (area.width() - 24.0).min(WIDTH);
    let side = ((area.width() - width) / 2.0).max(0.0);

    egui::Panel::bottom(ui.scope_id().with("talk-input"))
        .frame(egui::Frame::new().inner_margin(egui::Margin { top: 6, ..Default::default() }))
        .show_separator_line(false)
        .show(ui, |ui| composer(ui, talk, agent, focus, side, width));

    let mut reply = None;
    egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("talk").stick_to_bottom(true).auto_shrink([false, false]).show(
            ui,
            |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 10.0;
                        let mut state = talk.state.lock().unwrap();
                        for (i, item) in state.items.iter().enumerate() {
                            ui.push_id(i, |ui| message(ui, item));
                        }
                        if let Some(ask) = state.asks.first_mut() {
                            reply = question(ui, ask).map(|allow| (ask.id.clone(), allow));
                        } else if let Some(since) = state.since {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(14.0).color(theme::brand(agent)));
                                let text = format!("Pracuje…  {} s", since.elapsed().as_secs());
                                ui.label(RichText::new(text).color(theme::MUTED));
                            });
                            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                        }
                        ui.add_space(12.0);
                    });
                });
            },
        );
    });
    if let Some((id, allow)) = reply {
        talk.answer(&id, allow);
    }
}

fn composer(ui: &mut egui::Ui, talk: &mut Talk, agent: &str, focus: bool, side: f32, width: f32) {
    let busy = talk.busy();
    let (mut send, mut stop) = (false, false);
    ui.horizontal(|ui| {
        ui.add_space(side);
        ui.vertical(|ui| {
            ui.set_width(width);
            if talk.waiting() > 0 {
                let text = format!("W kolejce: {}", talk.waiting());
                ui.label(RichText::new(text).size(12.0).color(theme::MUTED));
            }
            egui::Frame::new()
                .fill(if theme::solid() { theme::SURFACE } else { theme::card_fill() })
                .stroke((1.0, theme::edge()))
                .corner_radius(18.0)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(width - 30.0);
                    let id = ui.make_persistent_id("reply");
                    // Enter wysyła, Shift+Enter to nowa linia
                    if ui.memory(|m| m.has_focus(id)) {
                        send = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                    }
                    egui::ScrollArea::vertical().id_salt("reply-text").max_height(120.0).show(ui, |ui| {
                        let edit = ui.add(
                            egui::TextEdit::multiline(&mut talk.input)
                                .id(id)
                                .frame(egui::Frame::NONE)
                                .desired_rows(1)
                                .desired_width(f32::INFINITY)
                                .font(FontId::proportional(15.0))
                                .hint_text("Odpisz…"),
                        );
                        if focus {
                            edit.request_focus();
                        }
                    });
                    ui.horizontal(|ui| {
                        if agent == "Claude Code" {
                            permission_menu(ui, &mut talk.permission);
                        } else {
                            let text = if agent == "Codex" {
                                "Zmienia pliki tylko w projekcie"
                            } else {
                                "Zgody według ustawień OpenCode"
                            };
                            ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if busy {
                                stop = fx::button(ui, "■  Stop").clicked();
                            }
                            let ready = !talk.input.trim().is_empty();
                            let label = if busy { "Dodaj do kolejki" } else { "Wyślij  ➤" };
                            let button = ui.add_enabled_ui(ready, |ui| theme::primary(ui, label)).inner;
                            send |= button.clicked();
                        });
                    });
                });
        });
    });
    if stop {
        talk.stop();
    }
    if send && !talk.input.trim().is_empty() {
        let text = std::mem::take(&mut talk.input).trim().to_string();
        talk.send(ui.ctx(), text);
    }
}

fn permission_menu(ui: &mut egui::Ui, current: &mut String) {
    let name = PERMISSIONS.iter().find(|p| p.0 == current).map_or("Pyta o zgodę", |p| p.1);
    let button = fx::button(ui, format!("{name}  ▾"));
    egui::Popup::menu(&button).show(|ui| {
        ui.set_width(320.0);
        for (id, name, hint) in PERMISSIONS {
            if ui.selectable_label(current == id, name).clicked() {
                *current = id.into();
                ui.close();
            }
            ui.label(RichText::new(hint).size(11.5).color(theme::MUTED));
        }
    });
}

fn message(ui: &mut egui::Ui, item: &Item) {
    match item {
        Item::User(text) => {
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                egui::Frame::new()
                    .fill(if theme::solid() { theme::SURFACE } else { theme::card_fill() })
                    .corner_radius(16.0)
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width() * 0.8);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.add(egui::Label::new(RichText::new(text).size(SIZE)).wrap());
                        });
                    });
            });
        }
        Item::Text(text) => markdown(ui, text),
        Item::Thought(text) => {
            let title = RichText::new("Myślał…").size(12.5).color(theme::MUTED);
            egui::CollapsingHeader::new(title).id_salt("thought").show(ui, |ui| {
                ui.label(RichText::new(text).size(12.5).color(theme::MUTED));
            });
        }
        Item::Tool(tool) => tool_row(ui, tool),
        Item::Note(text) => {
            ui.label(RichText::new(text).size(12.5).color(theme::CHANGED));
        }
    }
}

/// Jedna czynność: zwinięta w linijkę, po kliknięciu widać szczegóły.
fn tool_row(ui: &mut egui::Ui, tool: &Tool) {
    let (mark, color) = match tool.outcome {
        Outcome::Running => ("●", theme::CHANGED),
        Outcome::Done => ("✔", theme::ADDED),
        Outcome::Failed => ("✖", theme::REMOVED),
    };
    let mut job = LayoutJob::default();
    let format = |size: f32, color: Color32| TextFormat::simple(FontId::proportional(size), color);
    job.append(mark, 0.0, format(12.0, color));
    job.append(&tool.title, 8.0, format(13.5, theme::TEXT));
    let short: String = tool.detail.lines().next().unwrap_or_default().chars().take(80).collect();
    job.append(&short, 8.0, TextFormat::simple(FontId::monospace(12.0), theme::MUTED));
    egui::CollapsingHeader::new(job).id_salt("tool").show(ui, |ui| {
        if tool.detail.chars().count() > 80 || tool.detail.contains('\n') {
            code(ui, &tool.detail, "");
        }
        if let Some((old, new)) = &tool.change {
            change(ui, old, new);
        }
        if !tool.output.trim().is_empty() {
            code(ui, tool.output.trim_end(), "");
        }
    });
}

/// Usunięte na czerwono, dodane na zielono.
fn change(ui: &mut egui::Ui, old: &str, new: &str) {
    egui::Frame::new().fill(theme::BG).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("change").max_height(220.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (text, sign, color) in [(old, "−", theme::REMOVED), (new, "+", theme::ADDED)] {
                for line in text.lines() {
                    ui.label(RichText::new(format!("{sign} {line}")).monospace().size(12.0).color(color));
                }
            }
        });
    });
}

/// Karta z prośbą o zgodę albo pytaniem. `Some(true)` = zgoda lub wysłana odpowiedź.
fn question(ui: &mut egui::Ui, ask: &mut Ask) -> Option<bool> {
    let mut reply = None;
    egui::Frame::new()
        .fill(if theme::solid() { theme::PANEL } else { theme::card_fill() })
        .stroke(Stroke::new(1.0, theme::CHANGED))
        .corner_radius(14.0)
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if ask.questions.is_empty() {
                ui.label(RichText::new(format!("Mogę? {}", ask.title)).size(SIZE).strong());
                if !ask.detail.is_empty() {
                    code(ui, &ask.detail, "");
                }
                if let Some((old, new)) = &ask.change {
                    change(ui, old, new);
                }
                ui.horizontal(|ui| {
                    if theme::primary(ui, "Zezwól").clicked() {
                        reply = Some(true);
                    }
                    if fx::button(ui, "Odmów").clicked() {
                        reply = Some(false);
                    }
                });
                return;
            }
            for (n, q) in ask.questions.iter_mut().enumerate() {
                ui.label(RichText::new(&q.text).size(SIZE).strong());
                for (i, (label, hint)) in q.options.iter().enumerate() {
                    ui.push_id((n, i), |ui| {
                        let chosen = q.chosen.contains(&i);
                        if ui.selectable_label(chosen, RichText::new(label).size(SIZE)).clicked() {
                            if !q.many {
                                q.chosen.clear();
                            }
                            if chosen && q.many {
                                q.chosen.retain(|c| *c != i);
                            } else {
                                q.chosen.push(i);
                            }
                        }
                        if !hint.is_empty() {
                            ui.label(RichText::new(hint).size(11.5).color(theme::MUTED));
                        }
                    });
                }
            }
            let ready = ask.questions.iter().all(|q| !q.chosen.is_empty());
            ui.horizontal(|ui| {
                if ui.add_enabled_ui(ready, |ui| theme::primary(ui, "Odpowiedz")).inner.clicked() {
                    reply = Some(true);
                }
                if fx::button(ui, "Pomiń").clicked() {
                    reply = Some(false);
                }
            });
        });
    reply
}

fn code(ui: &mut egui::Ui, text: &str, language: &str) {
    egui::Frame::new().fill(theme::BG).stroke((1.0, theme::edge())).corner_radius(10.0).inner_margin(10.0).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(language).size(11.0).color(theme::MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let copy = egui::Label::new(RichText::new("Kopiuj").size(11.0).color(theme::MUTED));
                    let copy = ui.add(copy.selectable(false).sense(Sense::click()));
                    if copy.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ui.ctx().copy_text(text.to_string());
                    }
                });
            });
            egui::ScrollArea::both().id_salt(("code", text.len())).max_height(320.0).show(ui, |ui| {
                if language.is_empty() {
                    let text = RichText::new(text).monospace().size(12.5);
                    ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                } else {
                    let style = ui.style().clone();
                    let look = egui_extras::syntax_highlighting::CodeTheme::from_style(&style);
                    let job = egui_extras::syntax_highlighting::highlight(ui.ctx(), &style, &look, text, language);
                    ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                }
            });
        },
    );
}

/// Kawałek linijki: zwykły, pogrubiony albo kod.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Style {
    Plain,
    Bold,
    Code,
}

/// Dzieli linijkę po `**` i odwrotnych apostrofach.
fn spans(line: &str) -> Vec<(Style, &str)> {
    let mut out = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let next = [("**", Style::Bold), ("`", Style::Code)]
            .into_iter()
            .filter_map(|(mark, style)| {
                let start = rest.find(mark)?;
                let inner = &rest[start + mark.len()..];
                let end = inner.find(mark).filter(|e| *e > 0)?;
                Some((start, mark.len(), end, style))
            })
            .min_by_key(|found| found.0);
        let Some((start, mark, end, style)) = next else {
            out.push((Style::Plain, rest));
            break;
        };
        if start > 0 {
            out.push((Style::Plain, &rest[..start]));
        }
        out.push((style, &rest[start + mark..start + mark + end]));
        rest = &rest[start + 2 * mark + end..];
    }
    out
}

fn line(ui: &mut egui::Ui, text: &str, size: f32, strong: bool) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    for (style, part) in spans(text) {
        let mut format = TextFormat::simple(FontId::proportional(size), theme::TEXT);
        match style {
            Style::Plain if !strong => {}
            Style::Plain | Style::Bold => format.color = Color32::WHITE,
            Style::Code => {
                format.font_id = FontId::monospace(size - 1.5);
                format.background = Color32::from_white_alpha(20);
            }
        }
        format.line_height = Some(size * 1.5);
        job.append(part, 0.0, format);
    }
    ui.add(egui::Label::new(job).wrap());
}

/// Uproszczony markdown: nagłówki, listy, pogrubienia, kod i tabele.
fn markdown(ui: &mut egui::Ui, text: &str) {
    ui.spacing_mut().item_spacing.y = 4.0;
    let mut lines = text.lines().peekable();
    let mut block = 0;
    while let Some(raw) = lines.next() {
        let trimmed = raw.trim_start();
        let indent = ((raw.len() - trimmed.len()) as f32 * 7.0).min(60.0);
        block += 1;
        if let Some(language) = trimmed.strip_prefix("```") {
            let mut body = Vec::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                body.push(l);
            }
            let language = if language.trim().is_empty() { "txt" } else { language.trim() };
            ui.push_id(block, |ui| code(ui, &body.join("\n"), language));
        } else if trimmed.starts_with('|') {
            let mut rows = vec![trimmed];
            while let Some(next) = lines.next_if(|l| l.trim_start().starts_with('|')) {
                rows.push(next.trim_start());
            }
            ui.push_id(block, |ui| code(ui, &rows.join("\n"), ""));
        } else if trimmed.is_empty() {
            ui.add_space(5.0);
        } else if trimmed.starts_with('#') {
            line(ui, trimmed.trim_start_matches('#').trim_start(), SIZE + 3.0, true);
        } else if let Some(item) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            ui.horizontal_top(|ui| {
                ui.add_space(indent + 4.0);
                ui.label(RichText::new("•").size(SIZE).color(theme::MUTED));
                ui.allocate_ui(Vec2::new(ui.available_width(), 0.0), |ui| line(ui, item, SIZE, false));
            });
        } else {
            line(ui, trimmed, SIZE, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_bold_and_code() {
        assert_eq!(
            spans("a **b** `c` d ** e"),
            vec![(Style::Plain, "a "), (Style::Bold, "b"), (Style::Plain, " "), (Style::Code, "c"), (Style::Plain, " d ** e")]
        );
    }
}
