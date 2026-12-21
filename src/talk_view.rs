//! Widok czatu: dymki, czynności asystenta, pytania o zgodę i pole na wiadomość.

use crate::agents::Agent;
use crate::picker::{has_effort, pretty, EFFORTS};
use crate::talk::{Ask, Item, Outcome, Seat, Stage, State, Talk, Tool};
use crate::{fx, theme};
use eframe::egui::{
    self, text::LayoutJob, Align, Color32, FontId, Key, Layout, Modifiers, RichText, Sense, Stroke, TextFormat, Vec2,
};

const WIDTH: f32 = 780.0;
const SIZE: f32 = 14.5;

pub const PERMISSIONS: [(&str, &str, &str); 4] = [
    ("manual", "Pyta o zgodę", "Przed zmianą pliku albo poleceniem zobaczysz przyciski „Zezwól” i „Odmów”"),
    ("acceptEdits", "Sam zmienia pliki", "Pliki w projekcie zmienia bez pytania, o polecenia nadal pyta"),
    ("plan", "Tylko planuje", "Czyta i planuje, niczego nie zmienia"),
    (crate::talk::FULL, "⚠ Pełny dostęp", "O nic nie pyta: polecenia i pliki na całym komputerze"),
];

pub fn show(ui: &mut egui::Ui, talk: &mut Talk, agents: &[Agent], focus: bool) {
    let ctx = ui.ctx().clone();
    talk.pump(&ctx);
    let area = ui.available_rect_before_wrap();
    // gdy kilka AI pracuje naraz, czat robi się szerszy, żeby zmieściły się obok siebie
    let widest = if talk.active.len() > 1 { 1400.0 } else { WIDTH };
    let width = (area.width() - 24.0).min(widest);
    let side = ((area.width() - width) / 2.0).max(0.0);

    egui::Panel::bottom(ui.scope_id().with("talk-input"))
        .frame(egui::Frame::new().inner_margin(egui::Margin { top: 6, ..Default::default() }))
        .show_separator_line(false)
        .show(ui, |ui| composer(ui, talk, agents, focus, side, width));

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
                        history(ui, talk, width);
                        if talk.busy() {
                            live(ui, talk, &mut reply);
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

/// Rysuje tylko to, co widać: długie rozmowy nie obciążają wtedy komputera.
fn history(ui: &mut egui::Ui, talk: &Talk, width: f32) {
    let chat = std::ptr::from_ref(talk) as usize;
    let seen = ui.clip_rect().expand(600.0);
    for (i, item) in talk.log.iter().enumerate() {
        let id = egui::Id::NULL.with((chat, i, "height"));
        let top = ui.cursor().top();
        if let Some((w, height)) = ui.data(|d| d.get_temp::<(f32, f32)>(id))
            && w == width
            && (top > seen.bottom() || top + height < seen.top())
        {
            ui.allocate_space(Vec2::new(width, height));
            continue;
        }
        let height = ui.push_id(i, |ui| message(ui, item)).response.rect.height();
        ui.data_mut(|d| d.insert_temp(id, (width, height)));
    }
}

/// Dopisuje do wiadomości ścieżki w cudzysłowach; asystenci otwierają pliki i foldery z dysku.
pub fn attach(input: &mut String, paths: &[std::path::PathBuf]) {
    for path in paths {
        if !input.is_empty() && !input.ends_with(char::is_whitespace) {
            input.push(' ');
        }
        input.push_str(&format!("\"{}\" ", path.display()));
    }
}

/// Wklejanie do pola: zrzut ekranu zapisujemy jako plik, a pliki skopiowane w Eksploratorze
/// dopisujemy jako ścieżki.
pub fn paste_image(ui: &egui::Ui, field: egui::Id, input: &mut String) {
    if !ui.memory(|m| m.has_focus(field)) {
        return;
    }
    let (images, paste) = ui.input(|i| {
        let images: Vec<_> = i
            .events
            .iter()
            .filter_map(|e| if let egui::Event::PasteImage(img) = e { Some(img.clone()) } else { None })
            .collect();
        (images, i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))))
    });
    if paste {
        let files = crate::win::clipboard_files();
        if !files.is_empty() {
            attach(input, &files);
        }
    }
    for picture in images {
        let folder = crate::store::dir().with_file_name("paste");
        let file = folder.join(format!("{}.png", crate::store::new_id()));
        let bytes: Vec<u8> = picture.pixels().iter().flat_map(|p| p.to_array()).collect();
        let (w, h) = (picture.width() as u32, picture.height() as u32);
        let saved = std::fs::create_dir_all(&folder).is_ok()
            && image::save_buffer(&file, &bytes, w, h, image::ExtendedColorType::Rgba8).is_ok();
        if saved {
            attach(input, &[file]);
        }
    }
}

