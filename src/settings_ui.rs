//! Okno ustawień: tło, animacje, kolor, co pokazywać.

use crate::background;
use crate::fx::{self, Look};
use crate::settings::{Animation, Background, ACCENTS};
use crate::{theme, App};
use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Stroke, StrokeKind, Vec2};

const TILES: [Background; 9] = [
    Background::Stars,
    Background::Aurora,
    Background::Sunset,
    Background::Ocean,
    Background::Forest,
    Background::Plain,
    Background::Lucid,
    Background::LiquidGlass,
    Background::Image,
];

const ANIMATIONS: [(Animation, &str); 5] = [
    (Animation::Shine, "Połysk"),
    (Animation::Neon, "Neon"),
    (Animation::Spring, "Sprężyna"),
    (Animation::Soft, "Unoszenie"),
    (Animation::Off, "Brak"),
];

fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(Color32::from_white_alpha(8))
        .corner_radius(14.0)
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::heading(ui, title);
            ui.add_space(4.0);
            add(ui);
        });
    ui.add_space(4.0);
}

impl App {
    fn pick_image(&mut self) {
        let dialog = rfd::FileDialog::new().add_filter("Zdjęcia", &["png", "jpg", "jpeg", "webp"]);
        if let Some(path) = dialog.pick_file() {
            self.settings.image = Some(path.to_string_lossy().into_owned());
            self.settings.background = Background::Image;
        }
    }

