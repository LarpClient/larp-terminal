//! Wygląd: szarości, kolory typów plików i wspólne kontrolki.

use crate::settings::{Animation, Background, Settings, ACCENTS};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, Vec2,
};

pub const BG: Color32 = Color32::from_rgb(5, 5, 7);
pub const PANEL: Color32 = Color32::from_rgb(18, 18, 21);
pub const SURFACE: Color32 = Color32::from_rgb(27, 27, 31);
pub const HOVER: Color32 = Color32::from_rgb(40, 40, 45);
pub const BORDER: Color32 = Color32::from_rgb(34, 34, 39);
pub const TEXT: Color32 = Color32::from_rgb(228, 228, 231);
pub const MUTED: Color32 = Color32::from_rgb(178, 180, 192);
pub const CHANGED: Color32 = Color32::from_rgb(232, 180, 90);
pub const ADDED: Color32 = Color32::from_rgb(130, 196, 120);
pub const REMOVED: Color32 = Color32::from_rgb(224, 110, 118);
pub const FOLDER: Color32 = Color32::from_rgb(96, 165, 250);

static BACKGROUND: AtomicU8 = AtomicU8::new(0);
static ANIMATION: AtomicU8 = AtomicU8::new(0);
static ACCENT: AtomicU8 = AtomicU8::new(0);
static TOP_ONLY: AtomicBool = AtomicBool::new(false);

const ANIMATIONS: [Animation; 5] =
    [Animation::Off, Animation::Soft, Animation::Shine, Animation::Neon, Animation::Spring];

pub fn animation() -> Animation {
    ANIMATIONS[ANIMATION.load(Ordering::Relaxed) as usize]
}

pub fn accent() -> Color32 {
    let c = ACCENTS[ACCENT.load(Ordering::Relaxed) as usize % ACCENTS.len()].1;
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Kolor napisu na tle w kolorze motywu (na jasnym ciemny).
pub fn on_accent() -> Color32 {
    let [r, g, b, _] = accent().to_array();
    if u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) > 1500 {
        Color32::from_rgb(20, 20, 26)
    } else {
        Color32::WHITE
    }
}

/// Tło "Grafit": jednolite, panele bez przezroczystości.
pub fn solid() -> bool {
    let now = BACKGROUND.load(Ordering::Relaxed);
    now == Background::Plain as u8
}

/// Płynne szkło: panele są prawie przezroczyste, z jasnymi krawędziami.
pub fn glass() -> bool {
    BACKGROUND.load(Ordering::Relaxed) == Background::LiquidGlass as u8
}

/// Zarys zaokrąglonego prostokąta, punkt po punkcie.
fn outline(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let corners = [
        (Pos2::new(rect.right() - r, rect.top() + r), -90.0_f32),
        (Pos2::new(rect.right() - r, rect.bottom() - r), 0.0),
        (Pos2::new(rect.left() + r, rect.bottom() - r), 90.0),
        (Pos2::new(rect.left() + r, rect.top() + r), 180.0),
    ];
    let mut points = Vec::new();
    for (center, start) in corners {
        for step in 0..=8 {
            let angle = (start + step as f32 * 90.0 / 8.0).to_radians();
            points.push(center + Vec2::new(angle.cos(), angle.sin()) * r);
        }
    }
    // długie boki dzielimy, żeby światło na rancie mogło płynnie gasnąć
    let mut fine = Vec::new();
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        let parts = ((a.distance(b) / 24.0).ceil() as usize).max(1);
        for k in 0..parts {
            fine.push(a + (b - a) * (k as f32 / parts as f32));
        }
    }
    fine
}