/// Odpowiedzi, które właśnie powstają: jedna na całą szerokość albo kilka kolumn obok siebie.
fn live(ui: &mut egui::Ui, talk: &Talk, reply: &mut Option<(String, bool)>) {
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    let what = match talk.stage {
        Stage::Plan => "układa plan i dzieli role",
        Stage::Check => "sprawdza całość",
        _ => "pracuje",
    };
    if talk.active.len() == 1 {
        let index = talk.active[0];
        let seat = &talk.seats[index];
        if talk.seats.len() > 1 {
            speaker(ui, &seat.agent, &talk.label(index));
        }
        let mut state = seat.state.lock().unwrap();
        ui.push_id("live", |ui| answer(ui, &mut state, &seat.agent, what, reply));
        if talk.stage == Stage::Plan {
            let text = "Reszta czeka na plan lidera. Jak go skończy, ruszą wszystkie naraz.";
            ui.label(RichText::new(text).size(12.0).color(theme::MUTED));
        }
        return;
    }
    let text = format!("Pracują jednocześnie: {}", talk.active.len());
    ui.label(RichText::new(text).size(12.5).color(theme::MUTED));
    let per_row = talk.active.len().min(((ui.available_width() / 340.0) as usize).clamp(1, 4));
    for (row, chunk) in talk.active.chunks(per_row).enumerate() {
        ui.columns(per_row, |columns| {
            for (column, &index) in chunk.iter().enumerate() {
                let ui = &mut columns[column];
                let seat = &talk.seats[index];
                let lane = ui.max_rect();
                // obcinamy tylko na boki; wysokość kolumny dopiero powstaje
                let mut clip = ui.clip_rect();
                clip.min.x = clip.min.x.max(lane.left() - 1.0);
                clip.max.x = clip.max.x.min(lane.right() + 1.0);
                ui.set_clip_rect(clip);
                let inner = lane.width() - 22.0;
                let card = egui::Frame::new()
                    .fill(if theme::solid() { theme::PANEL } else { theme::card_fill() })
                    .stroke((1.0, theme::edge()))
                    .corner_radius(14.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.set_width(inner);
                        ui.set_max_width(inner);
                        speaker(ui, &seat.agent, &talk.label(index));
                        let role = egui::Label::new(RichText::new(&seat.role).size(12.0).color(theme::MUTED));
                        ui.add(role.truncate()).on_hover_text(&seat.role);
                        ui.separator();
                        let mut state = seat.state.lock().unwrap();
                        egui::ScrollArea::vertical()
                            .id_salt(("lane", row, column))
                            .stick_to_bottom(true)
                            .max_height(360.0)
                            .min_scrolled_height(360.0)
                            .show(ui, |ui| {
                                ui.set_max_width(inner);
                                ui.spacing_mut().item_spacing.y = 8.0;
                                if state.since.is_none() {
                                    for (i, item) in state.items.iter().enumerate() {
                                        ui.push_id(i, |ui| message(ui, item));
                                    }
                                    ui.label(RichText::new("✔ Skończone, czeka na resztę").color(theme::ADDED));
                                } else {
                                    answer(ui, &mut state, &seat.agent, what, reply);
                                }
                            });
                        });
                    });
                theme::glass_slab(ui.painter(), card.response.rect, 16.0);
            }
        });
    }
}

/// Wpisy jednej odpowiedzi, a pod nimi prośba o zgodę albo znak, że trwa praca.
fn answer(ui: &mut egui::Ui, state: &mut State, agent: &str, what: &str, reply: &mut Option<(String, bool)>) {
    for (i, item) in state.items.iter().enumerate() {
        ui.push_id(i, |ui| message(ui, item));
    }
    if let Some(ask) = state.asks.first_mut() {
        if let Some(allow) = question(ui, ask) {
            *reply = Some((ask.id.clone(), allow));
        }
    } else if let Some(since) = state.since {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(14.0).color(theme::brand(agent)));
            let text = format!("{what}…  {} s", since.elapsed().as_secs());
            ui.label(RichText::new(text).color(theme::MUTED));
        });
    }
}

fn speaker(ui: &mut egui::Ui, agent: &str, name: &str) {
    ui.label(RichText::new(format!("●  {name}")).size(12.5).color(theme::brand(agent)).strong());
}