    pub fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        let height = (ctx.content_rect().height() - 110.0).max(300.0);
        egui::Window::new("Ustawienia")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::RIGHT_TOP, [-12.0, 52.0])
            .default_height(height)
            .show(ctx, |ui| {
                ui.set_width(504.0);
                egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                    section(ui, "TŁO", |ui| self.background_settings(ui));
                    section(ui, "ANIMACJA PRZYCISKÓW  (najedź, żeby zobaczyć)", |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (kind, label) in ANIMATIONS {
                                let look = if self.settings.animation == kind { Look::Primary } else { Look::Normal };
                                if fx::styled(ui, label.into(), look, kind).clicked() {
                                    self.settings.animation = kind;
                                }
                                ui.add_space(4.0);
                            }
                        });
                    });
                    section(ui, "KOLOR", |ui| {
                        ui.horizontal(|ui| {
                            for (i, (name, color)) in ACCENTS.iter().enumerate() {
                                let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                                let grow = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
                                let color = Color32::from_rgb(color[0], color[1], color[2]);
                                ui.painter().circle_filled(rect.center(), 11.0 + 3.0 * grow, color);
                                if self.settings.accent == i {
                                    ui.painter().circle_stroke(rect.center(), 15.0, Stroke::new(2.0, theme::TEXT));
                                }
                                if response.on_hover_text(*name).clicked() {
                                    self.settings.accent = i;
                                }
                            }
                        });
                    });
                    section(ui, "WIELKOŚĆ NAPISÓW", |ui| {
                        ui.horizontal(|ui| {
                            if fx::button(ui, "A−").clicked() {
                                self.settings.zoom = (self.settings.zoom - 0.1).max(0.6);
                            }
                            ui.label(format!("{:.0}%", self.settings.zoom * 100.0));
                            if fx::button(ui, "A+").clicked() {
                                self.settings.zoom = (self.settings.zoom + 0.1).min(2.0);
                            }
                        });
                    });
                    section(ui, "EDYTOR KODU", |ui| {
                        ui.horizontal(|ui| {
                            if fx::button(ui, "A−").clicked() {
                                self.settings.font_size = (self.settings.font_size - 1.0).max(9.0);
                            }
                            ui.label(format!("{:.0} pt", self.settings.font_size));
                            if fx::button(ui, "A+").clicked() {
                                self.settings.font_size = (self.settings.font_size + 1.0).min(24.0);
                            }
                        });
                        fx::toggle(ui, &mut self.settings.word_wrap, "Zawijaj długie linie (Alt+Z)");
                        fx::toggle(ui, &mut self.settings.autosave, "Zapisuj pliki same");
                        fx::toggle(ui, &mut self.settings.minimap, "Minimapa");
                    });
                    section(ui, "O PROGRAMIE", crate::update::about);
                    section(ui, "CO POKAZYWAĆ", |ui| {
                        fx::toggle(ui, &mut self.show_side, "Pasek boczny");
                        fx::toggle(ui, &mut self.show_chat, "Czat obok kodu");
                        fx::toggle(ui, &mut self.settings.show_media, "Pasek muzyki");
                        fx::toggle(ui, &mut self.settings.check_updates, "Sprawdzaj aktualizacje");
                        fx::toggle(ui, &mut self.settings.close_to_tray, "Po zamknięciu działaj dalej przy zegarku");
                    });
                    section(ui, "ASYSTENCI", |ui| {
                        fx::toggle(ui, &mut self.settings.follow, "Otwieraj zmienione pliki same");
                        fx::toggle(ui, &mut self.settings.notify, "Daj znać, gdy asystent skończy");
                        ui.add_space(4.0);
                        if fx::button(ui, "Wspólne notatki dla wszystkich AI")
                            .on_hover_text("Tworzy AGENTS.md i CLAUDE.md w tym projekcie")
                            .clicked()
                        {
                            self.shared_notes();
                        }
                    });
                });
            });
        self.show_settings &= open;
        if self.settings != self.saved_settings {
            self.apply_look(ctx);
            // zapis dopiero po puszczeniu suwaka
            if !ctx.input(|i| i.pointer.any_down()) {
                self.saved_settings = self.settings.clone();
                self.settings.save();
            }
        }
    }

    fn background_settings(&mut self, ui: &mut egui::Ui) {
        let time = ui.input(|i| i.time);
        egui::Grid::new("backgrounds").spacing([8.0, 8.0]).show(ui, |ui| {
            for (n, kind) in TILES.into_iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(110.0, 76.0), Sense::click());
                let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.18);
                let picture = rect.shrink(3.0 - 3.0 * hover);
                let painter = ui.painter().with_clip_rect(picture.intersect(ui.clip_rect()));
                background::paint(&painter, picture, &self.settings, kind, time, self.image.as_ref().map(|i| &i.1));
                let selected = self.settings.background == kind;
                let edge = if selected { theme::accent() } else { Color32::from_white_alpha(40) };
                ui.painter().rect_stroke(picture, 6.0, Stroke::new(if selected { 3.0 } else { 1.0 }, edge), StrokeKind::Inside);
                let label = picture.center_bottom() - Vec2::new(0.0, 10.0);
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(label, Vec2::new(picture.width() - 10.0, 17.0)),
                    6.0,
                    Color32::from_black_alpha(150),
                );
                ui.painter().text(label, Align2::CENTER_CENTER, background::name(kind), FontId::proportional(12.0), Color32::WHITE);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    if kind == Background::Image && self.settings.image.is_none() {
                        self.pick_image();
                    } else {
                        self.settings.background = kind;
                    }
                }
                if n % 4 == 3 {
                    ui.end_row();
                }
            }
        });
        ui.add_space(6.0);
        let kind = self.settings.background;
        if kind == Background::Image {
            ui.horizontal(|ui| {
                if fx::button(ui, "Wybierz inne zdjęcie").clicked() {
                    self.pick_image();
                }
                ui.add(egui::Slider::new(&mut self.settings.dim, 0.0..=0.85).show_value(false).text("przyciemnienie"));
            });
        }
        if kind == Background::Stars {
            ui.add(egui::Slider::new(&mut self.settings.star_density, 0.2..=2.5).show_value(false).text("ile gwiazd"));
        }
        if background::animated(kind) && kind != Background::LiquidGlass {
            ui.add(egui::Slider::new(&mut self.settings.speed, 0.2..=3.0).show_value(false).text("jak szybko się rusza"));
        }
        if matches!(kind, Background::Lucid | Background::LiquidGlass) {
            ui.add(egui::Slider::new(&mut self.settings.see_through, 0.05..=0.95).show_value(false).text("jak bardzo prześwituje"));
            let mut soft = self.settings.blur != 0;
            if fx::toggle(ui, &mut soft, "Lekkie rozmycie tła").changed() || soft != (self.settings.blur != 0) {
                self.settings.blur = u8::from(soft);
            }
            if self.settings.blur != 0 && !crate::win::transparency_enabled() {
                let text = "Rozmycie nie działa: w Windowsie są wyłączone „Efekty przezroczystości”.";
                ui.label(RichText::new(text).color(theme::CHANGED));
                if fx::button(ui, "Otwórz ustawienia Windows").clicked() {
                    let _ = std::process::Command::new("explorer.exe").arg("ms-settings:personalization-colors").spawn();
                }
            }
            if kind == Background::LiquidGlass {
                ui.add(egui::Slider::new(&mut self.settings.speed, 0.2..=3.0).show_value(false).text("jak szybko płynie światło"));
            }
            ui.label(RichText::new("Widać pulpit i inne programy, a napisy zostają ostre.").color(theme::MUTED));
        } else if kind != Background::Plain {
            fx::toggle(ui, &mut self.settings.top_only, "Tło tylko na górnym pasku");
        } else {
            ui.label(RichText::new("Spokojne, jednolite tło bez ruchu.").color(theme::MUTED));
        }
    }
}
