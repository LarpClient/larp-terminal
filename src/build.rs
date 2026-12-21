//! Przyciski „Zbuduj” i „Uruchom” z podglądem wyniku.

use crate::term::Terminal;
use crate::{fx, theme, App};
use eframe::egui::{self, RichText};
use std::path::Path;
use std::time::Instant;

#[derive(Default)]
pub struct Build {
    /// Czy okienko z wynikiem jest widoczne.
    pub open: bool,
    job: Option<Terminal>,
    started: Option<Instant>,
    /// (udało się, ile sekund)
    result: Option<(bool, u64)>,
    command: String,
    running_app: bool,
}

/// Zgaduje polecenia po plikach w projekcie: (budowanie, uruchamianie).
pub fn detect(root: &Path) -> (String, String) {
    let has = |name: &str| root.join(name).is_file();
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    if has("Cargo.toml") {
        pair("cargo build --release", "cargo run --release")
    } else if has("package.json") {
        let text = std::fs::read_to_string(root.join("package.json")).unwrap_or_default();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let script = |n: &str| json["scripts"][n].is_string();
        let build = if script("build") { "npm run build" } else { "npm install" };
        let run = if script("dev") { "npm run dev" } else { "npm start" };
        pair(build, run)
    } else if has("gradlew.bat") {
        pair(".\\gradlew.bat build", ".\\gradlew.bat run")
    } else if has("pom.xml") {
        pair("mvn package", "mvn exec:java")
    } else if std::fs::read_dir(root).is_ok_and(|d| {
        d.flatten().any(|e| matches!(e.path().extension().and_then(|x| x.to_str()), Some("sln" | "csproj")))
    }) {
        pair("dotnet build", "dotnet run")
    } else if has("main.py") {
        pair("python -m compileall -q .", "python main.py")
    } else {
        pair("", "")
    }
}

impl App {
    fn commands(&self) -> (String, String) {
        let key = self.project.root.to_string_lossy();
        match self.settings.commands.get(key.as_ref()) {
            Some([b, r]) => (b.clone(), r.clone()),
            None => detect(&self.project.root),
        }
    }

    /// `run`: uruchamianie zamiast budowania.
    pub fn start_build(&mut self, ctx: &egui::Context, run: bool) {
        let (build, start) = self.commands();
        let command = if run { start } else { build };
        self.build.open = true;
        self.build.running_app = run;
        self.build.command = command.clone();
        self.build.result = None;
        self.build.job = None;
        if command.trim().is_empty() {
            return;
        }
        let args = [
            "-NoProfile".to_string(),
            "-Command".into(),
            format!("{command}; if ($?) {{ exit 0 }} else {{ exit 1 }}"),
        ];
        let shell = Path::new("powershell.exe");
        match Terminal::spawn(ctx, "Build".into(), shell, &args, &self.project.root) {
            Ok(mut t) => {
                t.focus_next = false;
                self.build.job = Some(t);
                self.build.started = Some(Instant::now());
            }
            Err(e) => self.status = format!("Nie udało się uruchomić: {e}"),
        }
    }

    pub fn build_panel(&mut self, ui: &mut egui::Ui) {
        if self.build.result.is_none()
            && let Some(ok) = self.build.job.as_mut().and_then(Terminal::exit_ok) {
                let secs = self.build.started.map_or(0, |s| s.elapsed().as_secs());
                self.build.result = Some((ok, secs));
            }
        let running = self.build.job.is_some() && self.build.result.is_none();
        let (mut again, mut stop, mut close, mut fix, mut save) = (false, false, false, false, false);
        ui.horizontal(|ui| {
            let what = if self.build.running_app { "Uruchamianie" } else { "Budowanie" };
            match self.build.result {
                _ if running => {
                    ui.spinner();
                    let secs = self.build.started.map_or(0, |s| s.elapsed().as_secs());
                    ui.label(RichText::new(format!("{what}…  {secs} s")).strong().color(theme::CHANGED));
                }
                Some((true, secs)) => {
                    ui.label(RichText::new(format!("✔ {what}: udane ({secs} s)")).strong().color(theme::ADDED));
                }
                Some((false, secs)) => {
                    ui.label(RichText::new(format!("✖ {what}: błąd ({secs} s)")).strong().color(theme::REMOVED));
                }
                None => {
                    ui.label(RichText::new(what).strong());
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = fx::button(ui, "×").clicked();
                if running {
                    stop = fx::button(ui, "Zatrzymaj").clicked();
                } else {
                    again = fx::button(ui, "Jeszcze raz").clicked();
                }
                if matches!(self.build.result, Some((false, _))) && !self.terminals.is_empty() {
                    fix = theme::primary(ui, "Napraw z AI").clicked();
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Polecenie").size(12.0).color(theme::MUTED));
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.build.command)
                    .hint_text("nie rozpoznałem projektu: wpisz polecenie i naciśnij Enter")
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY),
            );
            save = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        if let Some(job) = &mut self.build.job {
            job.ui(ui);
        }

        if save {
            let (mut build, mut run) = self.commands();
            *if self.build.running_app { &mut run } else { &mut build } = self.build.command.clone();
            let key = self.project.root.to_string_lossy().into_owned();
            self.settings.commands.insert(key, [build, run]);
            self.settings.save();
            again = true;
        }
        if again {
            self.start_build(ui.ctx(), self.build.running_app);
        }
        if stop {
            self.build.job = None;
        }
        if close {
            self.build.open = false;
            self.build.job = None;
        }
        if fix {
            let output = self.build.job.as_ref().map(|j| j.tail(60)).unwrap_or_default();
            let text = format!(
                "Polecenie `{}` kończy się błędem. Znajdź przyczynę i ją napraw. Wynik:\n{output}",
                self.build.command
            );
            if let Some(t) = self.terminals.get_mut(self.active_term) {
                t.paste(&text);
                self.status = "Wkleiłem błąd do asystenta: sprawdź i naciśnij Enter.".into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_rust_project() {
        let (build, run) = detect(Path::new(env!("CARGO_MANIFEST_DIR")));
        assert!(build.starts_with("cargo build") && run.starts_with("cargo run"));
    }
}