/// Kafel z płynnego szkła: grubość przy brzegach, jasny rant od lewej góry i refleks.
/// Rysuje tylko przy włączonym tle Liquid Glass, na wierzchu tego, co już jest.
pub fn glass_slab(painter: &egui::Painter, rect: Rect, radius: f32) {
    if !glass() || rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    // grubość szkła: coraz słabsza poświata do środka
    let depth = (rect.height() / 3.0).min(9.0) as usize;
    for i in 1..=depth {
        let fade = 1.0 - i as f32 / (depth as f32 + 1.0);
        let light = Color32::from_white_alpha((30.0 * fade * fade) as u8);
        let inner = rect.shrink(i as f32);
        painter.rect_stroke(inner, (radius - i as f32).max(2.0), Stroke::new(1.0, light), egui::StrokeKind::Inside);
    }
    // rant: najjaśniejszy w lewym górnym rogu, drugi błysk w prawym dolnym
    let points = outline(rect.shrink(0.7), radius);
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        let mid = a + (b - a) * 0.5;
        let x = (mid.x - rect.left()) / rect.width();
        let y = (mid.y - rect.top()) / rect.height();
        let diagonal = (x + y) / 2.0;
        let shine = (1.0 - diagonal * 2.2).max(0.0) + 0.7 * (diagonal * 2.4 - 1.4).max(0.0);
        let alpha = (38.0 + 190.0 * shine.min(1.0)) as u8;
        painter.line_segment([a, b], Stroke::new(1.3, Color32::from_white_alpha(alpha)));
    }
    // refleks na górnej części, jak odbite światło na kropli
    let gloss = Rect::from_min_size(
        rect.min + Vec2::new(radius * 0.6, 2.0),
        Vec2::new(rect.width() - radius * 1.2, (rect.height() * 0.4).min(34.0)),
    );
    if gloss.width() > 4.0 {
        let mut mesh = egui::epaint::Mesh::default();
        for (pos, alpha) in [(gloss.left_top(), 26), (gloss.right_top(), 8), (gloss.right_bottom(), 0), (gloss.left_bottom(), 0)] {
            mesh.colored_vertex(pos, Color32::from_white_alpha(alpha));
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Tła, przez które widać pulpit: panele muszą być półprzezroczyste i bez własnego koloru.
pub fn clear() -> bool {
    glass() || BACKGROUND.load(Ordering::Relaxed) == Background::Lucid as u8
}

/// Czy tło widać pod całym oknem.
fn everywhere() -> bool {
    !solid() && (clear() || !TOP_ONLY.load(Ordering::Relaxed))
}

fn see_through(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn top_fill() -> Color32 {
    if solid() {
        PANEL
    } else {
        if clear() { see_through(20, 20, 21, 24) } else { see_through(8, 8, 18, 70) }
    }
}

pub fn panel_fill() -> Color32 {
    if !everywhere() {
        PANEL
    } else {
        if clear() { see_through(22, 22, 23, 40) } else { see_through(10, 10, 22, 125) }
    }
}

pub fn main_fill() -> Color32 {
    if !everywhere() {
        BG
    } else {
        if clear() { see_through(14, 14, 15, 36) } else { see_through(6, 7, 16, 130) }
    }
}

pub fn card_fill() -> Color32 {
    if solid() {
        SURFACE
    } else {
        if clear() { see_through(60, 60, 64, 60) } else { see_through(24, 22, 44, 180) }
    }
}

pub fn button_fill() -> Color32 {
    if solid() { SURFACE } else { Color32::from_white_alpha(20) }
}

pub fn hover_fill() -> Color32 {
    if solid() { HOVER } else { Color32::from_white_alpha(48) }
}

/// Obwódka przycisków, kart i paneli.
pub fn edge() -> Color32 {
    if glass() {
        Color32::from_white_alpha(52)
    } else if solid() {
        BORDER
    } else {
        Color32::from_white_alpha(30)
    }
}

pub fn radius() -> f32 {
    9.0
}

pub fn card_radius() -> f32 {
    14.0
}

pub fn apply(ctx: &egui::Context, settings: &Settings) {
    BACKGROUND.store(settings.background as u8, Ordering::Relaxed);
    ANIMATION.store(ANIMATIONS.iter().position(|a| *a == settings.animation).unwrap_or(0) as u8, Ordering::Relaxed);
    ACCENT.store(settings.accent.min(ACCENTS.len() - 1) as u8, Ordering::Relaxed);
    TOP_ONLY.store(settings.top_only, Ordering::Relaxed);
    let accent = accent();
    let popup = if solid() { SURFACE } else { Color32::from_rgb(28, 28, 44) };
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.animation_time = 0.18;
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.menu_margin = egui::Margin::same(8);
        style.spacing.interact_size.y = 28.0;
        // rozmiary ustawiane na sztywno, bo apply() bywa wołane wiele razy
        let defaults = egui::Style::default().text_styles;
        for (text_style, font) in style.text_styles.iter_mut() {
            if *text_style != egui::TextStyle::Monospace
                && let Some(d) = defaults.get(text_style) {
                    font.size = d.size + 1.0;
                }
        }
        let v = &mut style.visuals;
        v.panel_fill = PANEL;
        v.window_fill = popup;
        v.window_stroke = Stroke::new(1.0, edge());
        v.window_corner_radius = CornerRadius::same(card_radius() as u8);
        v.menu_corner_radius = CornerRadius::same(radius() as u8);
        v.extreme_bg_color = BG;
        v.selection.bg_fill = accent.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.text_cursor.stroke = Stroke::new(2.0, TEXT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, edge());
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        for (w, fill, border) in [
            (&mut v.widgets.inactive, button_fill(), Color32::TRANSPARENT),
            (&mut v.widgets.hovered, hover_fill(), accent),
            (&mut v.widgets.active, hover_fill(), accent),
            (&mut v.widgets.open, hover_fill(), accent),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, border);
            w.fg_stroke = Stroke::new(1.0, TEXT);
            w.corner_radius = CornerRadius::same(radius() as u8);
            w.expansion = 0.0;
        }
        v.widgets.hovered.expansion = 1.0;
    });
}

