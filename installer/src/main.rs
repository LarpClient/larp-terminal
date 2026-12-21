//! Minimalistyczny, czarno-biały instalator Larp Terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod install;

use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, StrokeKind, Vec2};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

const BG: Color32 = Color32::from_rgb(17, 17, 18);
const SURFACE: Color32 = Color32::from_rgb(29, 29, 31);
const LINE: Color32 = Color32::from_rgb(52, 52, 55);
const MUTED: Color32 = Color32::from_rgb(150, 150, 155);

enum Step {
    Ready,
    Working(Receiver<Result<(), String>>),
    Done,
    Failed(String),
}

struct Setup {
    uninstall: bool,
    /// Aktualizacja uruchomiona z programu: instaluje od razu i odpala nową wersję.
    update: bool,
    dir: PathBuf,
    desktop: bool,
    step: Step,
    icon: egui::TextureHandle,
}

/// Duży przycisk: biały (główny) albo z samą obwódką.
fn button(ui: &mut egui::Ui, text: &str, primary: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.16);
    let (fill, ink) = if primary {
        (Color32::WHITE.lerp_to_gamma(Color32::from_gray(205), hover), Color32::BLACK)
    } else {
        (BG.lerp_to_gamma(SURFACE, hover), Color32::WHITE)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 12.0, fill);
    if !primary {
        painter.rect_stroke(rect, 12.0, Stroke::new(1.0, LINE), StrokeKind::Inside);
    }
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(16.0), ink);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl Setup {
    fn start(&mut self, ctx: &egui::Context) {
        let (send, receive) = channel();
        let (dir, desktop, uninstall, ctx) = (self.dir.clone(), self.desktop, self.uninstall, ctx.clone());
        let tries = if self.update { 40 } else { 1 };
        std::thread::spawn(move || {
            let mut result = if uninstall { install::uninstall(&dir) } else { install::install(&dir, desktop) };
            // przy aktualizacji stary program może się jeszcze zamykać
            for _ in 1..tries {
                if result.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(750));
                result = install::install(&dir, desktop);
            }
            let _ = send.send(result);
            ctx.request_repaint();
        });
        self.step = Step::Working(receive);
    }

    fn title_bar(&self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click_and_drag());
        if response.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let close = egui::Rect::from_center_size(rect.right_center() - Vec2::new(14.0, 0.0), Vec2::splat(28.0));
        let x = ui.interact(close, response.id.with("x"), Sense::click());
        let painter = ui.painter();
        if x.hovered() {
            painter.rect_filled(close, 8.0, SURFACE);
        }
        let c = close.center();
        let ink = Stroke::new(1.3, MUTED);
        painter.line_segment([c + Vec2::splat(-4.5), c + Vec2::splat(4.5)], ink);
        painter.line_segment([c + Vec2::new(-4.5, 4.5), c + Vec2::new(4.5, -4.5)], ink);
        if x.clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for Setup {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Step::Working(receive) = &self.step {
            if let Ok(result) = receive.try_recv() {
                self.step = match result {
                    Ok(()) => Step::Done,
                    Err(e) => Step::Failed(e),
                };
            }
        }
        if self.update {
            if matches!(self.step, Step::Ready) {
                self.start(ui.ctx());
            } else if matches!(self.step, Step::Done) {
                let exe = self.dir.join(install::APP_EXE);
                let _ = std::process::Command::new(exe).current_dir(&self.dir).spawn();
                self.update = false;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        let frame = egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(36, 16));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            self.title_bar(ui);
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                ui.add(egui::Image::new(&self.icon).fit_to_exact_size(Vec2::splat(96.0)).corner_radius(CornerRadius::same(20)));
                ui.add_space(14.0);
                ui.label(RichText::new("Larp Terminal").size(28.0).strong().color(Color32::WHITE));
                ui.label(RichText::new(format!("wersja {}", env!("CARGO_PKG_VERSION"))).color(MUTED));
                ui.add_space(20.0);

                let text = match (&self.step, self.uninstall) {
                    (Step::Ready, false) => "Asystenci AI, pliki i zmiany w jednym oknie.",
                    (Step::Ready, true) => "Program i jego ustawienia zostaną usunięte.\nTwoje projekty zostają.",
                    (Step::Working(_), false) => "Instaluję…",
                    (Step::Working(_), true) => "Usuwam…",
                    (Step::Done, false) => "Gotowe. Znajdziesz go w menu Start.",
                    (Step::Done, true) => "Odinstalowano.",
                    (Step::Failed(e), _) => e.as_str(),
                };
                let color = if matches!(self.step, Step::Failed(_)) { Color32::from_rgb(235, 120, 125) } else { MUTED };
                ui.label(RichText::new(text).size(14.0).color(color));
            });

            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                match &self.step {
                    Step::Working(_) => {
                        ui.add(egui::Spinner::new().size(28.0).color(Color32::WHITE));
                    }
                    Step::Done => {
                        if button(ui, "Zamknij", self.uninstall).clicked() {
                            if self.uninstall {
                                install::remove_self_later(&self.dir);
                            }
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if !self.uninstall && button(ui, "Uruchom", true).clicked() {
                            let exe = self.dir.join(install::APP_EXE);
                            let _ = std::process::Command::new(exe).current_dir(&self.dir).spawn();
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    Step::Ready | Step::Failed(_) => {
                        ui.label(RichText::new(self.dir.to_string_lossy()).size(11.0).color(MUTED));
                        if !self.uninstall {
                            ui.checkbox(&mut self.desktop, "Skrót na pulpicie");
                        }
                        ui.add_space(6.0);
                        let label = match (self.uninstall, matches!(self.step, Step::Failed(_))) {
                            (_, true) => "Spróbuj ponownie",
                            (true, false) => "Odinstaluj",
                            (false, false) => "Zainstaluj",
                        };
                        if button(ui, label, true).clicked() {
                            self.start(ui.ctx());
                        }
                    }
                }
            });
        });
    }
}

fn main() -> eframe::Result {
    let uninstall = std::env::args().any(|a| a == "--uninstall");
    let update = std::env::args().any(|a| a == "--update");
    // odinstalowywacz działa na folderze, w którym sam leży
    let dir = uninstall
        .then(|| std::env::current_exe().ok()?.parent().map(PathBuf::from))
        .flatten()
        .unwrap_or_else(install::default_dir);
    let png = include_bytes!("../../assets/icon.png");
    let icon_data = eframe::icon_data::from_png_bytes(png).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([420.0, 500.0])
            .with_resizable(false)
            .with_decorations(false)
            .with_icon(icon_data.clone()),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Larp Terminal Setup",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            cc.egui_ctx.all_styles_mut(|s| {
                s.visuals.selection.bg_fill = Color32::from_gray(90);
                s.visuals.widgets.inactive.bg_fill = SURFACE;
            });
            let size = [icon_data.width as usize, icon_data.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &icon_data.rgba);
            let icon = cc.egui_ctx.load_texture("icon", image, egui::TextureOptions::LINEAR);
            Ok(Box::new(Setup { uninstall, update, dir, desktop: !update, step: Step::Ready, icon }))
        }),
    )
}