fn composer(ui: &mut egui::Ui, talk: &mut Talk, agents: &[Agent], focus: bool, side: f32, width: f32) {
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
            let field = egui::Frame::new()
                .fill(if theme::solid() { theme::SURFACE } else { theme::card_fill() })
                .stroke((1.0, theme::edge()))
                .corner_radius(18.0)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(width - 30.0);
                    let id = ui.make_persistent_id("reply");
                    paste_image(ui, id, &mut talk.input);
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
                    ui.horizontal_wrapped(|ui| seats(ui, talk, agents, busy));
                    ui.horizontal(|ui| {
                        permission_menu(ui, &mut talk.permission);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if busy {
                                stop = fx::button(ui, "■  Stop").clicked();
                            }
                            let ready = !talk.input.trim().is_empty();
                            let label = if busy { "Dodaj do kolejki" } else { "Wyślij  ➤" };
                            let button = ui.add_enabled_ui(ready, |ui| theme::primary(ui, label)).inner;
                            send |= button.clicked();
                            crate::voice::mic_button(ui, id, &mut talk.input);
                        });
                    });
                });
            theme::glass_slab(ui.painter(), field.response.rect, 20.0);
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

/// Lista modeli pod przyciskiem. Zwraca (numer narzędzia, model) po wyborze.
pub fn model_menu(button: &egui::Response, agents: &[Agent], filter: &mut String) -> Option<(usize, Option<String>)> {
    let mut picked = None;
    egui::Popup::menu(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        picked = model_rows(ui, agents, filter);
        if picked.is_some() {
            ui.close();
        }
    });
    picked
}

fn model_rows(ui: &mut egui::Ui, agents: &[Agent], filter: &mut String) -> Option<(usize, Option<String>)> {
    let mut picked = None;
    ui.set_width(300.0);
    ui.add(egui::TextEdit::singleline(filter).hint_text("Szukaj modelu…").desired_width(f32::INFINITY));
    let wanted = filter.to_lowercase();
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        for (index, a) in agents.iter().enumerate().filter(|(_, a)| crate::talk::supports(a.name)) {
            ui.add_space(4.0);
            ui.label(RichText::new(a.name).size(12.0).color(theme::brand(a.name)).strong());
            let models = a.models.lock().unwrap().clone();
            for model in std::iter::once(None).chain(models.into_iter().map(Some)) {
                let (name, free) = pretty(a.name, model.as_deref());
                if !format!("{} {name}", a.name).to_lowercase().contains(&wanted) {
                    continue;
                }
                let text = if free { format!("{name}   · darmowy") } else { name };
                if ui.add(egui::Button::new(text).frame(false).min_size(Vec2::new(280.0, 24.0))).clicked() {
                    picked = Some((index, model));
                }
            }
        }
    });
    picked
}

/// Modele w tej rozmowie: każdy można podmienić albo usunąć, da się też dodać kolejny.
fn seats(ui: &mut egui::Ui, talk: &mut Talk, agents: &[Agent], busy: bool) {
    let filter_id = ui.scope_id().with("seat-filter");
    let mut filter: String = ui.data_mut(|d| d.get_temp(filter_id).unwrap_or_default());
    let (mut change, mut remove, mut add, mut lead) = (None, None, None, None);
    let several = talk.seats.len() > 1;
    for (i, seat) in talk.seats.iter().enumerate() {
        ui.push_id(i, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                let dot = RichText::new("●").color(theme::brand(&seat.agent));
                ui.label(dot);
                let button = fx::button(ui, format!("{}  ▾", seat.name()))
                    .on_hover_text("Zmień model albo AI, rozmowa zostaje");
                egui::Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    if let Some((index, model)) = model_rows(ui, agents, &mut filter) {
                        let a = &agents[index];
                        change = Some((i, Seat::new(a.name, &a.exe, model, seat.effort.clone())));
                        ui.close();
                    }
                    if has_effort(&seat.agent) {
                        ui.separator();
                        ui.label(RichText::new("Poziom myślenia").size(12.0).color(theme::MUTED));
                        ui.horizontal_wrapped(|ui| {
                            let options = std::iter::once((None, "Domyślny"))
                                .chain(EFFORTS.iter().map(|(id, name)| (Some(id.to_string()), *name)));
                            for (value, name) in options {
                                if ui.selectable_label(seat.effort == value, name).clicked()
                                    && let Some(a) = agents.iter().find(|a| a.name == seat.agent)
                                {
                                    change = Some((i, Seat::new(a.name, &a.exe, seat.model.clone(), value)));
                                    ui.close();
                                }
                            }
                        });
                    }
                    if several {
                        ui.separator();
                        if i > 0 && ui.button("Ustaw jako lidera").clicked() {
                            lead = Some(i);
                            ui.close();
                        }
                        if ui.button("Usuń z rozmowy").clicked() {
                            remove = Some(i);
                            ui.close();
                        }
                    }
                });
            });
        });
    }
    ui.add_enabled_ui(!busy, |ui| {
        let button = fx::button(ui, "+ Dodaj AI").on_hover_text("Zespół: dzielą się rolami i pracują jednocześnie");
        add = model_menu(&button, agents, &mut filter);
    });
    ui.data_mut(|d| d.insert_temp(filter_id, filter));
    if several {
        let text = format!("Lider: {} (planuje i sprawdza)", talk.label(0));
        ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
    }
    if let Some((i, seat)) = change {
        talk.change(i, seat);
    }
    if let Some(i) = remove {
        talk.remove(i);
    }
    if let Some(i) = lead {
        talk.lead(i);
    }
    if let Some((index, model)) = add {
        let a = &agents[index];
        talk.seats.push(Seat::new(a.name, &a.exe, model, None));
    }
}

