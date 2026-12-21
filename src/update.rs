//! Aktualizacje: pytamy GitHuba o najnowsze wydanie, a instalator pobieramy dopiero po kliknięciu.

use crate::{session::Session, theme, App};
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Stroke, Vec2};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

/// Zwykła strona najnowszego wydania: przekierowuje na jego numer i nie ma limitu zapytań jak API.
const PAGE: &str = "https://github.com/LarpClient/larp-terminal/releases/latest";
const LATEST: &str = "https://api.github.com/repos/LarpClient/larp-terminal/releases/latest";
/// Instalator bierzemy tylko stąd.
const DOWNLOADS: &str = "https://github.com/LarpClient/larp-terminal/releases/download/";
const SETUP: &str = "LarpTerminal-Setup.exe";

#[derive(Clone)]
struct Release {
    version: String,
    url: String,
    sha256: Option<String>,
}

#[derive(Default)]
struct State {
    newer: Option<Release>,
    /// Wersja, której okienko zamknięto krzyżykiem.
    closed: Option<String>,
    downloading: bool,
    /// Instalator czeka, aż program się zamknie.
    quit: bool,
    note: Option<String>,
    /// Wynik ostatniego sprawdzenia: (czy się udało, opis, kiedy).
    checked: Option<(bool, String, std::time::Instant)>,
}

static STATE: Mutex<State> =
    Mutex::new(State { newer: None, closed: None, downloading: false, quit: false, note: None, checked: None });

