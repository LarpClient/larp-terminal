//! Animowane przyciski, przełączniki i drobne ozdoby.

use crate::settings::Animation;
use crate::theme;
use eframe::egui::{
    self, Color32, CursorIcon, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextStyle,
    TextWrapMode, Vec2, WidgetText,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Normal,
    /// Najważniejsza akcja na ekranie.
    Primary,
}

pub fn button(ui: &mut egui::Ui, text: impl Into<WidgetText>) -> Response {
    styled(ui, text.into(), Look::Normal, theme::animation())
}

pub fn primary(ui: &mut egui::Ui, text: &str) -> Response {
    styled(ui, text.into(), Look::Primary, theme::animation())
}

/// Lekkie przestrzelenie celu, jak sprężyna.
fn overshoot(t: f32) -> f32 {
    let t = t - 1.0;
    1.0 + 2.7 * t * t * t + 1.7 * t * t
}

pub fn styled(ui: &mut egui::Ui, text: WidgetText, look: Look, animation: Animation) -> Response {
    let galley = text.into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, TextStyle::Button);
    let size = Vec2::new(galley.size().x + 26.0, (galley.size().y + 12.0).max(30.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let ctx = ui.ctx().clone();
    let enabled = ui.is_enabled();
    let over = enabled && response.hovered();
    let hover = ctx.animate_bool_with_time(response.id, over, 0.22);
    let press = ctx.animate_bool_with_time(response.id.with("press"), response.is_pointer_button_down_on(), 0.09);
    let accent = theme::accent();

    let base = match look {
        Look::Primary => accent,
        Look::Normal => theme::button_fill(),
    };
    let lit = match look {
        Look::Primary => accent.lerp_to_gamma(Color32::WHITE, 0.22),
        Look::Normal => theme::hover_fill(),
    };
    let text_color = match look {
        Look::Primary => theme::on_accent(),
        Look::Normal => theme::TEXT,
    };
    let radius = if look == Look::Primary { rect.height() / 2.0 } else { theme::radius() };

    let mut body = rect;
    match animation {
        Animation::Off => {}
        Animation::Soft | Animation::Shine => body = body.translate(Vec2::new(0.0, -2.0 * hover + 2.5 * press)),
        Animation::Neon => body = body.shrink(1.5 * press),
        Animation::Spring => {
            let s = if over { overshoot(hover) } else { hover };
            body = body.expand2(Vec2::new(4.0 * s, 2.5 * s)).shrink(3.5 * press);
        }
    }

    let painter = ui.painter().clone();
    // cień pod uniesionym przyciskiem
    if matches!(animation, Animation::Soft | Animation::Shine) && hover > 0.0 {
        painter.rect_filled(
            rect.translate(Vec2::new(0.0, 3.0)).shrink2(Vec2::new(3.0, 0.0)),
            radius,
            Color32::from_black_alpha((110.0 * hover) as u8),
        );
    }
    if animation == Animation::Neon && hover > 0.0 {
        // poświata z kilku coraz słabszych obwódek
        for i in 1..=4 {
            let i = i as f32;
            painter.rect_stroke(
                body.expand(i * 1.6 * hover),
                radius + i * 1.6,
                Stroke::new(2.0, accent.gamma_multiply(hover * (0.55 - 0.12 * i))),
                StrokeKind::Outside,
            );
        }
    }
    painter.rect_filled(body, radius, base.lerp_to_gamma(lit, hover));
    let idle = if look == Look::Primary { Color32::from_white_alpha(40) } else { Color32::TRANSPARENT };
    let edge = idle.lerp_to_gamma(accent, hover);
    painter.rect_stroke(body, radius, Stroke::new(1.0, edge), StrokeKind::Inside);

    // błysk przesuwający się raz po najechaniu
    if animation == Animation::Shine {
        let key = response.id.with("shine");
        let now = ctx.input(|i| i.time);
        let started = ctx.data_mut(|d| {
            if !over {
                d.remove::<f64>(key);
                None
            } else {
                Some(*d.get_temp_mut_or_insert_with(key, || now))
            }
        });
        if let Some(started) = started {
            let p = ((now - started) / 0.6) as f32;
            if p < 1.0 {
                let shine = painter.with_clip_rect(body);
                let x = body.left() - 40.0 + p * (body.width() + 80.0);
                let tone = Color32::WHITE;
                for (width, alpha) in [(26.0, 0.10), (14.0, 0.16), (5.0, 0.30)] {
                    shine.add(Shape::convex_polygon(
                        vec![
                            Pos2::new(x - width / 2.0 + 8.0, body.top()),
                            Pos2::new(x + width / 2.0 + 8.0, body.top()),
                            Pos2::new(x + width / 2.0 - 8.0, body.bottom()),
                            Pos2::new(x - width / 2.0 - 8.0, body.bottom()),
                        ],
                        tone.gamma_multiply(alpha),
                        Stroke::NONE,
                    ));
                }
                ctx.request_repaint();
            }
        }
    }

    theme::glass_slab(&painter, body, theme::radius() + 3.0);
    painter.galley_with_override_text_color(
        body.center() - galley.size() / 2.0,
        galley,
        if enabled { text_color } else { theme::MUTED },
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Przełącznik jak w telefonie, z podpisem.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str) -> Response {
    ui.horizontal(|ui| {
        let (rect, mut response) = ui.allocate_exact_size(Vec2::new(38.0, 22.0), Sense::click());
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        let t = ui.ctx().animate_bool_with_time(response.id, *on, 0.2);
        let painter = ui.painter();
        painter.rect_filled(rect, 11.0, theme::BORDER.lerp_to_gamma(theme::accent(), t));
        let knob = Pos2::new(egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t), rect.center().y);
        painter.circle_filled(knob, if response.hovered() { 9.0 } else { 8.0 }, Color32::WHITE);
        ui.label(label);
        response
    })
    .inner
}

pub fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 6.0, color.gamma_multiply(0.25));
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

