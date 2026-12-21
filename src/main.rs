//! Larp Terminal: podgląd i edycja plików obok terminali z narzędziami AI.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod agents;
mod attach;
mod auth;
mod background;
mod build;
mod chat;
mod chats;
mod editor;
mod fx;
mod files;
mod media;
mod past;
mod picker;
mod plugins;
mod project;
mod search;
mod session;
mod settings;
mod settings_ui;
mod sidebar;
mod stars;
mod store;
mod talk;
mod talk_view;
mod term;
mod theme;
mod topbar;
mod tray;
mod update;
mod usage;
mod voice;
mod win;
mod window;
mod workspaces;

use agents::Agent;
use auth::Auth;
use eframe::egui::{self, Key, Modifiers, RichText};
use editor::{code_view, diff_view, Document};
use media::Media;
use project::{diff, read_text, Project};
use search::{Mode, Outcome, Search};
use session::{Body, Session};
use settings::{Background, Settings};
use usage::{short, Report, Usage};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use talk::{Seat, Talk};
use term::Terminal;

/// Gotowe polecenia dla osób, które nie wiedzą, jak zacząć.
const PROMPTS: [(&str, &str); 5] = [
    ("Wyjaśnij projekt", "Wyjaśnij mi prostymi słowami, co robi ten projekt."),
    ("Napraw błędy", "Znajdź błędy w tym projekcie i je napraw."),
    ("Zbuduj i odpal", "Zbuduj ten projekt i go uruchom. Jeśli coś nie działa, napraw."),
    ("Upiększ wygląd", "Popraw wygląd aplikacji: ma być czysto, minimalistycznie i czytelnie."),
    ("Co zmieniłeś?", "Wypisz krótko i prostymi słowami, co ostatnio zmieniłeś."),
];

pub struct Change {
    pub path: PathBuf,
    pub at: Instant,
    pub added: usize,
    pub removed: usize,
}

pub struct App {
    pub project: Project,
    agents: Vec<Agent>,
    pub docs: Vec<Document>,
    pub active: usize,
    /// Otwarte rozmowy (czaty i, dla części narzędzi, terminale).
    terminals: Vec<Session>,
    active_term: usize,
    settings: Settings,
    saved_settings: Settings,
    show_settings: bool,
    show_usage: bool,
    show_plugins: bool,
    /// Własny plugin w trakcie wpisywania: (nazwa, adres albo pakiet).
    custom: (String, String),
    custom_open: bool,
    chat_dialog: Option<chats::ChatDialog>,
    plugin_search: String,
    /// 0 = wszystkie, 1 = tylko dodane.
    plugin_tab: u8,
    /// Nazwa nowego projektu, gdy otwarte jest okienko.
    new_project: Option<(String, PathBuf, bool)>,
    usage: Usage,
    auth: Auth,
    /// Wczytane zdjęcie tła: (ścieżka, obraz).
    image: Option<(String, egui::TextureHandle)>,
    /// Pozostałe otwarte projekty.
    parked: Vec<workspaces::Parked>,
    /// Kolejność kart projektów.
    tabs: Vec<PathBuf>,
    overview: bool,
    confirm_close: Option<PathBuf>,
    pub build: build::Build,
    pub dir_cache: sidebar::DirCache,
    pub status: String,
    /// Skopiowany lub wycięty plik (`true` = wycięty).
    pub clipboard: Option<(PathBuf, bool)>,
    pub file_dialog: Option<files::Dialog>,
    /// Ścieżki właśnie zmienione ręcznie, z chwilą zmiany.
    pub quiet: Vec<(PathBuf, Instant)>,
    /// Rozwinięte foldery w drzewie.
    pub expanded: HashSet<PathBuf>,
    pub side_tab: sidebar::Tab,
    pub history: Vec<Change>,
    /// Ostatnio widziana treść, żeby historia liczyła tylko nowy krok.
    last_seen: HashMap<PathBuf, String>,
    search: Option<Search>,
    media: Media,
    recent: Vec<PathBuf>,
    confirm_revert: Option<PathBuf>,
    /// Okienko "na pewno zamknąć?" i zgoda użytkownika.
    asking_to_quit: bool,
    quit_allowed: bool,
    /// Lewy pasek z rozmowami i prawy panel z plikami.
    show_nav: bool,
    show_side: bool,
    /// Ekran nowej rozmowy zamiast otwartej.
    home: bool,
    composer: String,
    /// Załączniki wiadomości na ekranie startowym.
    attachments: Vec<PathBuf>,
    focus_composer: bool,
    /// Numer asystenta wybranego dla nowej rozmowy.
    pick: usize,
    model_filter: String,
    past: past::Past,
    /// Ostatnio ustawione krycie okna.
    opacity: u8,
    /// Czy już mrugnęliśmy, że któryś asystent czeka na zgodę.
    asked: bool,
    /// Okno schowane do ikonki przy zegarku.
    hidden: bool,
    /// Czy powiedzieliśmy już, gdzie ono znika.
    told_about_tray: bool,
}

