//! Tło: spadające, migoczące fioletowe gwiazdy. Rysowane w kodzie, bez obrazków.

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};

pub const SKY: Color32 = Color32::from_rgb(5, 4, 20);

/// Liczba 0..1 zależna tylko od numeru gwiazdy, żeby nic nie trzeba było pamiętać.
fn random(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    (x % 100_000) as f32 / 100_000.0
}

fn tint(kind: f32, alpha: f32) -> Color32 {
    let (r, g, b) = match (kind * 10.0) as u32 {
        0..=4 => (168, 110, 255), // fiolet
        5..=6 => (120, 90, 240),
        7 => (90, 140, 255), // niebieskie
        _ => (235, 232, 255), // białe
    };
    Color32::from_rgba_unmultiplied(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn paint(painter: &Painter, rect: Rect, time: f64, density: f32, speed: f32) {
    painter.rect_filled(rect, 0.0, SKY);
    let count = ((rect.width() * rect.height() / 2100.0) * density).min(1800.0) as u32;
    let t = (time % 100_000.0) as f32;
    for i in 0..count {
        let s = i * 7;
        let depth = random(s + 1); // bliższe są większe i szybsze
        let fall = (6.0 + 30.0 * depth * depth) * speed;
        let y = rect.top() + (random(s + 2) * rect.height() + t * fall) % rect.height();
        let x = rect.left() + random(s + 3) * rect.width();
        let pos = Pos2::new(x, y);
        let twinkle = 0.55 + 0.45 * (t * (0.6 + 2.5 * random(s + 4)) + random(s + 5) * 6.3).sin();
        let size = 0.8 + 1.7 * depth * depth;
        let kind = random(s + 6);
        if depth > 0.88 {
            // poświata i krótki ogon
            painter.circle_filled(pos, size * 3.5, tint(kind, 0.22 * twinkle));
            painter.line_segment([pos - Vec2::new(0.0, 6.0 + 14.0 * speed), pos], Stroke::new(1.0, tint(kind, 0.55 * twinkle)));
        }
        painter.circle_filled(pos, size, tint(kind, (0.55 + 0.45 * depth) * twinkle));
    }
    // co chwilę przelatuje spadająca gwiazda
    for i in 0..4u32 {
        let period = 5.0 + 3.0 * i as f32;
        let turn = (t / period) as u32;
        let phase = (t % period) / 1.1;
        if phase > 1.0 {
            continue;
        }
        let seed = 9000 + turn * 13 + i * 101;
        let start = rect.min + Vec2::new(random(seed) * rect.width(), random(seed + 1) * rect.height() * 0.6);
        let dir = Vec2::new(0.8, 0.6);
        let head = start + dir * (phase * 320.0);
        let fade = (phase * std::f32::consts::PI).sin();
        for k in 0..8 {
            let a = head - dir * (k as f32 * 9.0);
            let b = head - dir * ((k + 1) as f32 * 9.0);
            let strength = fade * (1.0 - k as f32 / 8.0);
            painter.line_segment([a, b], Stroke::new(1.8 * strength.max(0.2), tint(0.1, strength)));
        }
        painter.circle_filled(head, 2.0, tint(0.95, fade));
    }
}

/// Kilka nieruchomych, migoczących punktów pod zorzą.
pub fn paint_small(painter: &Painter, rect: Rect, time: f64) {
    let t = (time % 100_000.0) as f32;
    for i in 0..((rect.width() * rect.height() / 9000.0).min(400.0) as u32) {
        let s = i * 5 + 3;
        let pos = rect.min + Vec2::new(random(s) * rect.width(), random(s + 1) * rect.height());
        let twinkle = 0.5 + 0.5 * (t * (0.5 + random(s + 2)) + random(s + 3) * 6.3).sin();
        painter.circle_filled(pos, 0.9, tint(0.95, 0.6 * twinkle));
    }
}
