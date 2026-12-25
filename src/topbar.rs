//! Górny pasek w jednym rzędzie: karty projektów po lewej, narzędzia po prawej.
//! Wszystkie ikonki rysujemy sami.

use crate::palette::Command;
use crate::{name_of, theme, window, App};
use eframe::egui::{
    self, Align, Color32, Layout, Pos2, Rect, Response, RichText, Sense, Shape, Stroke,
    StrokeKind, Vec2,
};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub enum Icon {
    Plus,
    Hammer,
    Play,
    Grid,
    Chart,
    Panel,
    Sidebar,
    Search,
    Gear,
    Folder,
    Monitor,
    Spark,
    Logo,
    Burst,
    Hex,
    Square,
    Refresh,
    Chat,
    Branch,
    List,
    NewFile,
    NewFolder,
    Collapse,
    Close,
    Wide,
    Tasks,
}

pub fn draw(painter: &egui::Painter, icon: Icon, c: Pos2, color: Color32) {
    let p = |x: f32, y: f32| c + Vec2::new(x, y);
    let line = Stroke::new(1.6, color);
    let segment = |a: Pos2, b: Pos2| {
        painter.line_segment([a, b], line);
    };
    match icon {
        Icon::Plus => {
            segment(p(-6.0, 0.0), p(6.0, 0.0));
            segment(p(0.0, -6.0), p(0.0, 6.0));
        }
        Icon::Hammer => {
            // trzonek i obuch pod kątem
            painter.line_segment([p(-6.0, 7.0), p(1.0, 0.0)], Stroke::new(2.4, color));
            painter.add(Shape::convex_polygon(
                vec![p(-2.0, -4.0), p(2.0, -8.0), p(8.0, -2.0), p(4.0, 2.0)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(
                vec![p(-4.0, -7.0), p(7.0, 0.0), p(-4.0, 7.0)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Grid => {
            for (x, y) in [(-7.0, -7.0), (1.0, -7.0), (-7.0, 1.0), (1.0, 1.0)] {
                painter.rect_stroke(Rect::from_min_size(p(x, y), Vec2::splat(6.0)), 1.5, line, StrokeKind::Inside);
            }
        }
        Icon::Chart => {
            for (x, h) in [(-5.0, 6.0), (0.0, 12.0), (5.0, 9.0)] {
                painter.line_segment([p(x, 7.0), p(x, 7.0 - h)], Stroke::new(2.8, color));
            }
        }
        Icon::Sidebar => {
            painter.rect_stroke(Rect::from_min_max(p(-8.0, -6.5), p(8.0, 6.5)), 2.5, line, StrokeKind::Middle);
            painter.rect_filled(Rect::from_min_max(p(-6.5, -5.0), p(-2.5, 5.0)), 1.0, color);
        }
        Icon::Search => {
            painter.circle_stroke(p(-1.5, -1.5), 5.0, line);
            segment(p(2.3, 2.3), p(7.0, 7.0));
        }
        Icon::Gear => {
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let dir = Vec2::new(a.cos(), a.sin());
                painter.line_segment([c + dir * 4.5, c + dir * 7.5], Stroke::new(2.4, color));
            }
            painter.circle_stroke(c, 4.5, Stroke::new(1.8, color));
        }
        Icon::Folder => {
            painter.add(Shape::closed_line(
                vec![p(-8.0, -5.5), p(-2.5, -5.5), p(-0.5, -3.0), p(8.0, -3.0), p(8.0, 6.0), p(-8.0, 6.0)],
                line,
            ));
        }
        Icon::Monitor => {
            painter.rect_stroke(Rect::from_min_max(p(-8.0, -6.0), p(8.0, 4.0)), 2.0, line, StrokeKind::Middle);
            segment(p(-4.0, 7.0), p(4.0, 7.0));
        }
        Icon::Spark => {
            let q = |x: f32, y: f32| p(x * 7.5, y * 7.5);
            for (tip, a, b) in [
                (q(0.0, -1.0), q(-0.22, -0.22), q(0.22, -0.22)),
                (q(1.0, 0.0), q(0.22, -0.22), q(0.22, 0.22)),
                (q(0.0, 1.0), q(0.22, 0.22), q(-0.22, 0.22)),
                (q(-1.0, 0.0), q(-0.22, 0.22), q(-0.22, -0.22)),
            ] {
                painter.add(Shape::convex_polygon(vec![tip, b, a], color, Stroke::NONE));
            }
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(3.5)), 0.0, color);
        }
        Icon::Burst => {
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::PI / 6.0;
                let dir = Vec2::new(a.cos(), a.sin()) * 7.0;
                segment(c - dir, c + dir);
            }
        }
        Icon::Hex => {
            let points: Vec<Pos2> = (0..6)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 6.0 - std::f32::consts::FRAC_PI_2;
                    c + Vec2::new(a.cos(), a.sin()) * 7.5
                })
                .collect();
            painter.add(Shape::closed_line(points, line));
            painter.circle_filled(c, 2.0, color);
        }
        Icon::Square => {
            painter.rect_stroke(Rect::from_center_size(c, Vec2::splat(13.0)), 3.0, line, StrokeKind::Middle);
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(5.0)), 1.0, color);
        }
        Icon::Refresh => {
            let arc: Vec<Pos2> = (1..=10)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 12.0;
                    c + Vec2::new(a.cos(), a.sin()) * 6.0
                })
                .collect();
            let end = arc[arc.len() - 1];
            painter.add(Shape::line(arc, line));
            segment(end, end + Vec2::new(-1.0, -4.5));
            segment(end, end + Vec2::new(-4.5, 0.5));
        }
        Icon::Chat => {
            painter.add(Shape::closed_line(
                vec![p(-8.0, -6.0), p(8.0, -6.0), p(8.0, 3.5), p(-1.0, 3.5), p(-5.5, 7.5), p(-5.0, 3.5), p(-8.0, 3.5)],
                line,
            ));
        }
        Icon::Branch => {
            for (x, y) in [(-4.0, -5.5), (-4.0, 5.5), (5.0, -3.0)] {
                painter.circle_stroke(p(x, y), 2.2, line);
            }
            segment(p(-4.0, -3.2), p(-4.0, 3.2));
            painter.add(Shape::line(vec![p(5.0, -0.7), p(4.0, 1.5), p(-4.0, 3.2)], line));
        }
        Icon::List => {
            for (indent, y) in [(-7.0, -5.0), (-3.0, 0.0), (-3.0, 5.0)] {
                painter.circle_filled(p(indent, y), 1.3, color);
                segment(p(indent + 3.5, y), p(8.0, y));
            }
        }
        Icon::NewFile => {
            painter.add(Shape::line(vec![p(1.0, 7.0), p(-6.0, 7.0), p(-6.0, -7.0), p(2.0, -7.0), p(5.0, -4.0), p(5.0, 0.0)], line));
            segment(p(5.0, 2.5), p(5.0, 8.5));
            segment(p(2.0, 5.5), p(8.0, 5.5));
        }
        Icon::NewFolder => {
            painter.add(Shape::line(
                vec![p(0.0, 5.0), p(-8.0, 5.0), p(-8.0, -6.0), p(-2.5, -6.0), p(-0.5, -3.5), p(7.0, -3.5), p(7.0, 0.0)],
                line,
            ));
            segment(p(5.0, 2.5), p(5.0, 8.5));
            segment(p(2.0, 5.5), p(8.0, 5.5));
        }
        Icon::Collapse => {
            painter.rect_stroke(Rect::from_min_max(p(-7.0, -7.0), p(7.0, 7.0)), 2.5, line, StrokeKind::Middle);
            segment(p(-3.5, 0.0), p(3.5, 0.0));
        }
        Icon::Close => {
            segment(p(-4.5, -4.5), p(4.5, 4.5));
            segment(p(-4.5, 4.5), p(4.5, -4.5));
        }
        Icon::Wide => {
            painter.add(Shape::line(vec![p(-3.0, -5.0), p(-8.0, 0.0), p(-3.0, 5.0)], line));
            painter.add(Shape::line(vec![p(3.0, -5.0), p(8.0, 0.0), p(3.0, 5.0)], line));
            segment(p(-8.0, 0.0), p(8.0, 0.0));
        }
        Icon::Tasks => {
            for y in [-5.0, 3.0] {
                painter.add(Shape::line(vec![p(-8.0, y), p(-5.5, y + 2.5), p(-2.0, y - 2.0)], line));
                segment(p(1.0, y + 1.0), p(8.0, y + 1.0));
            }
        }
        Icon::Logo => {
            segment(p(-7.0, -6.0), p(-1.0, 0.0));
            segment(p(-1.0, 0.0), p(-7.0, 6.0));
            segment(p(1.0, 6.0), p(8.0, 6.0));
        }
        Icon::Panel => {
            painter.rect_stroke(Rect::from_min_max(p(-8.0, -6.5), p(8.0, 6.5)), 2.5, line, StrokeKind::Middle);
            segment(p(2.0, -6.0), p(2.0, 6.0));
        }
    }
}