/// Kolor rozpoznawczy asystenta.
pub fn brand(name: &str) -> Color32 {
    match name {
        "Claude Code" => Color32::from_rgb(222, 122, 90),
        "Codex" => Color32::from_rgb(92, 204, 160),
        "OpenCode" => Color32::from_rgb(230, 200, 110),
        "Antigravity" | "Gemini" => Color32::from_rgb(110, 160, 255),
        _ => Color32::from_rgb(80, 150, 230),
    }
}

/// Kolor i krótki znaczek dla typu pliku.
pub fn file_style(name: &str) -> (Color32, String) {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let (rgb, badge): ((u8, u8, u8), &str) = match ext.as_str() {
        "rs" => ((232, 146, 100), "RS"),
        "java" | "jar" | "class" => ((240, 120, 100), "J"),
        "kt" | "kts" => ((180, 140, 250), "KT"),
        "json" | "json5" => ((230, 205, 90), "{}"),
        "lock" | "gitignore" | "toml" | "yml" | "yaml" | "ini" | "cfg" | "properties" | "gradle" => ((165, 180, 195), "≡"),
        "js" | "mjs" | "cjs" | "jsx" => ((240, 220, 100), "JS"),
        "ts" | "tsx" => ((90, 170, 240), "TS"),
        "py" => ((110, 200, 180), "PY"),
        "lua" | "luau" => ((130, 150, 250), "LU"),
        "c" | "h" | "cpp" | "hpp" | "cs" => ((120, 190, 230), "C"),
        "html" | "htm" | "xml" => ((240, 140, 80), "<>"),
        "css" | "scss" => ((190, 130, 240), "#"),
        "md" | "txt" | "log" => ((185, 185, 195), "T"),
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "ico" | "webp" => ((235, 130, 190), "▣"),
        "zip" | "7z" | "rar" | "gz" => ((200, 165, 120), "Z"),
        "exe" | "dll" | "msi" => ((130, 210, 130), "EX"),
        "bat" | "cmd" | "ps1" | "sh" => ((150, 220, 110), ">_"),
        _ => ((150, 150, 158), ""),
    };
    (Color32::from_rgb(rgb.0, rgb.1, rgb.2), badge.to_string())
}

#[derive(Clone, Copy)]
pub enum Icon {
    /// `true` = rozwinięty.
    Folder(bool),
    File,
}