/// Przełącznik z kilkoma polami; zaznaczenie przesuwa się płynnie.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, String)]) {
    let font = egui::FontId::proportional(13.0);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, l)| ui.fonts_mut(|f| f.layout_no_wrap(l.clone(), font.clone(), theme::TEXT).size().x) + 24.0)
        .collect();
    let total: f32 = widths.iter().sum();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(total + 6.0, 30.0), Sense::hover());
    ui.painter().rect_filled(rect, 10.0, Color32::from_white_alpha(10));
    let mut x = rect.left() + 3.0;
    let mut cells = Vec::new();
    for width in &widths {
        cells.push(Rect::from_min_size(Pos2::new(x, rect.top() + 3.0), Vec2::new(*width, 24.0)));
        x += width;
    }
    let clicks: Vec<bool> = cells
        .iter()
        .enumerate()
        .map(|(i, cell)| {
            ui.interact(*cell, response.id.with(i), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
        })
        .collect();
    for (i, clicked) in clicks.into_iter().enumerate() {
        if clicked {
            *value = options[i].0;
        }
    }
    if let Some(i) = options.iter().position(|(v, _)| v == value) {
        let left = ui.ctx().animate_value_with_time(response.id.with("x"), cells[i].left() - rect.left(), 0.18);
        let width = ui.ctx().animate_value_with_time(response.id.with("w"), widths[i], 0.18);
        let chosen = Rect::from_min_size(Pos2::new(rect.left() + left, cells[i].top()), Vec2::new(width, 24.0));
        ui.painter().rect_filled(chosen, 8.0, theme::accent().gamma_multiply(0.55));
    }
    for (i, cell) in cells.iter().enumerate() {
        let color = if options[i].0 == *value { theme::TEXT } else { theme::MUTED };
        ui.painter().text(cell.center(), egui::Align2::CENTER_CENTER, &options[i].1, font.clone(), color);
    }
}

/// Karta projektu jak w przeglądarce. Zwraca też, czy kliknięto krzyżyk.
pub fn tab(ui: &mut egui::Ui, label: &str, current: bool, dot: Color32, pulse: bool, closable: bool) -> (Response, bool) {
    let font = egui::FontId::proportional(13.5);
    let text = ui.fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font.clone(), theme::TEXT));
    let width = text.size().x + 30.0 + if closable { 22.0 } else { 10.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    let over = ui.rect_contains_pointer(rect);
    let hover = ui.ctx().animate_bool_with_time(response.id, over, 0.18);
    let on = ui.ctx().animate_bool_with_time(response.id.with("on"), current, 0.2);
    let painter = ui.painter();
    let fill = 8.0 * hover + 22.0 * on;
    painter.rect_filled(rect, 9.0, Color32::from_white_alpha(fill as u8));
    if on > 0.0 {
        let line = Rect::from_center_size(rect.center_bottom() - Vec2::new(0.0, 1.5), Vec2::new((width - 20.0) * on, 2.5));
        painter.rect_filled(line, 1.5, theme::accent());
    }
    let center = rect.left_center() + Vec2::new(14.0, 0.0);
    if pulse {
        let t = ui.input(|i| i.time) as f32;
        painter.circle_filled(center, 5.0 + 2.0 * (t * 5.0).sin(), dot.gamma_multiply(0.3));
        ui.ctx().request_repaint();
    }
    painter.circle_filled(center, 3.5, dot);
    let color = if current { theme::TEXT } else { theme::MUTED };
    painter.galley_with_override_text_color(
        Pos2::new(rect.left() + 26.0, rect.center().y - text.size().y / 2.0),
        text,
        color,
    );
    let mut closed = false;
    if closable {
        let spot = Rect::from_center_size(rect.right_center() - Vec2::new(14.0, 0.0), Vec2::splat(18.0));
        let x = ui.interact(spot, response.id.with("x"), Sense::click());
        if hover > 0.0 || current {
            let painter = ui.painter();
            if x.hovered() {
                painter.rect_filled(spot, 5.0, Color32::from_white_alpha(40));
            }
            let c = spot.center();
            let ink = Stroke::new(1.3, theme::MUTED);
            painter.line_segment([c + Vec2::splat(-3.5), c + Vec2::splat(3.5)], ink);
            painter.line_segment([c + Vec2::new(-3.5, 3.5), c + Vec2::new(3.5, -3.5)], ink);
        }
        closed = x.clicked();
    }
    (response.on_hover_cursor(CursorIcon::PointingHand), closed)
}
