//! Układ IDE: pasek ikon, karty plików, ścieżka, pasek stanu i skróty klawiszowe.

use crate::editor::{self, code_view, diff_view, picture_view, preview_view, Document, Find, Look};
use crate::files::Action;
use crate::palette::{Command, Outcome, Palette};
use crate::session::Body;
use crate::sidebar::Side;
use crate::topbar::{draw, Icon};
use crate::{fx, media, name_of, read_text, theme, App};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Key, Layout, Modifiers, RichText, Sense, Stroke, Vec2,
};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum View {
    Source,
    Diff,
    Preview,
}

/// Jeden przycisk paska ikon: ikonka, podpis i ewentualna liczba.
fn rail_button(ui: &mut egui::Ui, icon: Icon, label: &str, on: bool, badge: usize, tip: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.15);
    let painter = ui.painter();
    let tile = rect.shrink2(Vec2::new(2.0, 2.0));
    let fill = if on { 24.0 } else { 14.0 * hover };
    painter.rect_filled(tile, 10.0, Color32::from_white_alpha(fill as u8));
    if on {
        let bar = egui::Rect::from_center_size(egui::pos2(rect.left() + 1.5, rect.center().y), Vec2::new(3.0, 24.0));
        painter.rect_filled(bar, 2.0, theme::accent());
    }
    let ink = if on || response.hovered() { theme::TEXT } else { theme::MUTED };
    draw(painter, icon, rect.center_top() + Vec2::new(0.0, 18.0), ink);
    painter.text(rect.center_bottom() - Vec2::new(0.0, 10.0), Align2::CENTER_CENTER, label, FontId::proportional(10.5), ink);
    if badge > 0 {
        let text = if badge > 99 { "99+".to_string() } else { badge.to_string() };
        let center = rect.center_top() + Vec2::new(13.0, 10.0);
        let galley = painter.layout_no_wrap(text, FontId::proportional(10.0), theme::on_accent());
        let pill = egui::Rect::from_center_size(center, Vec2::new((galley.size().x + 8.0).max(15.0), 15.0));
        painter.rect_filled(pill, 7.5, theme::accent());
        painter.galley(pill.center() - galley.size() / 2.0, galley, theme::on_accent());
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

fn hit(i: &mut egui::InputState, modifiers: Modifiers, key: Key) -> bool {
    // AltGr to Ctrl+Alt, a nim pisze się polskie litery
    if modifiers.command && i.modifiers.alt {
        return false;
    }
    i.consume_key(modifiers, key)
}

fn language(extension: &str) -> &str {
    match extension {
        "rs" => "Rust",
        "py" => "Python",
        "js" | "mjs" | "cjs" | "jsx" => "JavaScript",
        "ts" | "tsx" => "TypeScript",
        "json" => "JSON",
        "toml" => "TOML",
        "md" => "Markdown",
        "html" | "htm" => "HTML",
        "css" | "scss" => "CSS",
        "lua" | "luau" => "Lua",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "c" | "h" => "C",
        "cpp" | "hpp" => "C++",
        "cs" => "C#",
        "go" => "Go",
        "ps1" => "PowerShell",
        "sh" => "Shell",
        "yml" | "yaml" => "YAML",
        "xml" => "XML",
        "sql" => "SQL",
        "" => "Tekst",
        other => other,
    }
}

impl App {
    /// Pionowy pasek po lewej: co pokazuje panel obok i kilka stałych miejsc.
    pub fn rail(&mut self, ui: &mut egui::Ui) {
        let changes = {
            let state = self.project.git.state.lock().unwrap();
            if state.repo { state.files.len() } else { self.project.changed.len() }
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        let shown = |app: &App, side: Side| app.show_side && app.side == side && !app.overview;
        for (side, icon, label, tip) in [
            (Side::Files, Icon::Folder, "Pliki", "Pliki projektu"),
            (Side::Search, Icon::Search, "Szukaj", "Szukaj w plikach (Ctrl+Shift+F)"),
            (Side::Changes, Icon::Branch, "Zmiany", "Zmiany i Git"),
            (Side::Outline, Icon::List, "Spis", "Funkcje i nagłówki w pliku"),
            (Side::Tasks, Icon::Tasks, "Zadania", "Co zostało do zrobienia i który AI to robi"),
            (Side::Chats, Icon::Chat, "Czaty", "Rozmowy z AI"),
        ] {
            let badge = if side == Side::Changes { changes } else { 0 };
            let on = shown(self, side);
            if rail_button(ui, icon, label, on, badge, tip) {
                // drugi klik w to samo chowa panel
                if on {
                    self.show_side = false;
                } else {
                    self.open_side(side);
                }
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            if rail_button(ui, Icon::Gear, "Opcje", self.show_settings, 0, "Ustawienia") {
                self.show_settings = !self.show_settings;
            }
            if rail_button(ui, Icon::Chart, "Limity", self.show_usage, 0, "Konta, tokeny i limity") {
                self.show_usage = !self.show_usage;
            }
            if rail_button(ui, Icon::Hex, "Pluginy", self.show_plugins, 0, "Pluginy (MCP)") {
                self.show_plugins = !self.show_plugins;
                self.overview = false;
            }
            if rail_button(ui, Icon::Grid, "Naraz", self.overview, 0, "Wszystkie rozmowy naraz") {
                self.overview = !self.overview;
                self.show_plugins = false;
            }
        });
    }

    pub fn open_side(&mut self, side: Side) {
        self.side = side;
        self.show_side = true;
        self.overview = false;
        if side == Side::Search {
            self.search.focus = true;
        }
    }

    pub fn new_chat(&mut self) {
        self.home = true;
        self.overview = false;
        self.show_plugins = false;
        self.show_chat = true;
        self.focus_composer = true;
    }

    /// Czat obok kodu: mały nagłówek i to samo, co w środku okna bez otwartych plików.
    pub fn chat_pane(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.label(RichText::new("CZAT Z AI").size(11.5).strong().color(theme::MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if crate::topbar::icon_button(ui, Icon::Close, false, theme::MUTED, "Schowaj czat (Ctrl+J)").clicked() {
                    self.show_chat = false;
                }
                if crate::topbar::icon_button(ui, Icon::Wide, false, theme::MUTED, "Czat na całą szerokość").clicked() {
                    self.chat_wide = true;
                }
                if crate::topbar::icon_button(ui, Icon::Plus, false, theme::MUTED, "Nowa rozmowa").clicked() {
                    self.new_chat();
                }
            });
        });
        self.chat_body(ui);
    }

    pub fn chat_body(&mut self, ui: &mut egui::Ui) {
        if self.home || self.terminals.is_empty() {
            self.home_view(ui);
        } else {
            self.chat_view(ui);
        }
    }

    pub fn save_doc(&mut self, index: usize) -> bool {
        let Some(doc) = self.docs.get_mut(index) else { return false };
        if doc.deleted || doc.picture.is_some() {
            return false;
        }
        let full = doc.folds.unfold(&doc.text);
        let out = if doc.crlf { full.replace('\n', "\r\n") } else { full };
        match std::fs::write(&doc.path, out) {
            Ok(()) => {
                doc.saved = doc.text.clone();
                doc.conflict = false;
                doc.edited = None;
                self.status = format!("Zapisano {}", name_of(&doc.path));
                self.project.git.stale();
                true
            }
            Err(e) => {
                self.status = format!("Błąd zapisu: {e}");
                false
            }
        }
    }

    pub fn save_all(&mut self) {
        let mut count = 0;
        for i in 0..self.docs.len() {
            if self.docs[i].dirty() && self.save_doc(i) {
                count += 1;
            }
        }
        if count > 1 {
            self.status = format!("Zapisano pliki: {count}");
        }
    }

    /// Zapisuje sam po chwili bez pisania, jeśli tak ustawiono.
    pub fn autosave(&mut self, ctx: &egui::Context) {
        if !self.settings.autosave {
            return;
        }
        for i in 0..self.docs.len() {
            let doc = &self.docs[i];
            if !doc.dirty() || doc.conflict || doc.deleted {
                continue;
            }
            match doc.edited {
                Some(at) if at.elapsed() >= Duration::from_secs(1) => {
                    self.save_doc(i);
                }
                _ => ctx.request_repaint_after(Duration::from_millis(400)),
            }
        }
    }

    pub fn close_tab(&mut self, index: usize) {
        let Some(doc) = self.docs.get(index) else { return };
        if doc.dirty() {
            self.closing = Some(doc.path.clone());
            return;
        }
        self.drop_tab(index);
    }

    fn drop_tab(&mut self, index: usize) {
        self.docs.remove(index);
        if self.active > index {
            self.active -= 1;
        }
        self.active = self.active.min(self.docs.len().saturating_sub(1));
    }

    /// Zamyka wszystkie karty, które nie mają niezapisanych zmian, poza wskazaną.
    fn close_clean(&mut self, keep: Option<PathBuf>) {
        let current = keep.clone().or_else(|| self.docs.get(self.active).map(|d| d.path.clone()));
        self.docs.retain(|d| d.dirty() || keep.as_ref() == Some(&d.path));
        self.active = self.docs.iter().position(|d| Some(&d.path) == current.as_ref()).unwrap_or(0);
    }

    /// „Zapisać zmiany?” przy zamykaniu karty.
    pub fn close_window(&mut self, ctx: &egui::Context) {
        let Some(path) = self.closing.clone() else { return };
        let Some(index) = self.docs.iter().position(|d| d.path == path) else {
            self.closing = None;
            return;
        };
        let (mut save, mut discard, mut cancel) = (false, false, false);
        let modal = egui::Modal::new(egui::Id::NULL.with("close-tab")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(format!("Zapisać zmiany w „{}”?", name_of(&path))).size(17.0).strong());
            ui.colored_label(theme::MUTED, "Jeśli nie zapiszesz, to co wpisane przepadnie.");
            ui.horizontal(|ui| {
                save = theme::primary(ui, "Zapisz").clicked();
                discard = fx::button(ui, RichText::new("Nie zapisuj").color(theme::REMOVED)).clicked();
                cancel = fx::button(ui, "Anuluj").clicked();
            });
        });
        if save && self.save_doc(index) || discard {
            self.drop_tab(index);
            self.closing = None;
        } else if cancel || save || modal.should_close() {
            self.closing = None;
        }
    }

    /// Kod zaznaczony w edytorze (albo nazwa pliku) ląduje w polu czatu.
    /// Dopisuje tekst do pola aktywnej rozmowy i pokazuje czat.
    pub fn put_in_chat(&mut self, text: &str) {
        self.show_chat = true;
        self.overview = false;
        self.show_plugins = false;
        match self.terminals.get_mut(self.active_term) {
            Some(session) if !self.home => {
                session.type_text(text);
                if let Body::Term(_) = session.body {
                    session.focus();
                }
            }
            _ => {
                self.composer.push_str(text);
                self.focus_composer = true;
            }
        }
        self.status = "Dopisane do wiadomości, dopisz pytanie i wyślij.".into();
    }

    pub fn ask_ai(&mut self) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let rel = doc.path.strip_prefix(&self.project.root).unwrap_or(&doc.path).to_string_lossy().replace('\\', "/");
        let text = match doc.selected() {
            Some((code, first, last)) => {
                let extension = doc.extension();
                format!("W pliku `{rel}` (linie {}–{}):\n```{extension}\n{}\n```\n", first + 1, last + 1, code.trim_end())
            }
            None => format!("Plik `{rel}`: "),
        };
        self.put_in_chat(&text);
    }

    fn start_find(&mut self, replacing: bool) {
        let Some(doc) = self.docs.get_mut(self.active).filter(|_| !self.show_plugins && !self.overview && !self.chat_wide)
        else {
            self.open_side(Side::Search);
            return;
        };
        if doc.picture.is_some() || doc.deleted {
            return;
        }
        doc.show_diff = false;
        doc.preview = false;
        let selected = doc.selected().filter(|s| s.1 == s.2);
        let find = self.find.get_or_insert_with(Find::default);
        if let Some((text, ..)) = selected {
            find.query = text;
        }
        find.replacing |= replacing;
        find.focus = true;
        find.reveal = true;
    }

    pub fn open_palette(&mut self, prefix: &str) {
        self.palette = Some(Palette::new(prefix));
    }

    fn next_tab(&mut self, forward: bool) {
        let count = self.docs.len();
        if count > 1 {
            self.active = if forward { (self.active + 1) % count } else { (self.active + count - 1) % count };
        }
    }

    pub fn run_command(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::NewChat => self.new_chat(),
            Command::NewFile => self.file_action(ctx, Action::NewFile, self.project.root.clone()),
            Command::NewFolder => self.file_action(ctx, Action::NewFolder, self.project.root.clone()),
            Command::OpenFolder => self.pick_folder(ctx),
            Command::NewProject => {
                let parent = self.project.root.parent().unwrap_or(&self.project.root).to_path_buf();
                self.new_project = Some((String::new(), parent, true));
            }
            Command::Save => {
                self.save_doc(self.focused_doc(ctx));
            }
            Command::Fix => self.open_fix(),
            Command::Suggest => self.suggest(ctx),
            Command::Split => self.toggle_split(),
            Command::Minimap => {
                self.settings.minimap = !self.settings.minimap;
                self.settings.save();
            }
            Command::CheckProject => self.check_project(ctx),
            Command::Tasks => self.open_side(Side::Tasks),
            Command::SaveAll => self.save_all(),
            Command::CloseTab => self.close_tab(self.active),
            Command::CloseAll => self.close_clean(None),
            Command::Find => self.start_find(false),
            Command::Replace => self.start_find(true),
            Command::SearchFiles => self.open_side(Side::Search),
            Command::GoToLine => self.open_palette(":"),
            Command::GoToSymbol => self.open_palette("@"),
            Command::AskAi => self.ask_ai(),
            Command::ShowFiles => self.open_side(Side::Files),
            Command::ShowChanges => self.open_side(Side::Changes),
            Command::ShowOutline => self.open_side(Side::Outline),
            Command::ToggleSide => self.show_side = !self.show_side,
            Command::ToggleChat => {
                if self.chat_wide {
                    self.chat_wide = false;
                    self.show_chat = true;
                } else {
                    self.show_chat = !self.show_chat;
                }
            }
            Command::WideChat => {
                self.chat_wide = !self.chat_wide;
                self.show_plugins = false;
                self.overview = false;
            }
            Command::ToggleWrap => {
                self.settings.word_wrap = !self.settings.word_wrap;
                self.settings.save();
            }
            Command::ToggleAutosave => {
                self.settings.autosave = !self.settings.autosave;
                self.settings.save();
                self.status = if self.settings.autosave {
                    "Pliki będą zapisywać się same.".into()
                } else {
                    "Zapisujesz sam (Ctrl+S).".into()
                };
            }
            Command::BiggerText | Command::SmallerText => {
                let step = if command == Command::BiggerText { 1.0 } else { -1.0 };
                self.settings.font_size = (self.settings.font_size + step).clamp(9.0, 24.0);
                self.settings.save();
            }
            Command::Build => self.start_build(ctx, false),
            Command::Run => self.start_build(ctx, true),
            Command::Reveal => self.file_action(ctx, Action::Reveal, self.project.root.clone()),
            Command::Settings => self.show_settings = true,
            Command::Usage => self.show_usage = true,
            Command::Plugins => {
                self.show_plugins = true;
                self.overview = false;
            }
            Command::Overview => {
                self.overview = true;
                self.show_plugins = false;
            }
        }
    }

    /// Skróty zabieramy, zanim trafią do pól tekstowych.
    pub fn shortcuts(&mut self, ctx: &egui::Context) {
        const SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
        // z Shiftem najpierw, bo sam Ctrl też by je złapał
        let pairs = [
            (SHIFT, Key::P, None),
            (SHIFT, Key::F, Some(Command::SearchFiles)),
            (SHIFT, Key::O, Some(Command::GoToSymbol)),
            (SHIFT, Key::S, Some(Command::SaveAll)),
            (Modifiers::COMMAND, Key::F, Some(Command::Find)),
            (Modifiers::COMMAND, Key::H, Some(Command::Replace)),
            (Modifiers::COMMAND, Key::G, Some(Command::GoToLine)),
            (Modifiers::COMMAND, Key::S, Some(Command::Save)),
            (Modifiers::COMMAND, Key::W, Some(Command::CloseTab)),
            (Modifiers::COMMAND, Key::N, Some(Command::NewFile)),
            (Modifiers::COMMAND, Key::B, Some(Command::ToggleSide)),
            (Modifiers::COMMAND, Key::J, Some(Command::ToggleChat)),
            (Modifiers::COMMAND, Key::L, Some(Command::AskAi)),
            (Modifiers::ALT, Key::Z, Some(Command::ToggleWrap)),
            (Modifiers::COMMAND, Key::I, Some(Command::Fix)),
            (Modifiers::COMMAND, Key::Space, Some(Command::Suggest)),
            (Modifiers::COMMAND, Key::Backslash, Some(Command::Split)),
        ];
        let escape = self.find.is_some()
            && self.docs.get(self.active).is_some_and(|d| ctx.memory(|m| m.has_focus(editor::code_id(&d.path))));
        let (command, palette, files, tab, close_find) = ctx.input_mut(|i| {
            let mut command = None;
            let mut palette = false;
            for (modifiers, key, action) in pairs {
                if hit(i, modifiers, key) {
                    match action {
                        Some(action) => command = Some(action),
                        None => palette = true,
                    }
                }
            }
            let files = hit(i, Modifiers::COMMAND, Key::P) | hit(i, Modifiers::COMMAND, Key::K);
            let back = hit(i, SHIFT, Key::Tab);
            let forward = hit(i, Modifiers::COMMAND, Key::Tab);
            let tab = (back || forward).then_some(forward);
            let close_find = escape && i.consume_key(Modifiers::NONE, Key::Escape);
            (command, palette, files, tab, close_find)
        });
        if palette {
            self.open_palette(">");
        } else if files {
            self.open_palette("");
        }
        if let Some(forward) = tab {
            self.next_tab(forward);
        }
        if close_find {
            self.find = None;
        }
        if let Some(command) = command {
            self.run_command(ctx, command);
        }
    }

    pub fn palette_window(&mut self, ctx: &egui::Context) {
        let Some(palette) = &mut self.palette else { return };
        let symbols = self.docs.get(self.active).map_or(&[][..], |d| &d.symbols);
        match palette.ui(ctx, &self.project.root, symbols, &self.opened) {
            Outcome::Keep => {}
            Outcome::Close => self.palette = None,
            Outcome::Open(path) => {
                self.palette = None;
                self.open_file(&path);
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.focus = true;
                }
            }
            Outcome::Line(line) => {
                self.palette = None;
                if let Some(doc) = self.docs.get_mut(self.active)
                    && doc.picture.is_none()
                    && !doc.deleted
                {
                    self.chat_wide = false;
                    doc.go_to(line);
                }
            }
            Outcome::Run(command) => {
                self.palette = None;
                self.run_command(ctx, command);
            }
        }
    }

    pub fn editor_area(&mut self, ui: &mut egui::Ui) {
        if self.docs.is_empty() {
            return;
        }
        self.active = self.active.min(self.docs.len() - 1);
        self.tab_strip(ui);
        if self.docs.is_empty() {
            return;
        }
        self.crumbs(ui);
        self.change_bar(ui);
        ui.add_space(2.0);
        let look = Look { size: self.settings.font_size, wrap: self.settings.word_wrap, minimap: self.settings.minimap };
        self.problems_bar(ui);
        self.split_pane(ui, look);
        self.page_pane(ui);
        let Some(doc) = self.docs.get_mut(self.active) else { return };
        if doc.picture.is_some() {
            picture_view(ui, doc);
        } else if doc.show_diff || doc.deleted {
            diff_view(ui, doc, look);
        } else if doc.preview && doc.is_markdown() {
            preview_view(ui, doc);
        } else {
            let mut close = false;
            if let Some(find) = &mut self.find {
                close = editor::find_bar(ui, doc, find);
                ui.add_space(4.0);
            }
            if close {
                self.find = None;
                doc.focus = true;
            }
            let found = self.find.as_ref().map(|f| (f.matches.as_slice(), f.current));
            code_view(ui, doc, look, found);
            if std::mem::take(&mut doc.rejected) {
                self.status = "Tej zwiniętej linii nie da się zmieniać w środku (można ją usunąć w całości).".into();
            }
        }
    }

    /// Strona HTML na żywo po prawej stronie kodu.
    fn page_pane(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.docs.get(self.active) else { return };
        if !doc.preview || doc.show_diff || doc.deleted || !matches!(doc.extension().as_str(), "html" | "htm" | "svg") {
            return;
        }
        let path = doc.path.clone();
        let dirty = doc.dirty();
        let half = ui.available_width() / 2.0;
        egui::Panel::right("page")
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 8, ..Default::default() }))
            .resizable(true)
            .default_size(half)
            .size_range(240.0..=(half * 1.6).max(250.0))
            .show(ui, |ui| {
                let note = if dirty { "Podgląd pokazuje zapisaną wersję (Ctrl+S)." } else { "Podgląd na żywo" };
                ui.label(RichText::new(note).size(12.0).color(theme::MUTED));
                if let Some(error) = &self.preview.error {
                    ui.colored_label(theme::REMOVED, error);
                    return;
                }
                // margines, żeby uchwyt do zmiany szerokości nie chował się pod stroną
                // zajmujemy cały panel, inaczej zwęża się o ten margines w każdej klatce
                let (whole, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
                let area = whole.shrink2(Vec2::new(4.0, 2.0));
                ui.painter().rect_filled(area, 6.0, Color32::WHITE);
                self.extras.preview_at = Some((path.clone(), area));
            });
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let mut close = None;
        let mut close_others = None;
        let mut close_saved = false;
        let mut reveal = None;
        let mut beside = None;
        let current = self.docs[self.active].path.clone();
        let moved = self.tab_seen.as_ref() != Some(&current);
        self.tab_seen = Some(current);
        egui::ScrollArea::horizontal()
            .id_salt("file-tabs")
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for (i, doc) in self.docs.iter().enumerate() {
                        let name = name_of(&doc.path);
                        let (color, badge) = theme::file_style(&name);
                        let on = i == self.active;
                        let font = FontId::proportional(13.5);
                        let ink = if on { theme::TEXT } else { theme::MUTED };
                        let text = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), font, ink));
                        let width = text.size().x + 60.0;
                        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
                        if on && moved {
                            response.scroll_to_me(None);
                        }
                        let over = ui.rect_contains_pointer(rect);
                        let painter = ui.painter();
                        if on || over {
                            painter.rect_filled(rect, 8.0, if on { theme::HOVER } else { theme::SURFACE });
                        }
                        if on {
                            let line = egui::Rect::from_min_size(
                                rect.left_bottom() + Vec2::new(10.0, -2.0),
                                Vec2::new(rect.width() - 20.0, 2.0),
                            );
                            painter.rect_filled(line, 1.0, theme::accent());
                        }
                        theme::file_icon(painter, rect.left_center() + Vec2::new(15.0, 0.0), color, &badge);
                        painter.galley(egui::pos2(rect.left() + 28.0, rect.center().y - text.size().y / 2.0), text, ink);
                        let spot = egui::Rect::from_center_size(rect.right_center() - Vec2::new(14.0, 0.0), Vec2::splat(18.0));
                        let x = ui.interact(spot, response.id.with("x"), Sense::click());
                        let painter = ui.painter();
                        let c = spot.center();
                        if doc.dirty() && !x.hovered() {
                            painter.circle_filled(c, 4.0, theme::TEXT);
                        } else if on || over {
                            if x.hovered() {
                                painter.rect_filled(spot, 5.0, Color32::from_white_alpha(36));
                            }
                            let ink = Stroke::new(1.3, theme::MUTED);
                            painter.line_segment([c + Vec2::splat(-3.5), c + Vec2::splat(3.5)], ink);
                            painter.line_segment([c + Vec2::new(-3.5, 3.5), c + Vec2::new(3.5, -3.5)], ink);
                        }
                        if x.clicked() || response.middle_clicked() {
                            close = Some(i);
                        } else if response.clicked() {
                            self.active = i;
                        }
                        let path = doc.path.clone();
                        response.context_menu(|ui| {
                            ui.set_min_width(210.0);
                            if i != self.active && ui.button("Otwórz obok").clicked() {
                                beside = Some(path.clone());
                                ui.close();
                            }
                            if ui.button("Zamknij").clicked() {
                                close = Some(i);
                                ui.close();
                            }
                            if ui.button("Zamknij inne").clicked() {
                                close_others = Some(path.clone());
                                ui.close();
                            }
                            if ui.button("Zamknij wszystkie zapisane").clicked() {
                                close_saved = true;
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Kopiuj ścieżkę").clicked() {
                                ui.ctx().copy_text(path.to_string_lossy().into_owned());
                                ui.close();
                            }
                            if ui.button("Pokaż w Eksploratorze").clicked() {
                                reveal = Some(path.clone());
                                ui.close();
                            }
                        });
                    }
                });
            });
        if beside.is_some() {
            self.extras.split = beside;
        }
        if let Some(path) = reveal {
            self.file_action(ui.ctx(), Action::Reveal, path);
        }
        if let Some(path) = close_others {
            self.close_clean(Some(path));
        } else if close_saved {
            self.close_clean(None);
        } else if let Some(i) = close {
            self.close_tab(i);
        }
    }

    /// Ścieżka pliku z funkcją pod kursorem, a po prawej wybór widoku i przyciski.
    fn crumbs(&mut self, ui: &mut egui::Ui) {
        let root = self.project.root.clone();
        let mut folder = None;
        let mut symbols = false;
        let (mut save, mut ask, mut fix) = (false, false, false);
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let doc = &mut self.docs[self.active];
                ask = fx::button(ui, "Zapytaj AI")
                    .on_hover_text("Zaznaczony kod trafia do czatu (Ctrl+L)")
                    .clicked();
                if doc.picture.is_none() && !doc.deleted {
                    fix = fx::button(ui, "Popraw to")
                        .on_hover_text("AI proponuje zmiany, Ty przyjmujesz albo odrzucasz (Ctrl+I)")
                        .clicked();
                }
                if doc.dirty() {
                    save = theme::primary(ui, "Zapisz").on_hover_text("Ctrl+S").clicked();
                }
                if !doc.deleted && doc.picture.is_none() {
                    let mut view = match (doc.show_diff, doc.preview) {
                        (true, _) => View::Diff,
                        (_, true) => View::Preview,
                        _ => View::Source,
                    };
                    let mut options = vec![(View::Source, "Kod".into()), (View::Diff, "Zmiany".into())];
                    if doc.is_markdown() || matches!(doc.extension().as_str(), "html" | "htm" | "svg") {
                        options.push((View::Preview, "Podgląd".into()));
                    }
                    fx::segmented(ui, &mut view, &options);
                    // nic od otwarcia folderu, ale Git widzi zmianę: porównujemy z ostatnim commitem
                    if view == View::Diff
                        && !doc.show_diff
                        && doc.counts() == (0, 0)
                        && self.project.git.state.lock().unwrap().files.contains_key(&doc.path)
                    {
                        let head = crate::git::head_text(&root, &doc.path);
                        doc.set_base(&head);
                        doc.diff_jump = doc.hunks().first().copied();
                    }
                    doc.show_diff = view == View::Diff;
                    doc.preview = view == View::Preview;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let rel = doc.path.strip_prefix(&root).unwrap_or(&doc.path);
                    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
                    let small = |t: &str| RichText::new(t).size(12.5).color(theme::MUTED);
                    let mut walked = root.clone();
                    // przy głębokich ścieżkach zostają ostatnie foldery
                    let skip = parts.len().saturating_sub(4);
                    for (i, part) in parts.iter().enumerate() {
                        walked.push(part);
                        if i < skip {
                            continue;
                        }
                        if i > skip {
                            ui.label(small("›"));
                        }
                        if i + 1 == parts.len() {
                            let (color, _) = theme::file_style(part);
                            ui.add(egui::Label::new(RichText::new(part).size(12.5).color(color)).truncate());
                        } else {
                            let label = egui::Label::new(small(part)).sense(Sense::click());
                            if ui.add(label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                folder = Some(walked.clone());
                            }
                        }
                    }
                    if doc.is_code()
                        && let Some(symbol) = doc.symbols.iter().rev().find(|s| s.line <= doc.cursor.0)
                    {
                        ui.label(small("›"));
                        let label = egui::Label::new(small(&symbol.name)).truncate().sense(Sense::click());
                        if ui.add(label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            symbols = true;
                        }
                    }
                });
            });
        });
        if save {
            self.save_doc(self.active);
        }
        if ask {
            self.ask_ai();
        }
        if fix {
            self.open_fix();
        }
        if symbols {
            self.open_palette("@");
        }
        if let Some(folder) = folder {
            for parent in folder.ancestors().take_while(|p| *p != root) {
                self.expanded.insert(parent.to_path_buf());
            }
            self.open_side(Side::Files);
        }
    }

    /// Drugi wiersz tylko wtedy, gdy w pliku coś się zmieniło.
    fn change_bar(&mut self, ui: &mut egui::Ui) {
        let path = self.docs[self.active].path.clone();
        let changed = self.project.changed.contains(&path);
        let can_revert = changed && self.project.has_baseline(&path);
        let doc = &mut self.docs[self.active];
        let (added, removed) = doc.counts();
        if added + removed == 0 && !changed && !doc.conflict && !doc.deleted {
            return;
        }
        let (mut accept, mut revert) = (false, false);
        let confirm = self.confirm_revert.as_ref() == Some(&path);
        let mut ask = false;
        ui.horizontal_wrapped(|ui| {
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
                        ask = true;
                    }
                }
            }
            if doc.conflict {
                ui.colored_label(theme::CHANGED, "Plik zmienił się na dysku!");
                if fx::button(ui, "Wczytaj nową wersję").clicked()
                    && let Some(raw) = read_text(&path)
                {
                    let version = doc.version;
                    *doc = Document::new(path.clone(), &raw, &doc.folds.unfold(&doc.base), false);
                    doc.version = version + 1;
                }
            }
            if doc.deleted {
                ui.colored_label(theme::REMOVED, "Ten plik został usunięty.");
            }
        });
        if ask {
            self.confirm_revert = Some(path.clone());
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
    }

    /// Dolny pasek: Git, komunikaty, muzyka i informacje o pliku.
    pub fn status_bar(&mut self, ui: &mut egui::Ui) {
        let (repo, branch, changes) = {
            let state = self.project.git.state.lock().unwrap();
            (state.repo, state.branch.clone(), state.files.len())
        };
        let mut goto = false;
        let mut git = false;
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            let small = |t: String| RichText::new(t).size(12.0).color(theme::MUTED);
            let click = |ui: &mut egui::Ui, text: String, tip: &str| {
                ui.add(egui::Label::new(small(text)).selectable(false).sense(Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tip)
                    .clicked()
            };
            if repo {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(18.0, 20.0), Sense::click());
                draw(ui.painter(), Icon::Branch, rect.center(), theme::MUTED);
                git |= response.clicked();
                git |= click(ui, branch, "Gałąź w Gicie");
                if changes > 0 {
                    git |= click(ui, format!("●  {changes} niezapisanych"), "Pliki zmienione od ostatniego commita");
                }
                ui.add_space(10.0);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                if let Some(doc) = self.docs.get(self.active).filter(|_| !self.chat_wide) {
                    ui.label(small(language(&doc.extension()).to_string()));
                    if doc.picture.is_none() {
                        ui.label(small(if doc.crlf { "CRLF" } else { "LF" }.to_string()));
                        ui.label(small("UTF-8".to_string()));
                        let unit = crate::edit::indent_unit(&doc.text);
                        let indent = if unit == "\t" { "Tabulatory".to_string() } else { format!("Spacje: {}", unit.len()) };
                        ui.label(small(indent));
                        let (line, col) = doc.cursor;
                        goto = click(ui, format!("Wiersz {}, kol. {}", line + 1, col + 1), "Idź do linii (Ctrl+G)");
                    }
                }
                if self.settings.show_media {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let track = self.media.track.lock().unwrap().clone();
                    if let Some(t) = track {
                        ui.add_space(8.0);
                        if theme::media_button(ui, 2).on_hover_text("Następny").clicked() {
                            self.media.send(media::Command::Next);
                        }
                        if theme::media_button(ui, if t.playing { 0 } else { 1 }).on_hover_text("Graj / pauza").clicked() {
                            self.media.send(media::Command::Toggle);
                        }
                        if theme::media_button(ui, -1).on_hover_text("Poprzedni").clicked() {
                            self.media.send(media::Command::Previous);
                        }
                        ui.add_space(4.0);
                        let short: String = format!("{}  ·  {}", t.title, t.artist).chars().take(48).collect();
                        ui.label(small(short)).on_hover_text(format!("{} — {} ({})", t.title, t.artist, t.app));
                    }
                }
                ui.add_space(14.0);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(small(self.status.clone())).truncate());
                });
            });
        });
        if goto {
            self.open_palette(":");
        }
        if git {
            self.open_side(Side::Changes);
        }
    }

    /// Git pytamy rzadko, a częściej, gdy patrzymy na listę zmian.
    pub fn poll_git(&mut self, ctx: &egui::Context) {
        if self.project.huge {
            return;
        }
        let watching = self.show_side && self.side == Side::Changes;
        let every = Duration::from_secs(if watching { 4 } else { 15 });
        self.project.git.refresh(ctx, &self.project.root, every);
    }

    pub fn remember_opened(&mut self, path: &std::path::Path) {
        self.opened.retain(|p| p != path);
        self.opened.insert(0, path.to_path_buf());
        self.opened.truncate(30);
    }
}