/// Płaski przycisk z ikonką; tło pojawia się płynnie pod myszką.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, active: bool, color: Color32, tip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.18);
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, 9.0, theme::accent().gamma_multiply(0.35));
    }
    if hover > 0.0 {
        painter.rect_filled(rect.shrink(3.0 * (1.0 - hover)), 9.0, Color32::from_white_alpha((28.0 * hover) as u8));
    }
    let press = if response.is_pointer_button_down_on() { 1.0 } else { 0.0 };
    draw(painter, icon, rect.center() + Vec2::new(0.0, press), color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// Pole na środku paska, które otwiera szybkie wyszukiwanie.
fn command_box(ui: &mut egui::Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(250.0, 30.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, Color32::from_white_alpha(10 + (10.0 * hover) as u8));
    painter.rect_stroke(rect, 9.0, Stroke::new(1.0, theme::edge()), StrokeKind::Inside);
    draw(painter, Icon::Search, rect.left_center() + Vec2::new(17.0, 0.0), theme::MUTED);
    let font = egui::FontId::proportional(13.0);
    painter.text(rect.left_center() + Vec2::new(32.0, 0.0), egui::Align2::LEFT_CENTER, "Szukaj plików i poleceń", font, theme::MUTED);
    painter.text(
        rect.right_center() - Vec2::new(10.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        "Ctrl+P",
        egui::FontId::proportional(11.0),
        theme::MUTED,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Znak programu: sam znak zachęty, cienką kreską.
fn logo(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
    draw(ui.painter(), Icon::Logo, rect.center(), theme::TEXT);
}

impl App {
    pub fn top_bar(&mut self, ui: &mut egui::Ui) {
        let bar = ui.max_rect().expand2(Vec2::new(14.0, 8.0));
        window::drag_area(ui, bar);
        let width = ui.available_width();
        ui.allocate_ui_with_layout(Vec2::new(width, 32.0), Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            window::buttons(ui);
            ui.add_space(8.0);
            let chat_on = self.show_chat && !self.chat_wide;
            if icon_button(ui, Icon::Panel, chat_on, theme::MUTED, "Czat obok kodu (Ctrl+J)").clicked() {
                self.run_command(ui.ctx(), Command::ToggleChat);
            }
            if icon_button(ui, Icon::Sidebar, self.show_side, theme::MUTED, "Pasek boczny (Ctrl+B)").clicked() {
                self.show_side = !self.show_side;
            }
            ui.add_space(8.0);
            if ui.add(egui::Button::new(RichText::new("Zbuduj").size(13.5)).frame(false)).clicked() {
                self.start_build(ui.ctx(), false);
            }
            ui.add_space(10.0);
            if theme::primary(ui, "Uruchom  →").on_hover_text("Uruchamia ten projekt").clicked() {
                self.start_build(ui.ctx(), true);
            }
            ui.add_space(12.0);
            // na wąskim oknie zostaje sama lupa, żeby karty projektów miały miejsce
            if ui.available_width() > 640.0 {
                if command_box(ui).clicked() {
                    self.open_palette("");
                }
            } else if icon_button(ui, Icon::Search, false, theme::MUTED, "Znajdź plik (Ctrl+P)").clicked() {
                self.open_palette("");
            }
            // reszta miejsca: znak, ikony i karty projektów
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                logo(ui);
                ui.add_space(8.0);

                let room = (ui.available_width() - 90.0).max(80.0);
                egui::ScrollArea::horizontal()
                    .id_salt("tabs")
                    .max_width(room)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| self.project_tabs(ui));
                    });
                self.project_menu(ui);
            });
        });
    }

    /// Plus obok kart: nowy projekt, otwieranie folderu i ostatnie projekty.
    fn project_menu(&mut self, ui: &mut egui::Ui) {
        let mut go = None;
        let button = icon_button(ui, Icon::Plus, false, theme::TEXT, "Dodaj projekt");
        egui::Popup::menu(&button).show(|ui| {
            ui.set_min_width(240.0);
            if ui.button("Nowy projekt…").clicked() {
                let parent = self.project.root.parent().unwrap_or(&self.project.root).to_path_buf();
                self.new_project = Some((String::new(), parent, true));
                ui.close();
            }
            if ui.button("Otwórz folder…").clicked() {
                ui.close();
                self.pick_folder(ui.ctx());
            }
            ui.separator();
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                theme::heading(ui, "OSTATNIE");
                for p in &self.recent {
                    if !self.tabs.contains(p) && ui.button(name_of(p)).on_hover_text(p.to_string_lossy()).clicked() {
                        go = Some(p.clone());
                        ui.close();
                    }
                }
                theme::heading(ui, "OBOK TEGO PROJEKTU");
                let parent = self.project.root.parent().map(Path::to_path_buf);
                let mut near: Vec<PathBuf> = parent
                    .and_then(|p| std::fs::read_dir(p).ok())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir() && !self.tabs.contains(p))
                    .collect();
                near.sort();
                for p in near.into_iter().take(40) {
                    if ui.button(RichText::new(name_of(&p))).clicked() {
                        go = Some(p);
                        ui.close();
                    }
                }
            });
        });
        if let Some(dir) = go {
            self.open_folder(ui.ctx(), dir);
        }
    }
}