fn hidden(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// `v1.2.3` jako liczby, żeby 0.10 było nowsze od 0.9.
fn number(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// Wydanie z odpowiedzi GitHuba, jeśli jest nowsze od tego programu.
fn newer(json: &str, mine: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let tag = v["tag_name"].as_str()?;
    if number(tag)? <= number(mine)? {
        return None;
    }
    let asset = v["assets"].as_array()?.iter().find(|a| a["name"] == SETUP)?;
    let url = asset["browser_download_url"].as_str()?;
    url.starts_with(DOWNLOADS).then(|| Release {
        version: tag.trim_start_matches('v').to_string(),
        url: url.to_string(),
        sha256: asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(String::from),
    })
}

static CHECK_NOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `curl` z Windowsa. Nie odrzucamy certyfikatu tylko dlatego, że serwer unieważnień nie odpowiada
/// (częste za niektórymi antywirusami); sam certyfikat dalej jest sprawdzany.
fn curl() -> Command {
    let mut cmd = hidden("curl.exe");
    cmd.args(["-sS", "--ssl-revoke-best-effort", "--max-time", "600", "--connect-timeout", "20"]);
    cmd
}

/// Numer wersji z adresu, na który przekierowuje strona najnowszego wydania.
fn tag_of(redirect: &str) -> Option<String> {
    let tag = redirect.trim().rsplit_once("/releases/tag/")?.1;
    number(tag)?;
    Some(tag.to_string())
}

/// `Ok(Some)`, gdy jest nowsze wydanie; `Err` z powodem, gdy nie dało się sprawdzić.
fn look(mine: &str) -> Result<Option<Release>, String> {
    let out = curl()
        .args(["-o", "NUL", "-w", "%{redirect_url}", PAGE])
        .output()
        .map_err(|_| "brakuje curl.exe w Windowsie".to_string())?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(why.lines().next().unwrap_or("brak połączenia").chars().take(120).collect());
    }
    let tag = tag_of(&String::from_utf8_lossy(&out.stdout)).ok_or("GitHub nie podał numeru wydania")?;
    if number(&tag) <= number(mine) {
        return Ok(None);
    }
    // API daje sumę kontrolną pliku; bez niego (np. wyczerpany limit) i tak można pobrać
    let full = curl().args(["-L", "--fail", LATEST]).output().ok().filter(|o| o.status.success());
    let release = full.and_then(|o| newer(&String::from_utf8_lossy(&o.stdout), mine));
    Ok(Some(release.unwrap_or_else(|| Release {
        version: tag.trim_start_matches('v').to_string(),
        url: format!("{DOWNLOADS}{tag}/{SETUP}"),
        sha256: None,
    })))
}

/// Sprawdza przy starcie, potem co 5 minut i na życzenie.
pub fn start(ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::spawn(move || loop {
        let result = match look(env!("CARGO_PKG_VERSION")) {
            Ok(Some(release)) => {
                let note = format!("Jest nowsza wersja: {}", release.version);
                STATE.lock().unwrap().newer = Some(release);
                (true, note)
            }
            Ok(None) => (true, "Masz najnowszą wersję.".to_string()),
            Err(why) => (false, format!("Nie mogę sprawdzić: {why}")),
        };
        STATE.lock().unwrap().checked = Some((result.0, result.1, std::time::Instant::now()));
        ctx.request_repaint();
        for _ in 0..300 {
            if CHECK_NOW.swap(false, std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

/// Sekcja „O programie” w Ustawieniach.
pub fn about(ui: &mut egui::Ui) {
    ui.label(RichText::new(format!("Larp Terminal {}", env!("CARGO_PKG_VERSION"))).strong());
    let (checked, newer) = {
        let s = STATE.lock().unwrap();
        (s.checked.clone(), s.newer.is_some())
    };
    ui.horizontal(|ui| {
        if crate::fx::button(ui, "Sprawdź aktualizacje").clicked() {
            CHECK_NOW.store(true, std::sync::atomic::Ordering::Relaxed);
            // okienko o nowej wersji wraca, nawet jeśli je wcześniej zamknięto
            STATE.lock().unwrap().closed = None;
        }
        match &checked {
            Some((ok, text, at)) => {
                let color = if *ok { theme::ADDED } else { theme::REMOVED };
                let ago = at.elapsed().as_secs();
                let when = if ago < 60 { "przed chwilą".to_string() } else { format!("{} min temu", ago / 60) };
                ui.label(RichText::new(format!("{text} ({when})")).size(12.5).color(color));
            }
            None => {
                ui.label(RichText::new("Jeszcze nie sprawdzono.").size(12.5).color(theme::MUTED));
            }
        }
    });
    if newer {
        ui.label(RichText::new("Okienko z aktualizacją pokaże się samo.").size(12.0).color(theme::MUTED));
    }
}

fn checksum(file: &Path) -> Option<String> {
    let out = hidden("certutil.exe").arg("-hashfile").arg(file).arg("SHA256").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().map(|l| l.replace(' ', "").to_lowercase()).find(|l| l.len() == 64 && l.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn fetch(release: &Release) -> Result<PathBuf, String> {
    let file = std::env::temp_dir().join(SETUP);
    let done = curl().args(["-L", "--fail", "-o"]).arg(&file).arg(&release.url).status();
    if !done.is_ok_and(|s| s.success()) {
        return Err("Nie udało się pobrać. Sprawdź internet.".into());
    }
    if let Some(expected) = &release.sha256
        && checksum(&file).as_deref() != Some(expected.as_str())
    {
        let _ = std::fs::remove_file(&file);
        return Err("Pobrany plik jest uszkodzony. Spróbuj jeszcze raz.".into());
    }
    Ok(file)
}

fn install(ctx: &egui::Context, release: Release) {
    STATE.lock().unwrap().downloading = true;
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = fetch(&release).and_then(|setup| {
            Command::new(setup).arg("--update").spawn().map_err(|e| format!("Nie udało się uruchomić: {e}"))
        });
        let mut s = STATE.lock().unwrap();
        s.downloading = false;
        match result {
            Ok(_) => s.quit = true,
            Err(e) => s.note = Some(e),
        }
        drop(s);
        ctx.request_repaint();
    });
}

/// Duży żółty trójkąt z wykrzyknikiem.
fn warning_sign(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(96.0, 84.0), Sense::hover());
    let painter = ui.painter();
    let c = rect.center();
    let corners = vec![c + Vec2::new(0.0, -40.0), c + Vec2::new(46.0, 38.0), c + Vec2::new(-46.0, 38.0)];
    painter.add(egui::Shape::convex_polygon(corners, theme::CHANGED, Stroke::new(3.0, theme::CHANGED)));
    let dark = Color32::from_rgb(30, 24, 10);
    painter.line_segment([c + Vec2::new(0.0, -12.0), c + Vec2::new(0.0, 14.0)], Stroke::new(9.0, dark));
    painter.circle_filled(c + Vec2::new(0.0, 26.0), 5.5, dark);
}

fn big_button(ui: &mut egui::Ui, text: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width() - 48.0, 56.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
    let fill = theme::CHANGED.lerp_to_gamma(Color32::from_rgb(255, 206, 110), hover);
    ui.painter().rect_filled(rect, 14.0, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(19.0),
        Color32::from_rgb(30, 24, 10),
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl App {
    /// Instalator już czeka: zamykamy się naprawdę, nie do zasobnika.
    pub fn update_quit(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut STATE.lock().unwrap().quit) {
            self.quit_allowed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Czy zamknięcie coś by przerwało albo zgubiło.
    pub fn unfinished(&self) -> bool {
        self.docs.iter().any(crate::editor::Document::dirty)
            || self.terminals.iter().any(Session::busy)
            || self.parked.iter().any(|p| {
                p.docs.iter().any(crate::editor::Document::dirty) || p.terminals.iter().any(Session::busy)
            })
    }

    /// Okienko na środku o nowej wersji. Zamyka się tylko krzyżykiem.
    pub fn update_window(&mut self, ctx: &egui::Context) {
        let (release, downloading, note) = {
            let s = STATE.lock().unwrap();
            if !self.settings.check_updates {
                return;
            }
            let Some(release) = s.newer.clone() else { return };
            // zamknięte okienko wraca po następnym uruchomieniu albo przy jeszcze nowszej wersji
            if s.closed.as_ref() == Some(&release.version) {
                return;
            }
            (release, s.downloading, s.note.clone())
        };
        let (mut close, mut go) = (false, false);
        egui::Modal::new(egui::Id::NULL.with("update")).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, 8.0, Color32::from_white_alpha(24));
                }
                let c = rect.center();
                let ink = Stroke::new(1.8, theme::TEXT);
                ui.painter().line_segment([c + Vec2::splat(-7.0), c + Vec2::splat(7.0)], ink);
                ui.painter().line_segment([c + Vec2::new(-7.0, 7.0), c + Vec2::new(7.0, -7.0)], ink);
                close = response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            });
            ui.vertical_centered(|ui| {
                warning_sign(ui);
                ui.add_space(14.0);
                ui.label(RichText::new("Musisz pobrać aktualizację").size(27.0).strong().color(theme::CHANGED));
                ui.add_space(6.0);
                let text = format!("Wyszła nowa wersja {}, a masz {}.", release.version, env!("CARGO_PKG_VERSION"));
                ui.label(RichText::new(text).size(16.0));
                ui.label(RichText::new("Program sam się zainstaluje i uruchomi od nowa.").size(14.0).color(theme::MUTED));
                ui.add_space(22.0);
                if downloading {
                    ui.add(egui::Spinner::new().size(36.0).color(theme::CHANGED));
                    ui.label(RichText::new("Pobieram…").size(16.0));
                } else {
                    go = big_button(ui, "Pobierz i zainstaluj");
                }
                if let Some(note) = &note {
                    ui.add_space(10.0);
                    ui.label(RichText::new(note).size(14.0).color(theme::REMOVED));
                }
                ui.add_space(10.0);
            });
        });
        if close {
            STATE.lock().unwrap().closed = Some(release.version.clone());
        }
        if go {
            if self.unfinished() {
                let text = "Najpierw zapisz pliki i poczekaj, aż asystenci skończą.";
                STATE.lock().unwrap().note = Some(text.into());
            } else {
                STATE.lock().unwrap().note = None;
                install(ctx, release);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_from_the_redirect() {
        let url = "https://github.com/LarpClient/larp-terminal/releases/tag/v0.3.4";
        assert_eq!(tag_of(url).as_deref(), Some("v0.3.4"));
        assert_eq!(tag_of("https://github.com/x/y"), None);
        assert_eq!(tag_of(""), None);
    }

    /// Prawdziwe sprawdzenie na GitHubie: dla starej wersji coś znajdzie, dla bardzo nowej nic.
    #[test]
    #[ignore]
    fn checks_the_real_releases() {
        let release = look("0.0.1").unwrap().unwrap();
        println!("najnowsze: {} suma: {}", release.version, release.sha256.is_some());
        assert!(release.url.starts_with(DOWNLOADS));
        assert!(look("99.0.0").unwrap().is_none());
    }

    #[test]
    fn offers_only_a_newer_release_from_our_page() {
        let answer = |tag: &str, url: &str| {
            format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"{SETUP}","browser_download_url":"{url}","digest":"sha256:ab"}}]}}"#)
        };
        let ours = format!("{DOWNLOADS}v0.10.0/{SETUP}");
        let release = newer(&answer("v0.10.0", &ours), "0.9.0").unwrap();
        assert!(release.version == "0.10.0" && release.sha256.as_deref() == Some("ab"));
        assert!(newer(&answer("v0.9.0", &ours), "0.9.0").is_none());
        assert!(newer(&answer("v1.0.0", "https://example.com/x.exe"), "0.9.0").is_none());
    }
}