/// Jeden wiersz drzewa plików na całą szerokość.
pub fn row(ui: &mut egui::Ui, depth: usize, name: &str, icon: Icon, selected: bool, changed: bool) -> Response {
    let font = FontId::proportional(14.0);
    let text_width = ui.fonts_mut(|f| f.layout_no_wrap(name.to_owned(), font.clone(), TEXT).size().x);
    let indent = 8.0 + depth as f32 * 14.0;
    let width = (indent + 44.0 + text_width).max(ui.available_width());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    if selected || response.hovered() {
        painter.rect_filled(rect, 6.0, if selected { HOVER } else { SURFACE });
    }
    let x = rect.left() + indent;
    let y = rect.center().y;
    let color = match icon {
        Icon::Folder(open) => {
            let p = |dx: f32, dy: f32| Pos2::new(x + dx, y + dy);
            let chevron = if open {
                vec![p(0.0, -2.0), p(3.5, 2.0), p(7.0, -2.0)]
            } else {
                vec![p(1.5, -3.5), p(5.5, 0.0), p(1.5, 3.5)]
            };
            painter.add(egui::Shape::line(chevron, Stroke::new(1.4, MUTED)));
            painter.rect_filled(Rect::from_min_max(p(13.0, -7.0), p(20.0, -3.0)), 2.0, FOLDER);
            painter.rect_filled(Rect::from_min_max(p(13.0, -5.0), p(29.0, 7.0)), 3.0, FOLDER);
            FOLDER
        }
        Icon::File => {
            let (color, badge) = file_style(name);
            file_icon(painter, Pos2::new(x + 21.0, y), color, &badge);
            color
        }
    };
    painter.text(Pos2::new(x + 36.0, y), Align2::LEFT_CENTER, name, font, color);
    if changed {
        let right = ui.clip_rect().right().min(rect.right());
        painter.circle_filled(Pos2::new(right - 9.0, y), 3.5, CHANGED);
    }
    response
}

/// Kartka z zagiętym rogiem i znaczkiem typu.
pub fn file_icon(painter: &egui::Painter, center: Pos2, color: Color32, badge: &str) {
    let p = |dx: f32, dy: f32| center + Vec2::new(dx, dy);
    painter.add(egui::Shape::convex_polygon(
        vec![p(-7.0, -9.0), p(3.0, -9.0), p(7.0, -5.0), p(7.0, 9.0), p(-7.0, 9.0)],
        color.gamma_multiply(0.16),
        Stroke::new(1.2, color),
    ));
    painter.add(egui::Shape::line(vec![p(3.0, -9.0), p(3.0, -5.0), p(7.0, -5.0)], Stroke::new(1.0, color)));
    if badge.is_empty() {
        for dy in [-1.0, 2.5, 6.0] {
            painter.line_segment([p(-4.0, dy), p(4.0, dy)], Stroke::new(1.0, color.gamma_multiply(0.7)));
        }
    } else {
        painter.text(p(0.0, 2.5), Align2::CENTER_CENTER, badge, FontId::monospace(8.5), color);
    }
}

/// Przycisk odtwarzacza narysowany własnoręcznie: -1 poprzedni, 0 pauza, 1 graj, 2 następny.
pub fn media_button(ui: &mut egui::Ui, kind: i8) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.18);
    let painter = ui.painter();
    if hover > 0.0 {
        painter.circle_filled(rect.center(), 10.0 + 5.0 * hover, accent().gamma_multiply(0.4 * hover));
    }
    let p = |dx: f32, dy: f32| rect.center() + Vec2::new(dx, dy);
    let triangle = |a: Pos2, b: Pos2, c: Pos2| {
        painter.add(egui::Shape::convex_polygon(vec![a, b, c], TEXT, Stroke::NONE));
    };
    let bar = |x: f32, w: f32| {
        painter.rect_filled(Rect::from_min_max(p(x, -5.5), p(x + w, 5.5)), 1.0, TEXT);
    };
    match kind {
        -1 => {
            bar(-6.0, 2.0);
            triangle(p(5.0, -5.5), p(5.0, 5.5), p(-3.0, 0.0));
        }
        0 => {
            bar(-4.5, 3.0);
            bar(1.5, 3.0);
        }
        1 => triangle(p(-4.0, -6.5), p(6.5, 0.0), p(-4.0, 6.5)),
        _ => {
            triangle(p(-5.0, -5.5), p(3.0, 0.0), p(-5.0, 5.5));
            bar(4.0, 2.0);
        }
    }
    response
}

/// Jasny, wyróżniony przycisk (najważniejsza akcja).
pub fn primary(ui: &mut egui::Ui, text: &str) -> Response {
    crate::fx::primary(ui, text)
}

pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(MUTED).strong());
}