pub fn permission_menu(ui: &mut egui::Ui, current: &mut String) {
    let name = PERMISSIONS.iter().find(|p| p.0 == current).map_or("Pyta o zgodę", |p| p.1);
    let full = current == crate::talk::FULL;
    let label = RichText::new(format!("{name}  ▾"));
    let button = fx::button(ui, if full { label.color(theme::REMOVED) } else { label });
    let asking = button.id.with("confirm-full");
    egui::Popup::menu(&button).show(|ui| {
        ui.set_width(340.0);
        for (id, name, hint) in PERMISSIONS {
            if ui.selectable_label(current == id, name).clicked() {
                // pełny dostęp włącza się dopiero po potwierdzeniu
                if id == crate::talk::FULL && current != id {
                    ui.data_mut(|d| d.insert_temp(asking, true));
                } else {
                    *current = id.into();
                }
                ui.close();
            }
            ui.label(RichText::new(hint).size(11.5).color(theme::MUTED));
        }
        ui.separator();
        let note = "Trzy pierwsze tryby dotyczą Claude'a. Codex zmienia wtedy pliki tylko w projekcie, \
                    a OpenCode działa według swoich ustawień.";
        ui.label(RichText::new(note).size(11.5).color(theme::MUTED));
    });

    if !ui.data(|d| d.get_temp(asking).unwrap_or(false)) {
        return;
    }
    let (mut yes, mut no) = (false, false);
    let modal = egui::Modal::new(asking).show(ui.ctx(), |ui| {
        ui.set_width(440.0);
        ui.label(RichText::new("Włączyć pełny dostęp?").size(18.0).strong().color(theme::REMOVED));
        ui.label(
            "Wszystkie AI będą mogły bez pytania uruchamiać dowolne polecenia oraz zmieniać i kasować pliki \
             na całym komputerze, także poza projektem. Pomyłki AI nie da się wtedy zatrzymać przed szkodą, \
             a skasowanych plików można nie odzyskać.",
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            no = theme::primary(ui, "Nie, zostaw").clicked();
            yes = fx::button(ui, RichText::new("Włącz pełny dostęp").color(theme::REMOVED)).clicked();
        });
    });
    if yes {
        *current = crate::talk::FULL.into();
    }
    if yes || no || modal.should_close() {
        ui.data_mut(|d| d.remove::<bool>(asking));
    }
}

fn message(ui: &mut egui::Ui, item: &Item) {
    match item {
        Item::User(text) => {
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let bubble = egui::Frame::new()
                    .fill(if theme::solid() { theme::SURFACE } else { theme::card_fill() })
                    .corner_radius(16.0)
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        // dymek tak szeroki jak tekst, najwyżej 80% rozmowy
                        let widest = ui.available_width() * 0.8;
                        let font = FontId::proportional(SIZE);
                        let needed = ui.fonts_mut(|f| f.layout(text.clone(), font, theme::TEXT, widest).size().x);
                        ui.set_width(needed.min(widest) + 1.0);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.add(egui::Label::new(RichText::new(text).size(SIZE)).wrap());
                        });
                    });
                theme::glass_slab(ui.painter(), bubble.response.rect, 16.0);
            });
        }
        Item::Speaker { agent, name } => {
            ui.add_space(6.0);
            speaker(ui, agent, name);
        }
        Item::Text(text) => {
            markdown(ui, text);
            let copy = egui::Label::new(RichText::new("Kopiuj").size(11.0).color(theme::MUTED));
            let copy = ui.add(copy.selectable(false).sense(Sense::click()));
            if copy.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Kopiuje całą odpowiedź").clicked() {
                ui.ctx().copy_text(text.clone());
            }
        }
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
    let room = ui.available_width() - 70.0 - tool.title.chars().count() as f32 * 7.5;
    let fits = (room / 7.0).clamp(0.0, 80.0) as usize;
    let first = tool.detail.lines().next().unwrap_or_default();
    let mut short: String = first.chars().take(fits).collect();
    if fits > 0 && first.chars().count() > fits {
        short.push('…');
    }
    job.append(&short, 8.0, TextFormat::simple(FontId::monospace(12.0), theme::MUTED));
    egui::CollapsingHeader::new(job).id_salt("tool").show(ui, |ui| {
        if short != tool.detail {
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
