//! Tła do wyboru, wszystkie rysowane w kodzie (poza własnym zdjęciem).

use crate::settings::{Background, Settings};
use crate::stars;
use eframe::egui::{self, epaint::Mesh, Color32, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, Vec2};

pub fn name(b: Background) -> &'static str {
    match b {
        Background::Stars => "Gwiazdy",
        Background::Aurora => "Zorza",
        Background::Sunset => "Zachód słońca",
        Background::Ocean => "Ocean",
        Background::Forest => "Las",
        Background::Plain => "Czarny",
        Background::Image => "Twoje zdjęcie",
        Background::Lucid => "Lucid",
        Background::LiquidGlass => "Liquid Glass",
    }
}

/// Czy tło się rusza i trzeba je odświeżać.
pub fn animated(b: Background) -> bool {
    !matches!(b, Background::Plain | Background::Image | Background::Sunset | Background::Lucid)
}

fn rgb(c: (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

/// Prostokąt z kolorem w każdym rogu: góra-lewo, góra-prawo, dół-prawo, dół-lewo.
pub fn gradient(painter: &Painter, rect: Rect, colors: [Color32; 4]) {
    let mut mesh = Mesh::default();
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    for (pos, color) in corners.into_iter().zip(colors) {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Miękka plama światła: kolor w środku, przezroczyste brzegi.
fn blob(painter: &Painter, center: Pos2, radius: Vec2, color: Color32) {
    const SIDES: u32 = 40;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    // pierścień pośredni daje łagodniejsze przejście niż sam środek i brzeg
    for (scale, strength) in [(0.55, 0.6), (1.0, 0.0)] {
        for i in 0..SIDES {
            let a = i as f32 / SIDES as f32 * std::f32::consts::TAU;
            let pos = center + Vec2::new(a.cos() * radius.x, a.sin() * radius.y) * scale;
            mesh.colored_vertex(pos, color.gamma_multiply(strength));
        }
    }
    for i in 0..SIDES {
        let j = (i + 1) % SIDES;
        mesh.add_triangle(0, 1 + i, 1 + j);
        mesh.add_triangle(1 + i, 1 + SIDES + i, 1 + SIDES + j);
        mesh.add_triangle(1 + i, 1 + SIDES + j, 1 + j);
    }
    painter.add(Shape::mesh(mesh));
}

/// Wstęga falująca w poziomie, jaśniejsza na środku.
fn ribbon(painter: &Painter, rect: Rect, t: f32, y: f32, height: f32, color: Color32, phase: f32) {
    const STEPS: u32 = 48;
    let mut mesh = Mesh::default();
    for i in 0..=STEPS {
        let f = i as f32 / STEPS as f32;
        let wave = (f * 5.0 + t * 0.35 + phase).sin() * 0.07 + (f * 11.0 - t * 0.22 + phase).sin() * 0.03;
        let x = rect.left() + f * rect.width();
        let mid = rect.top() + (y + wave) * rect.height();
        let h = height * rect.height() * (0.75 + 0.25 * (f * 7.0 + t * 0.5 + phase).sin());
        mesh.colored_vertex(Pos2::new(x, mid - h), Color32::TRANSPARENT);
        mesh.colored_vertex(Pos2::new(x, mid), color);
        mesh.colored_vertex(Pos2::new(x, mid + h * 0.35), Color32::TRANSPARENT);
    }
    for i in 0..STEPS {
        let a = i * 3;
        for k in 0..2 {
            mesh.add_triangle(a + k, a + k + 1, a + k + 3);
            mesh.add_triangle(a + k + 1, a + k + 4, a + k + 3);
        }
    }
    painter.add(Shape::mesh(mesh));
}

pub fn paint(painter: &Painter, rect: Rect, settings: &Settings, kind: Background, time: f64, image: Option<&TextureHandle>) {
    let t = (time % 100_000.0) as f32 * settings.speed;
    let size = rect.size();
    let at = |x: f32, y: f32| rect.min + Vec2::new(x * size.x, y * size.y);
    let round = |x: f32| Vec2::splat(x * size.x.max(size.y));
    match kind {
        Background::Plain => {
            painter.rect_filled(rect, 0.0, crate::theme::PANEL);
        }
        Background::Lucid | Background::LiquidGlass => {
            // cienka, neutralna warstwa: to, co widać za nią, daje okno bez własnego tła
            let body = ((1.0 - settings.see_through.clamp(0.0, 0.95)) * 255.0) as u8;
            painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(14, 14, 15, body));
            if kind == Background::LiquidGlass {
                let drift = |speed: f32, phase: f32| (t * speed + phase).sin();
                let spots = [
                    (at(0.2 + 0.1 * drift(0.13, 0.0), 0.15 + 0.1 * drift(0.11, 1.0)), 0.3),
                    (at(0.8 + 0.1 * drift(0.09, 2.0), 0.85 + 0.08 * drift(0.15, 3.0)), 0.28),
                ];
                for (center, radius) in spots {
                    blob(painter, center, round(radius), Color32::from_white_alpha(14));
                }
            }
        }
        Background::Stars => stars::paint(painter, rect, time, settings.star_density, settings.speed),
        Background::Aurora => {
            gradient(painter, rect, [rgb((4, 8, 24)), rgb((6, 10, 30)), rgb((8, 26, 34)), rgb((4, 16, 26))]);
            stars::paint_small(painter, rect, time);
            ribbon(painter, rect, t, 0.42, 0.34, rgb((40, 235, 160)).gamma_multiply(0.55), 0.0);
            ribbon(painter, rect, t, 0.55, 0.28, rgb((60, 180, 255)).gamma_multiply(0.40), 2.1);
            ribbon(painter, rect, t, 0.34, 0.22, rgb((170, 90, 255)).gamma_multiply(0.40), 4.0);
        }
        Background::Sunset => {
            gradient(painter, rect, [rgb((34, 22, 68)), rgb((60, 26, 78)), rgb((190, 76, 66)), rgb((140, 48, 84))]);
            blob(painter, at(0.7, 0.95), round(0.35), rgb((255, 176, 80)).gamma_multiply(0.8));
            blob(painter, at(0.2, 0.55), round(0.3), rgb((230, 70, 130)).gamma_multiply(0.35));
        }
        Background::Ocean => {
            gradient(painter, rect, [rgb((10, 30, 58)), rgb((12, 40, 70)), rgb((4, 66, 82)), rgb((4, 44, 70))]);
            for i in 0..4 {
                let k = i as f32;
                ribbon(painter, rect, t * (1.0 + 0.2 * k), 0.55 + 0.12 * k, 0.12, rgb((80, 200, 230)).gamma_multiply(0.22), k * 1.9);
            }
        }
        Background::Forest => {
            gradient(painter, rect, [rgb((12, 30, 26)), rgb((16, 36, 30)), rgb((20, 52, 36)), rgb((10, 34, 28))]);
            for i in 0..26u32 {
                // świetliki
                let k = i as f32;
                let x = (k * 0.618 + 0.02 * (t * 0.4 + k).sin()).fract();
                let y = (k * 0.377 + 0.03 * (t * 0.3 + k * 2.0).cos()).rem_euclid(1.0);
                let glow = 0.5 + 0.5 * (t * 1.4 + k * 2.3).sin();
                blob(painter, at(x, y), Vec2::splat(14.0), rgb((210, 255, 120)).gamma_multiply(0.45 * glow));
                painter.circle_filled(at(x, y), 1.4, rgb((230, 255, 160)).gamma_multiply(glow));
            }
        }
        Background::Image => match image {
            Some(texture) => {
                // zdjęcie wypełnia całe okno bez rozciągania
                let img = texture.resolution_vec2();
                let scale = (size.x / img.x).max(size.y / img.y);
                let seen = Vec2::new(size.x / (img.x * scale), size.y / (img.y * scale));
                let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), seen);
                painter.image(texture.id(), rect, uv, Color32::WHITE);
                painter.rect_filled(rect, 0.0, Color32::from_black_alpha((settings.dim * 255.0) as u8));
            }
            None => {
                gradient(painter, rect, [rgb((40, 42, 50)), rgb((52, 54, 66)), rgb((40, 42, 50)), rgb((30, 32, 40))]);
                let c = rect.center();
                painter.line_segment([c - Vec2::new(7.0, 0.0), c + Vec2::new(7.0, 0.0)], Stroke::new(2.0, Color32::GRAY));
                painter.line_segment([c - Vec2::new(0.0, 7.0), c + Vec2::new(0.0, 7.0)], Stroke::new(2.0, Color32::GRAY));
            }
        },
    }
}

/// Wczytuje zdjęcie użytkownika i zmniejsza je, żeby nie zajmowało za dużo pamięci.
pub fn load_image(ctx: &egui::Context, path: &str) -> Result<TextureHandle, String> {
    let picture = image::open(path).map_err(|e| e.to_string())?;
    let picture = if picture.width() > 2560 || picture.height() > 1600 {
        picture.resize(2560, 1600, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let rgba = picture.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Ok(ctx.load_texture("background", color, egui::TextureOptions::LINEAR))
}
