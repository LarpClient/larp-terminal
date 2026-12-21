//! Okno bez systemowego paska: przyciski, przeciąganie i zmiana rozmiaru.

use crate::theme;
use eframe::egui::{
    self, Color32, CursorIcon, Pos2, Rect, ResizeDirection, Sense, Stroke, StrokeKind, Vec2,
    ViewportCommand,
};

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

/// Puste miejsce paska działa jak pasek tytułu. Wołać przed narysowaniem przycisków.
pub fn drag_area(ui: &mut egui::Ui, rect: Rect) {
    let response = ui.interact(rect, ui.scope_id().with("titlebar"), Sense::click_and_drag());
    if response.double_clicked() {
        let max = maximized(ui.ctx());
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// Zamknij, powiększ, schowaj. Układ od prawej do lewej.
pub fn buttons(ui: &mut egui::Ui) {
    let max = maximized(ui.ctx());
    for kind in [2, 1, 0] {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(38.0, 28.0), Sense::click());
        let painter = ui.painter();
        if response.hovered() {
            let fill = if kind == 2 { Color32::from_rgb(196, 43, 54) } else { theme::HOVER };
            painter.rect_filled(rect, 6.0, fill);
        }
        let c = rect.center();
        let line = Stroke::new(1.2, theme::TEXT);
        match kind {
            0 => {
                painter.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], line);
            }
            1 => {
                let size = if max { 8.0 } else { 10.0 };
                painter.rect_stroke(Rect::from_center_size(c, Vec2::splat(size)), 1.0, line, StrokeKind::Middle);
            }
            _ => {
                painter.line_segment([c + Vec2::new(-5.0, -5.0), c + Vec2::new(5.0, 5.0)], line);
                painter.line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], line);
            }
        }
        if response.clicked() {
            ui.ctx().send_viewport_cmd(match kind {
                0 => ViewportCommand::Minimized(true),
                1 => ViewportCommand::Maximized(!max),
                _ => ViewportCommand::Close,
            });
        }
    }
}

/// Niewidoczne uchwyty na krawędziach okna. Wołać na końcu klatki.
pub fn resize_edges(ctx: &egui::Context) {
    if maximized(ctx) {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let rect = ctx.content_rect();
    let near = 6.0;
    let Pos2 { x, y } = pos;
    let (w, e) = (x - rect.left() < near, rect.right() - x < near);
    let (n, s) = (y - rect.top() < near * 0.7, rect.bottom() - y < near);
    let (dir, cursor) = match (n, s, w, e) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (ResizeDirection::North, CursorIcon::ResizeNorth),
        (_, true, ..) => (ResizeDirection::South, CursorIcon::ResizeSouth),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeWest),
        (_, _, _, true) => (ResizeDirection::East, CursorIcon::ResizeEast),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

/// Koło zębate narysowane własnoręcznie.
pub fn gear_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.35);
    let painter = ui.painter();
    if hover > 0.0 {
        painter.rect_filled(rect, 9.0, theme::hover_fill().gamma_multiply(hover));
    }
    let c = rect.center();
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0 + hover * std::f32::consts::FRAC_PI_2;
        let dir = Vec2::new(a.cos(), a.sin());
        painter.line_segment([c + dir * 5.5, c + dir * 9.0], Stroke::new(3.0, theme::TEXT));
    }
    painter.circle_stroke(c, 5.5, Stroke::new(2.4, theme::TEXT));
    response.on_hover_text("Ustawienia")
}