fn state_file(ext: &str) -> PathBuf {
    std::env::current_exe().unwrap_or_default().with_extension(ext)
}

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn load_recent() -> Vec<PathBuf> {
    std::fs::read_to_string(state_file("recent"))
        .unwrap_or_default()
        .lines()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .collect()
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // Segoe UI do interfejsu, Consolas do kodu, symbole Segoe na zapas
    for (name, file, family, first) in [
        ("segoe", "segoeui.ttf", egui::FontFamily::Proportional, true),
        ("consolas", "consola.ttf", egui::FontFamily::Monospace, true),
        ("georgia", "georgia.ttf", egui::FontFamily::Name("title".into()), true),
        ("symbols", "seguisym.ttf", egui::FontFamily::Proportional, false),
        ("symbols", "seguisym.ttf", egui::FontFamily::Monospace, false),
    ] {
        let Ok(bytes) = std::fs::read(Path::new("C:\\Windows\\Fonts").join(file)) else { continue };
        fonts.font_data.insert(name.into(), egui::FontData::from_owned(bytes).into());
        let list = fonts.families.entry(family).or_default();
        if first {
            list.insert(0, name.into());
        } else {
            list.push(name.into());
        }
    }
    // gdyby nie było Georgii, tytuły piszemy zwykłą czcionką
    let fallback = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.entry(egui::FontFamily::Name("title".into())).or_default().extend(fallback);
    ctx.set_fonts(fonts);
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, root: PathBuf) -> Self {
        setup_style(&cc.egui_ctx);
        let agents = agents::detect(&cc.egui_ctx);
        let tools = agents.iter().map(|a| (a.name, a.exe.clone())).collect();
        let mut app = Self {
            project: Project::open(&cc.egui_ctx, root.clone()),
            agents,
            auth: Auth::start(&cc.egui_ctx, tools),
            image: None,
            parked: Vec::new(),
            tabs: vec![root.clone()],
            overview: false,
            confirm_close: None,
            build: Default::default(),
            dir_cache: Default::default(),
            docs: Vec::new(),
            active: 0,
            terminals: Vec::new(),
            active_term: 0,
            settings: Settings::load(),
            saved_settings: Settings::load(),
            show_settings: false,
            show_usage: false,
            show_plugins: false,
            custom: Default::default(),
            custom_open: false,
            chat_dialog: None,
            plugin_search: String::new(),
            plugin_tab: 0,
            new_project: None,
            usage: Usage::start(&cc.egui_ctx),
            clipboard: None,
            file_dialog: None,
            quiet: Vec::new(),
            status: "Gotowe.".into(),
            expanded: HashSet::new(),
            side_tab: sidebar::Tab::Files,
            history: Vec::new(),
            last_seen: HashMap::new(),
            search: None,
            media: Media::start(&cc.egui_ctx),
            recent: load_recent(),
            confirm_revert: None,
            asking_to_quit: false,
            quit_allowed: false,
            show_nav: true,
            show_side: false,
            home: true,
            composer: String::new(),
            attachments: Vec::new(),
            focus_composer: true,
            pick: 0,
            model_filter: String::new(),
            past: past::Past::start(&cc.egui_ctx),
            opacity: 255,
            asked: false,
            hidden: false,
            told_about_tray: false,
        };
        app.pick = app.agents.iter().position(|a| a.name == app.settings.last_agent).unwrap_or(0);
        app.apply_look(&cc.egui_ctx);
        tray::start(&cc.egui_ctx);
        if app.settings.check_updates {
            update::start(&cc.egui_ctx);
        }
        app.remember(&root);
        app
    }

    pub fn remember(&mut self, root: &Path) {
        self.recent.retain(|p| p != root);
        self.recent.insert(0, root.to_path_buf());
        self.recent.truncate(10);
        let list: Vec<_> = self.recent.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let _ = std::fs::write(state_file("recent"), list.join("\n"));
    }

    pub fn open_file(&mut self, path: &Path) {
        self.show_side = true;
        if let Some(i) = self.docs.iter().position(|d| d.path == path) {
            self.active = i;
            return;
        }
        let changed = self.project.changed.contains(path);
        let deleted = changed && !path.exists();
        let raw = if deleted { Some(String::new()) } else { read_text(path) };
        let Some(raw) = raw else {
            self.status = format!("Nie pokażę {}: binarny albo za duży.", name_of(path));
            return;
        };
        let base = if changed { self.project.old_text(path) } else { raw.clone() };
        let mut doc = Document::new(path.to_path_buf(), &raw, &base, deleted);
        doc.show_diff = deleted;
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
    }

    fn save(&mut self) {
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        if doc.deleted {
            return;
        }
        let out = if doc.crlf { doc.text.replace('\n', "\r\n") } else { doc.text.clone() };
        match std::fs::write(&doc.path, out) {
            Ok(()) => {
                doc.saved = doc.text.clone();
                doc.conflict = false;
                self.status = format!("Zapisano {}", name_of(&doc.path));
            }
            Err(e) => self.status = format!("Błąd zapisu: {e}"),
        }
    }

    /// Przywraca plik do wersji sprzed zmian.
    fn revert(&mut self, path: &Path) {
        let old = self.project.old_text(path);
        match std::fs::write(path, &old) {
            Ok(()) => {
                if let Some(doc) = self.docs.iter_mut().find(|d| d.path == path) {
                    *doc = Document::new(path.to_path_buf(), &old, &old, false);
                }
                self.last_seen.remove(path);
                self.project.accept(path);
                self.status = format!("Cofnięto zmiany w {}", name_of(path));
            }
            Err(e) => self.status = format!("Nie udało się cofnąć: {e}"),
        }
    }

    fn apply_disk_changes(&mut self) {
        for path in self.project.poll() {
            if self.quiet.iter().any(|(p, at)| at.elapsed() < Duration::from_secs(3) && path.starts_with(p)) {
                self.project.accept(&path);
                continue;
            }
            let deleted = !path.exists();
            let Some(raw) = (if deleted { Some(String::new()) } else { read_text(&path) }) else { continue };
            let text = raw.replace("\r\n", "\n");
            let base = self.project.old_text(&path);
            let open = self.docs.iter().position(|d| d.path == path);
            // nasz własny zapis z edytora nie trafia do historii
            if let Some(i) = open
                && !deleted && text == self.docs[i].saved {
                    self.last_seen.insert(path, text);
                    continue;
                }
            let before = self.last_seen.insert(path.clone(), text.clone()).unwrap_or_else(|| base.replace("\r\n", "\n"));
            if before == text && !deleted {
                continue;
            }
            let step = diff(&before, &text);
            let (added, removed) = editor::counts(&step);
            self.history.push(Change { path: path.clone(), at: Instant::now(), added, removed });
            if self.history.len() > 200 {
                self.history.remove(0);
            }

            let busy = self.docs.get(self.active).is_some_and(Document::dirty);
            if let Some(i) = open {
                let doc = &mut self.docs[i];
                if doc.dirty() {
                    doc.conflict = true;
                    continue;
                }
                let show = doc.show_diff;
                *doc = Document::new(path.clone(), &raw, &base, deleted);
                doc.show_diff = show || self.settings.follow;
            }
            if self.settings.follow && !busy {
                self.open_file(&path);
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.show_diff = true;
                }
            }
        }
    }

    /// Nowa albo wznowiona rozmowa, od razu z poleceniem, jeśli jest.
    fn launch(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        topic: Option<String>,
        prompt: Option<String>,
        resume: Option<&past::PastChat>,
    ) {
        let agent = &self.agents[index];
        let mut title = agent.name.to_string();
        // wznowiona rozmowa zostaje przy swoim modelu
        let model = agent.selected.clone().filter(|_| resume.is_none());
        if let Some(model) = &model {
            title = format!("{title} · {}", model.rsplit('/').next().unwrap_or(model));
        }
        // zapisany czat wraca w całości, z tym samym zespołem
        if let Some(past) = resume.filter(|p| p.saved) {
            let Some(saved) = store::load(&past.path) else {
                self.status = "Nie udało się wczytać tej rozmowy.".into();
                return;
            };
            let seats: Vec<Seat> = saved
                .seats
                .iter()
                .filter_map(|s| {
                    let a = self.agents.iter().find(|a| a.name == s.agent)?;
                    Some(Seat::new(a.name, &a.exe, s.model.clone(), s.effort.clone()))
                })
                .collect();
            if seats.len() != saved.seats.len() {
                self.status = "Brakuje któregoś z narzędzi AI z tej rozmowy.".into();
                return;
            }
            let Some(mut chat) = Talk::restore(&self.project.root, saved, seats) else { return };
            chat.permission = self.settings.permission.clone();
            self.terminals.push(Session::new(title, agent.name, topic, Body::Talk(Box::new(chat))));
            self.active_term = self.terminals.len() - 1;
            self.home = false;
            self.overview = false;
            return;
        }
        let body = if talk::supports(agent.name) {
            let effort = agent.effort.clone().filter(|_| resume.is_none());
            let mut chat = Talk::new(&self.project.root, Seat::new(agent.name, &agent.exe, model, effort));
            // w nowej rozmowie dołączają modele przypisane do projektu
            if resume.is_none() {
                for m in self.team() {
                    if let Some(a) = self.agents.iter().find(|a| a.name == m.agent) {
                        chat.seats.push(Seat::new(a.name, &a.exe, m.model, m.effort));
                    }
                }
            }
            chat.permission = self.settings.permission.clone();
            if let Some(past) = resume {
                chat.resume(&past.id, talk::history(past.agent, &past.path, &past.id));
                chat.title = past.title.clone();
            }
            if let Some(prompt) = prompt {
                chat.send(ctx, prompt);
            }
            Body::Talk(Box::new(chat))
        } else {
            let mut args = Vec::new();
            if let Some(model) = model {
                args.extend([agent.model_flag.to_string(), model]);
            }
            match Terminal::spawn(ctx, &agent.exe, &args, &self.project.root) {
                Ok(mut t) => {
                    t.pending = prompt;
                    Body::Term(Box::new(t))
                }
                Err(e) => {
                    self.status = format!("Nie udało się uruchomić {}: {e}", agent.name);
                    return;
                }
            }
        };
        self.terminals.push(Session::new(title, agent.name, topic, body));
        self.active_term = self.terminals.len() - 1;
        self.home = false;
        self.overview = false;
    }

    /// Dodatkowe modele otwartego projektu.
    pub fn team(&self) -> Vec<settings::Member> {
        let key = self.project.root.to_string_lossy();
        self.settings.teams.get(key.as_ref()).cloned().unwrap_or_default()
    }

    pub fn set_team(&mut self, team: Vec<settings::Member>) {
        let key = self.project.root.to_string_lossy().into_owned();
        if team.is_empty() {
            self.settings.teams.remove(&key);
        } else {
            self.settings.teams.insert(key, team);
        }
        self.settings.save();
    }

    pub fn pick_folder(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new().set_directory(&self.project.root).pick_folder() {
            self.open_folder(ctx, dir);
        }
    }

    pub fn open_search(&mut self, mode: Mode) {
        self.search = Some(Search::new(&self.project.root, mode));
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // zabieramy skróty zanim trafią do terminala
        let (text, files) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::F),
                i.consume_key(Modifiers::COMMAND, Key::K),
            )
        });
        if text {
            self.open_search(Mode::Text);
        } else if files {
            self.open_search(Mode::Files);
        }
    }

    fn search_window(&mut self, ctx: &egui::Context) {
        let Some(search) = &mut self.search else { return };
        match search.ui(ctx, &self.project.root) {
            Outcome::Keep => {}
            Outcome::Close => self.search = None,
            Outcome::Open(path, line) => {
                self.search = None;
                self.open_file(&path);
                if let (Some(line), Some(doc)) = (line, self.docs.get_mut(self.active)) {
                    doc.show_diff = false;
                    doc.jump = Some(line);
                }
            }
        }
    }

    pub fn apply_look(&mut self, ctx: &egui::Context) {
        theme::apply(ctx, &self.settings);
        ctx.set_zoom_factor(self.settings.zoom);
        let Some(path) = self.settings.image.clone() else { return };
        if self.image.as_ref().is_some_and(|(p, _)| *p == path) {
            return;
        }
        match background::load_image(ctx, &path) {
            Ok(texture) => self.image = Some((path, texture)),
            Err(e) => {
                self.image = None;
                self.settings.image = None;
                self.settings.background = Background::Stars;
                theme::apply(ctx, &self.settings);
                self.status = format!("Nie udało się wczytać zdjęcia: {e}");
            }
        }
    }

    /// Jeden plik z notatkami, który czytają Claude Code, Codex i OpenCode.
    pub fn shared_notes(&mut self) {
        let root = self.project.root.clone();
        let notes = root.join("AGENTS.md");
        let claude = root.join("CLAUDE.md");
        let write = |path: &Path, text: &str| -> std::io::Result<()> {
            if path.exists() {
                Ok(())
            } else {
                std::fs::write(path, text)
            }
        };
        let result = write(&notes, NOTES).and_then(|()| write(&claude, "@AGENTS.md\n"));
        match result {
            Ok(()) => {
                self.status = "Wspólne notatki są w AGENTS.md. Dopisz tam, co każde AI ma wiedzieć.".into();
                self.open_file(&notes);
            }
            Err(e) => self.status = format!("Nie udało się utworzyć notatek: {e}"),
        }
    }

    fn new_project_window(&mut self, ctx: &egui::Context) {
        let Some((name, parent, notes)) = &mut self.new_project else { return };
        let (mut create, mut cancel) = (false, false);
        let modal = egui::Modal::new(egui::Id::NULL.with("new-project")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new("Nowy projekt").size(18.0).strong());
            ui.label("Nazwa");
            let edit = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).hint_text("np. moja-gra"));
            if name.is_empty() {
                edit.request_focus();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(parent.to_string_lossy()).color(theme::MUTED));
                let change = fx::button(ui, "Zmień folder").clicked();
                if let Some(dir) = change.then(|| rfd::FileDialog::new().set_directory(&*parent).pick_folder()).flatten() {
                    *parent = dir;
                }
            });
            ui.checkbox(notes, "Dodaj wspólne notatki dla AI");
            ui.horizontal(|ui| {
                create = theme::primary(ui, "Utwórz").clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                cancel = fx::button(ui, "Anuluj").clicked();
            });
        });
        if cancel || modal.should_close() {
            self.new_project = None;
            return;
        }
        if !create {
            return;
        }
        let clean = name.trim().to_string();
        let bad = clean.is_empty() || clean.ends_with('.') || clean.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
        let dir = parent.join(&clean);
        let notes = *notes;
        if bad || dir.exists() {
            self.status = "Podaj inną nazwę: bez znaków specjalnych i taką, której jeszcze nie ma.".into();
            return;
        }
        self.new_project = None;
        match std::fs::create_dir_all(&dir) {
            Ok(()) => {
                self.open_folder(ctx, dir);
                if notes {
                    self.shared_notes();
                }
            }
            Err(e) => self.status = format!("Nie udało się utworzyć projektu: {e}"),
        }
    }

    fn usage_window(&mut self, ctx: &egui::Context) {
        if !self.show_usage {
            return;
        }
        let report = self.usage.report.lock().unwrap().clone();
        let mut open = true;
        egui::Window::new("Konta, limity i zużycie")
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt("accounts").max_height(380.0).show(ui, |ui| {
                    self.accounts_section(ui, &report);
                });
                if !report.ready {
                    ui.label("Liczę…");
                    return;
                }
                ui.separator();
                theme::heading(ui, "TEN PROJEKT");
                for name in ["Claude Code", "Codex", "OpenCode"] {
                    let t = report.for_project(&self.project.root, name);
                    ui.label(format!(
                        "{name}:  {} wysłane · {} odpowiedzi · {} z pamięci",
                        short(t.input),
                        short(t.output),
                        short(t.cached)
                    ));
                }
                ui.separator();
                theme::heading(ui, "NA JAKIE MODELE (wszystkie projekty)");
                egui::ScrollArea::vertical().id_salt("models").max_height(200.0).show(ui, |ui| {
                    egui::Grid::new("by-model").striped(true).num_columns(4).show(ui, |ui| {
                        for (agent, model, t) in report.by_model() {
                            ui.label(model);
                            ui.label(RichText::new(agent).color(theme::MUTED));
                            ui.label(short(t.main()));
                            ui.label(RichText::new(format!("+ {} z pamięci", short(t.cached))).color(theme::MUTED));
                            ui.end_row();
                        }
                    });
                });
                ui.separator();
                theme::heading(ui, "WSZYSTKIE PROJEKTY");
                let rows = report.by_project();
                egui::ScrollArea::vertical().id_salt("projects").max_height(220.0).show(ui, |ui| {
                    egui::Grid::new("all-projects").striped(true).num_columns(3).show(ui, |ui| {
                        for ((dir, agent), t) in rows.into_iter().take(40) {
                            let name: String = name_of(&dir).chars().take(40).collect();
                            ui.label(name).on_hover_text(dir.to_string_lossy());
                            ui.label(RichText::new(agent).color(theme::MUTED));
                            ui.label(short(t.main()));
                            ui.end_row();
                        }
                    });
                });
            });
        // przycisk w środku (np. „Zaloguj”) sam zamyka okno
        self.show_usage &= open;
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.settings.show_media {
                let track = self.media.track.lock().unwrap().clone();
                match track {
                    Some(t) => {
                        if theme::media_button(ui, -1).on_hover_text("Poprzedni").clicked() {
                            self.media.send(media::Command::Previous);
                        }
                        if theme::media_button(ui, if t.playing { 0 } else { 1 }).on_hover_text("Graj / pauza").clicked() {
                            self.media.send(media::Command::Toggle);
                        }
                        if theme::media_button(ui, 2).on_hover_text("Następny").clicked() {
                            self.media.send(media::Command::Next);
                        }
                        ui.add_space(6.0);
                        let short: String = t.title.chars().take(60).collect();
                        ui.label(RichText::new(short).strong());
                        let artist: String = t.artist.chars().take(40).collect();
                        ui.label(RichText::new(artist).color(theme::MUTED));
                        ui.label(RichText::new(&t.app).size(11.5).color(theme::ADDED));
                        if let Some(p) = t.progress {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(110.0, 4.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 2.0, theme::BORDER);
                            let mut done = rect;
                            done.set_width(rect.width() * p);
                            ui.painter().rect_filled(done, 2.0, theme::TEXT);
                        }
                    }
                    None => {
                        ui.label(RichText::new("Nic teraz nie leci").color(theme::MUTED));
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(&self.status).size(12.0).color(theme::MUTED));
            });
        });
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        if self.docs.is_empty() {
            return;
        }
        self.active = self.active.min(self.docs.len() - 1);
        let mut close = None;
        ui.horizontal_wrapped(|ui| {
            for (i, d) in self.docs.iter().enumerate() {
                let (color, _) = theme::file_style(&name_of(&d.path));
                let mark = if d.dirty() { "  ●" } else { "" };
                let title = RichText::new(format!("{}{mark}", name_of(&d.path))).color(color);
                let tab = ui.selectable_label(i == self.active, title);
                if tab.clicked() {
                    self.active = i;
                }
                let x = ui.add(egui::Button::new(RichText::new("×").color(theme::MUTED)).frame(false));
                if tab.middle_clicked() || x.clicked() {
                    close = Some(i);
                }
                ui.add_space(6.0);
            }
        });
        if let Some(i) = close {
            if self.docs[i].dirty() {
                self.active = i;
                self.status = "Najpierw zapisz (Ctrl+S).".into();
            } else {
                self.docs.remove(i);
                if self.active > i {
                    self.active -= 1;
                }
                return;
            }
        }
        self.toolbar(ui);
        ui.separator();
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        if doc.show_diff || doc.deleted {
            diff_view(ui, doc);
        } else {
            code_view(ui, doc);
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let path = self.docs[self.active].path.clone();
        let changed = self.project.changed.contains(&path);
        let can_revert = changed && self.project.has_baseline(&path);
        let has_terminal = !self.terminals.is_empty();
        let (mut save, mut accept, mut revert, mut send) = (false, false, false, false);
        ui.horizontal_wrapped(|ui| {
            let confirm = self.confirm_revert.as_ref() == Some(&path);
            let doc = &mut self.docs[self.active];
            if doc.dirty() {
                save = theme::primary(ui, "Zapisz").on_hover_text("Ctrl+S").clicked();
            }
            if !doc.deleted {
                fx::segmented(ui, &mut doc.show_diff, &[(false, "Plik".into()), (true, "Co się zmieniło".into())]);
            }
            let (added, removed) = doc.counts();
            if added + removed > 0 {
                ui.label(RichText::new(format!("+{added} dodane")).color(theme::ADDED));
                ui.label(RichText::new(format!("−{removed} usunięte")).color(theme::REMOVED));
                if doc.show_diff && fx::button(ui, "Następna zmiana").clicked() {
                    let hunks = doc.hunks();
                    let id = ui.scope_id().with(("hunk", &doc.path));
                    let next = ui.data_mut(|d| {
                        let n = d.get_temp_mut_or_default::<usize>(id);
                        *n += 1;
                        *n
                    });
                    doc.diff_jump = hunks.get(next % hunks.len().max(1)).copied();
                }
            }
            if changed && fx::button(ui, "Zatwierdź").on_hover_text("Zostaw zmiany i przestań je podświetlać").clicked() {
                accept = true;
            }
            if can_revert {
                let label = if confirm { "Na pewno cofnąć?" } else { "Cofnij zmiany" };
                if fx::button(ui, RichText::new(label).color(theme::REMOVED)).clicked() {
                    if confirm {
                        revert = true;
                    } else {
                        self.confirm_revert = Some(path.clone());
                    }
                }
            }
            if has_terminal && fx::button(ui, "Wyślij do asystenta").on_hover_text("Dopisuje ścieżkę pliku do wiadomości").clicked() {
                send = true;
            }
            if doc.conflict {
                ui.colored_label(theme::CHANGED, "Plik zmienił się na dysku!");
                if fx::button(ui, "Wczytaj nową wersję").clicked()
                    && let Some(raw) = read_text(&path) {
                        *doc = Document::new(path.clone(), &raw, &doc.base, false);
                    }
            }
            if doc.deleted {
                ui.colored_label(theme::REMOVED, "Ten plik został usunięty.");
            }
        });
        if save || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.save();
        }
        if accept {
            self.project.accept(&path);
            let d = &mut self.docs[self.active];
            d.base = d.saved.clone();
            d.refresh_diff();
        }
        if revert {
            self.confirm_revert = None;
            self.revert(&path);
        }
        if send {
            let rel = path.strip_prefix(&self.project.root).unwrap_or(&path).to_string_lossy().into_owned();
            if let Some(t) = self.terminals.get_mut(self.active_term) {
                t.type_text(&format!("\"{rel}\" "));
            }
        }
    }

    /// Pliki i foldery przeciągnięte na okno trafiają do pola aktywnej rozmowy.
    fn drop_files(&mut self, ctx: &egui::Context) {
        let (hovering, dropped) = ctx.input(|i| {
            (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect::<Vec<_>>())
        });
        if hovering {
            let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::NULL.with("drop"));
            let painter = ctx.layer_painter(layer);
            let screen = ctx.content_rect();
            painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(170));
            painter.rect_stroke(
                screen.shrink(18.0),
                18.0,
                egui::Stroke::new(2.0, theme::accent()),
                egui::StrokeKind::Inside,
            );
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                "Upuść tutaj zdjęcia, pliki albo foldery",
                egui::FontId::proportional(24.0),
                theme::TEXT,
            );
        }
        if dropped.is_empty() {
            return;
        }
        let text = format!("Dodano do wiadomości: {}", dropped.len());
        self.show_plugins = false;
        self.overview = false;
        if self.home || self.terminals.is_empty() {
            attach::add(&mut self.attachments, dropped);
            self.focus_composer = true;
        } else if let Some(session) = self.terminals.get_mut(self.active_term)
            && let Body::Talk(talk) = &mut session.body
        {
            attach::add(&mut talk.attachments, dropped);
            session.focus();
        } else {
            return;
        }
        self.status = text;
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Koniec programu na żądanie; gdy coś trwa albo czeka na zapis, najpierw pytamy.
    fn quit(&mut self, ctx: &egui::Context) {
        if self.unfinished() {
            self.show_window(ctx);
            self.asking_to_quit = true;
        } else {
            self.quit_allowed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Ikonka przy zegarku i krzyżyk okna. Działa także wtedy, gdy okno jest schowane.
    fn window_life(&mut self, ctx: &egui::Context) {
        if tray::take_show() {
            self.show_window(ctx);
        }
        if tray::take_quit() {
            self.quit(ctx);
        }
        if !ctx.input(|i| i.viewport().close_requested()) || self.quit_allowed {
            return;
        }
        if self.settings.close_to_tray && tray::ready() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden = true;
            if !self.told_about_tray {
                self.told_about_tray = true;
                tray::notify(
                    "Larp Terminal działa w tle",
                    "Ikonka jest przy zegarku (pod strzałką). Kliknij, żeby wrócić; prawym przyciskiem zamkniesz.",
                );
            }
        } else if self.unfinished() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.asking_to_quit = true;
        }
    }

    /// Okienko „na pewno zamknąć?”.
    fn guard_quit(&mut self, ctx: &egui::Context) {
        if !self.asking_to_quit {
            return;
        }
        let (mut quit, mut stay) = (false, false);
        let modal = egui::Modal::new(egui::Id::NULL.with("quit")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new("Zamknąć Larp Terminal?").size(18.0).strong());
            ui.label("Masz niezapisane pliki albo asystent jeszcze pracuje.");
            ui.horizontal(|ui| {
                quit = fx::button(ui, "Zamknij mimo to").clicked();
                stay = theme::primary(ui, "Zostań").clicked();
            });
        });
        if stay || modal.should_close() {
            self.asking_to_quit = false;
        }
        if quit {
            self.quit_allowed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn check_finished(&mut self, ctx: &egui::Context) {
        let mut finished = Vec::new();
        let mut any = !self.terminals.is_empty();
        for t in &mut self.terminals {
            t.pump(ctx);
            if t.just_finished() && !t.title.starts_with("PowerShell") {
                finished.push(format!("{} skończył pracę.", t.title));
            }
        }
        for p in &mut self.parked {
            any |= !p.terminals.is_empty();
            for t in &mut p.terminals {
                t.pump(ctx);
                if t.just_finished() && !t.title.starts_with("PowerShell") {
                    finished.push(format!("{} skończył w projekcie {}.", t.title, name_of(&p.project.root)));
                    p.done = true;
                }
            }
        }
        if any {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let asking = self.terminals.iter().any(Session::asking)
            || self.parked.iter().any(|p| p.terminals.iter().any(Session::asking));
        // schowane albo przykryte okno: mówimy o tym przy zegarku
        let away = self.hidden || !ctx.input(|i| i.focused);
        if asking && !self.asked && self.settings.notify {
            self.status = "Asystent czeka na Twoją zgodę.".into();
            if away {
                tray::notify("Asystent czeka na zgodę", "Kliknij, żeby zdecydować.");
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
            }
        }
        self.asked = asking;
        let Some(message) = finished.pop() else { return };
        if self.settings.notify {
            self.status.clone_from(&message);
            if away {
                tray::notify("Gotowe", &message);
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
            }
        }
    }
}

const NOTES: &str = "# Notatki wspólne dla wszystkich AI\n\n\
Czytają je Claude Code, Codex i OpenCode. Po zakończeniu większej zmiany dopisz niżej,\n\
co zrobiłeś i co zostało, żeby następne AI mogło kontynuować.\n\n\
## O projekcie\n\n## Zrobione\n\n## Do zrobienia\n";

/// Paski zużycia limitów jednego narzędzia.
fn limits(ui: &mut egui::Ui, report: &Report, agent: &str) {
    let Some(list) = report.limits.get(agent) else {
        let why = if agent == "Antigravity" {
            "Limit pojawi się po zalogowaniu."
        } else if agent == "Claude Code" {
            "Limit pojawi się po pierwszej odpowiedzi Claude'a uruchomionego tutaj."
        } else {
            "Limit pojawi się po pierwszym użyciu."
        };
        ui.label(RichText::new(why).size(11.5).color(theme::MUTED));
        return;
    };
    for l in list {
        ui.horizontal(|ui| {
            let now = usage::now();
            let used = if l.resets != 0 && l.resets < now { 0.0 } else { l.used };
            ui.label(RichText::new(&l.label).size(11.5).color(theme::MUTED));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 6.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 3.0, theme::BORDER);
            let mut done = rect;
            done.set_width(rect.width() * (used / 100.0).clamp(0.0, 1.0));
            let color = if used >= 85.0 { theme::REMOVED } else if used >= 60.0 { theme::CHANGED } else { theme::ADDED };
            ui.painter().rect_filled(done, 3.0, color);
            let mut text = format!("{used:.0}% zużyte");
            if l.resets > now {
                let left = l.resets - now;
                let when = if left > 172_800 {
                    format!("{} dni", left / 86_400)
                } else if left > 3600 {
                    format!("{} godz. {} min", left / 3600, left % 3600 / 60)
                } else {
                    format!("{} min", left / 60)
                };
                text.push_str(&format!(" · odnowi się za {when}"));
            }
            ui.label(RichText::new(text).size(11.5));
        });
    }
}


impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG.to_normalized_gamma_f32()
    }

    /// Wszystko, co musi iść dalej, gdy okno jest schowane.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_disk_changes();
        self.check_finished(ctx);
        self.update_quit(ctx);
        self.window_life(ctx);
        past::pause(self.hidden);
        media::show(self.settings.show_media);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        tray::remove();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let opacity = if matches!(self.settings.background, Background::Lucid | Background::LiquidGlass) {
            ((1.0 - self.settings.see_through.clamp(0.0, 0.7)) * 255.0) as u8
        } else {
            255
        };
        // okno potrafi zgubić przezroczystość (np. po powiększeniu), więc pilnujemy jej co klatkę
        if opacity != 255 || self.opacity != 255 {
            win::set_opacity(frame, opacity);
            self.opacity = opacity;
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        self.shortcuts(&ctx);
        let screen = ctx.content_rect();
        let width = screen.width();
        let top = egui::Frame::new().fill(theme::top_fill()).inner_margin(egui::Margin::symmetric(12, 8));
        let bar = egui::Frame::new().fill(theme::panel_fill()).inner_margin(egui::Margin::symmetric(14, 5));
        let pane = |fill| {
            egui::Frame::new()
                .fill(fill)
                .stroke((1.0, theme::edge()))
                .corner_radius(14.0)
                .outer_margin(4.0)
                .inner_margin(12.0)
        };
        let mut side = pane(theme::panel_fill());
        let main = pane(theme::main_fill());
        // w czarnym motywie pasek boczny zlewa się z ramą okna, a kartą jest tylko środek
        if theme::solid() {
            side = side.stroke(egui::Stroke::NONE);
        }
        // tło pod panelami
        let kind = self.settings.background;
        let time = ctx.input(|i| i.time);
        let texture = self.image.as_ref().map(|i| &i.1);
        if self.settings.top_only && !matches!(kind, Background::Plain | Background::Lucid | Background::LiquidGlass) {
            ui.painter().rect_filled(screen, 0.0, theme::BG);
            let strip = egui::Rect::from_min_size(screen.min, egui::vec2(width, 48.0));
            background::paint(&ui.painter_at(strip), strip, &self.settings, kind, time, texture);
        } else {
            background::paint(&ui.painter_at(screen), screen, &self.settings, kind, time, texture);
        }
        // animacja: płynnie w aktywnym oknie, oszczędnie w tle
        let (minimized, focused) = ctx.input(|i| (i.viewport().minimized.unwrap_or(false), i.focused));
        if background::animated(kind) && !minimized {
            ctx.request_repaint_after(Duration::from_millis(if focused { 50 } else { 250 }));
        }

        let strip = egui::Panel::top("top").frame(top).show_separator_line(false).show(ui, |ui| self.top_bar(ui));
        theme::glass_slab(ui.painter(), strip.response.rect.shrink(3.0), 16.0);
        egui::Panel::bottom("media").frame(bar).show_separator_line(false).show(ui, |ui| self.bottom_bar(ui));

        if self.overview {
            egui::CentralPanel::default().frame(main).show(ui, |ui| self.overview_panel(ui));
        } else {
            if self.show_nav {
                let nav = egui::Panel::left("nav")
                    .frame(side)
                    .show_separator_line(false)
                    .resizable(true)
                    .default_size(250.0)
                    .size_range(190.0..=(width * 0.3).max(250.0))
                    .show(ui, |ui| self.nav_panel(ui));
                theme::glass_slab(ui.painter(), nav.response.rect.shrink(4.0), 20.0);
            }
            if self.show_side {
                // z otwartym plikiem panel jest szerszy niż z samym drzewem
                let (id, size) = if self.docs.is_empty() { ("side-tree", 300.0) } else { ("side-file", width * 0.46) };
                let files = egui::Panel::right(id)
                    .frame(side)
                    .show_separator_line(false)
                    .resizable(true)
                    .default_size(size)
                    .size_range(240.0..=(width * 0.65).max(size))
                    .show(ui, |ui| self.side_panel(ui));
                theme::glass_slab(ui.painter(), files.response.rect.shrink(4.0), 20.0);
            }
            let middle = egui::CentralPanel::default().frame(main).show(ui, |ui| {
                if self.build.open {
                    egui::Panel::bottom("build")
                        .frame(egui::Frame::new().inner_margin(4.0))
                        .resizable(true)
                        .default_size(260.0)
                        .size_range(140.0..=600.0)
                        .show(ui, |ui| self.build_panel(ui));
                }
                if self.show_plugins {
                    self.plugins_page(ui);
                } else if self.home || self.terminals.is_empty() {
                    self.home_view(ui);
                } else {
                    self.chat_view(ui);
                }
            });
            theme::glass_slab(ui.painter(), middle.response.rect.shrink(4.0), 20.0);
        }

        self.search_window(&ctx);
        self.settings_window(&ctx);
        self.usage_window(&ctx);
        self.new_project_window(&ctx);
        self.file_dialog_window(&ctx);
        self.drop_files(&ctx);
        self.chat_dialog_window(&ctx);
        self.update_window(&ctx);
        self.guard_quit(&ctx);
        window::resize_edges(&ctx);
        if self.project.huge {
            self.status = "To bardzo duży folder: wybierz konkretny projekt, żeby śledzić zmiany.".into();
        }
    }
}

fn main() -> eframe::Result {
    // starsze, jeszcze otwarte okna wołają nas tym trybem: nie otwieramy wtedy drugiego okna
    if std::env::args().nth(1).as_deref() == Some("--statusline") {
        return Ok(());
    }
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| load_recent().into_iter().next())
        .or_else(|| {
            let documents = PathBuf::from(std::env::var_os("USERPROFILE")?).join("Documents");
            documents.is_dir().then_some(documents)
        })
        .unwrap_or_else(|| PathBuf::from("."));
    // drugi klik w skrót pokazuje działający program zamiast otwierać kolejny
    if !tray::single() {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 850.0])
            .with_min_inner_size([900.0, 560.0])
            .with_decorations(false)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default(),
            )
            .with_maximized(true),
        ..Default::default()
    };
    eframe::run_native("Larp Terminal", options, Box::new(|cc| Ok(Box::new(App::new(cc, root)))))
}
