//! Jedno okienko do wszystkiego, jak w VS Code: pliki, ">" polecenia, "@" spis funkcji, ":" numer linii.

use crate::edit::{fuzzy, Symbol};
use crate::project::skipped;
use crate::theme;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, Align2, Color32, FontId, Key, Modifiers, Pos2, Sense, Vec2};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    NewChat,
    NewFile,
    NewFolder,
    OpenFolder,
    NewProject,
    Save,
    SaveAll,
    CloseTab,
    CloseAll,
    Find,
    Replace,
    SearchFiles,
    GoToLine,
    GoToSymbol,
    AskAi,
    ShowFiles,
    ShowChanges,
    ShowOutline,
    ToggleSide,
    ToggleChat,
    WideChat,
    ToggleWrap,
    ToggleAutosave,
    BiggerText,
    SmallerText,
    Build,
    Run,
    Reveal,
    Settings,
    Usage,
    Plugins,
    Overview,
    Fix,
    Suggest,
    Split,
    Minimap,
    CheckProject,
    Tasks,
}

/// (polecenie, nazwa, skrót)
pub const COMMANDS: [(Command, &str, &str); 38] = [
    (Command::Fix, "Popraw to (AI)", "Ctrl+I"),
    (Command::Suggest, "Podpowiedz dalszy kod (AI)", "Ctrl+Spacja"),
    (Command::Split, "Dwa pliki obok siebie", "Ctrl+\\"),
    (Command::Minimap, "Schowaj lub pokaż minimapę", ""),
    (Command::CheckProject, "Sprawdź błędy w projekcie", ""),
    (Command::Tasks, "Lista zadań", ""),
    (Command::NewChat, "Nowa rozmowa", ""),
    (Command::AskAi, "Zapytaj AI o zaznaczony kod", "Ctrl+L"),
    (Command::NewFile, "Nowy plik", "Ctrl+N"),
    (Command::NewFolder, "Nowy folder", ""),
    (Command::OpenFolder, "Otwórz folder…", ""),
    (Command::NewProject, "Nowy projekt…", ""),
    (Command::Save, "Zapisz", "Ctrl+S"),
    (Command::SaveAll, "Zapisz wszystkie", "Ctrl+Shift+S"),
    (Command::CloseTab, "Zamknij kartę", "Ctrl+W"),
    (Command::CloseAll, "Zamknij wszystkie karty", ""),
    (Command::Find, "Znajdź w pliku", "Ctrl+F"),
    (Command::Replace, "Zamień w pliku", "Ctrl+H"),
    (Command::SearchFiles, "Szukaj we wszystkich plikach", "Ctrl+Shift+F"),
    (Command::GoToLine, "Idź do linii", "Ctrl+G"),
    (Command::GoToSymbol, "Idź do funkcji lub nagłówka", "Ctrl+Shift+O"),
    (Command::ShowFiles, "Pokaż pliki", ""),
    (Command::ShowChanges, "Pokaż zmiany (Git)", ""),
    (Command::ShowOutline, "Pokaż spis pliku", ""),
    (Command::ToggleSide, "Schowaj lub pokaż pasek boczny", "Ctrl+B"),
    (Command::ToggleChat, "Schowaj lub pokaż czat", "Ctrl+J"),
    (Command::WideChat, "Czat na całą szerokość", ""),
    (Command::ToggleWrap, "Zawijanie długich linii", "Alt+Z"),
    (Command::ToggleAutosave, "Automatyczne zapisywanie", ""),
    (Command::BiggerText, "Większy tekst kodu", ""),
    (Command::SmallerText, "Mniejszy tekst kodu", ""),
    (Command::Build, "Zbuduj projekt", ""),
    (Command::Run, "Uruchom projekt", ""),
    (Command::Reveal, "Pokaż projekt w Eksploratorze", ""),
    (Command::Settings, "Ustawienia", ""),
    (Command::Usage, "Konta i limity", ""),
    (Command::Plugins, "Pluginy", ""),
    (Command::Overview, "Wszystkie rozmowy naraz", ""),
];

pub enum Outcome {
    Keep,
    Close,
    Open(PathBuf),
    /// Numer linii od zera w otwartym pliku.
    Line(usize),
    Run(Command),
}

struct Entry {
    title: String,
    detail: String,
    outcome: Pick,
}

#[derive(Clone)]
enum Pick {
    File(PathBuf),
    Line(usize),
    Command(Command),
    Nothing,
}

pub struct Palette {
    query: String,
    /// Ścieżki względem projektu, zbierane przy pierwszym szukaniu pliku.
    files: Option<Vec<(String, PathBuf)>>,
    entries: Vec<Entry>,
    listed: Option<String>,
    selected: usize,
    opened: bool,
}

/// Wszystkie pliki projektu, bez tego, co pomija drzewo.
pub fn project_files(root: &Path) -> Vec<(String, PathBuf)> {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| !skipped(&e.file_name().to_string_lossy()))
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .take(8000)
        .map(|e| {
            let path = e.into_path();
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            (rel, path)
        })
        .collect()
}

impl Palette {
    pub fn new(prefix: &str) -> Self {
        Self { query: prefix.into(), files: None, entries: Vec::new(), listed: None, selected: 0, opened: false }
    }

    fn list(&mut self, root: &Path, symbols: &[Symbol], recent: &[PathBuf]) {
        if self.listed.as_ref() == Some(&self.query) {
            return;
        }
        self.listed = Some(self.query.clone());
        self.selected = 0;
        self.entries.clear();
        if let Some(rest) = self.query.strip_prefix('>') {
            let mut found: Vec<(i32, usize)> = COMMANDS
                .iter()
                .enumerate()
                .filter_map(|(i, c)| Some((fuzzy(rest, c.1)?, i)))
                .collect();
            if !rest.trim().is_empty() {
                found.sort_by_key(|(score, i)| (-score, *i));
            }
            self.entries = found
                .into_iter()
                .map(|(_, i)| {
                    let (command, name, keys) = COMMANDS[i];
                    Entry { title: name.into(), detail: keys.into(), outcome: Pick::Command(command) }
                })
                .collect();
        } else if let Some(rest) = self.query.strip_prefix(':') {
            let line = rest.trim().parse::<usize>().ok().filter(|n| *n > 0);
            self.entries.push(match line {
                Some(n) => Entry { title: format!("Idź do linii {n}"), detail: String::new(), outcome: Pick::Line(n - 1) },
                None => Entry { title: "Wpisz numer linii".into(), detail: String::new(), outcome: Pick::Nothing },
            });
        } else if let Some(rest) = self.query.strip_prefix('@') {
            self.entries = symbols
                .iter()
                .filter(|s| fuzzy(rest, &s.name).is_some())
                .take(200)
                .map(|s| Entry {
                    title: format!("{}{}", "    ".repeat(s.depth), s.name),
                    detail: format!("linia {}", s.line + 1),
                    outcome: Pick::Line(s.line),
                })
                .collect();
        } else {
            let files = self.files.get_or_insert_with(|| project_files(root));
            let query = self.query.trim();
            let mut found: Vec<(i32, usize)> = files
                .iter()
                .enumerate()
                .filter_map(|(i, f)| {
                    let score = fuzzy(query, &f.0)?;
                    // przy pustym polu na górze to, co było ostatnio otwarte
                    let opened = recent.iter().position(|p| p == &f.1).map_or(0, |n| 1000 - n as i32);
                    Some((if query.is_empty() { opened } else { score }, i))
                })
                .collect();
            found.sort_by_key(|(score, i)| (-score, *i));
            self.entries = found
                .into_iter()
                .take(60)
                .map(|(_, i)| {
                    let (rel, path) = &files[i];
                    let (folder, name) = rel.rsplit_once('/').unwrap_or(("", rel));
                    Entry { title: name.into(), detail: folder.into(), outcome: Pick::File(path.clone()) }
                })
                .collect();
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, root: &Path, symbols: &[Symbol], recent: &[PathBuf]) -> Outcome {
        let id = egui::Id::NULL.with("palette");
        let input = id.with("input");
        let mut outcome = Outcome::Keep;
        let (up, down, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        let area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, Vec2::new(0.0, 70.0));
        let modal = egui::Modal::new(id).area(area).show(ctx, |ui| {
            ui.set_width(620.0);
            if !self.opened {
                // kursor za przedrostkiem, nie przed nim
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), input).unwrap_or_default();
                let end = CCursor::new(self.query.chars().count());
                state.cursor.set_char_range(Some(CCursorRange::one(end)));
                state.store(ui.ctx(), input);
                self.opened = true;
            }
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id(input)
                    .hint_text("Nazwa pliku…   > polecenia   @ funkcje   : linia")
                    .font(FontId::proportional(15.0))
                    .desired_width(f32::INFINITY),
            );
            edit.request_focus();
            self.list(root, symbols, recent);
            let count = self.entries.len();
            if down && count > 0 {
                self.selected = (self.selected + 1) % count;
            }
            if up && count > 0 {
                self.selected = (self.selected + count - 1) % count;
            }
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, entry) in self.entries.iter().enumerate() {
                    let (rect, row) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                    if (up || down) && i == self.selected {
                        row.scroll_to_me(None);
                    }
                    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    if i == self.selected {
                        painter.rect_filled(rect, 7.0, theme::accent().gamma_multiply(0.35));
                    } else if row.hovered() {
                        painter.rect_filled(rect, 7.0, Color32::from_white_alpha(14));
                    }
                    let mut x = rect.left() + 10.0;
                    let mut color = theme::TEXT;
                    if let Pick::File(_) = entry.outcome {
                        let (ink, badge) = theme::file_style(&entry.title);
                        theme::file_icon(&painter, Pos2::new(x + 7.0, rect.center().y), ink, &badge);
                        x += 24.0;
                        color = ink;
                    }
                    let title = painter.text(
                        Pos2::new(x, rect.center().y),
                        Align2::LEFT_CENTER,
                        &entry.title,
                        FontId::proportional(14.0),
                        color,
                    );
                    let detail = if let Pick::File(_) = entry.outcome {
                        (Pos2::new(title.right() + 10.0, rect.center().y), Align2::LEFT_CENTER)
                    } else {
                        (Pos2::new(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER)
                    };
                    painter.text(detail.0, detail.1, &entry.detail, FontId::proportional(12.0), theme::MUTED);
                    if row.clicked() || (enter && i == self.selected) {
                        outcome = match entry.outcome.clone() {
                            Pick::File(path) => Outcome::Open(path),
                            Pick::Line(line) => Outcome::Line(line),
                            Pick::Command(command) => Outcome::Run(command),
                            Pick::Nothing => Outcome::Keep,
                        };
                    }
                }
                if self.entries.is_empty() {
                    ui.colored_label(theme::MUTED, "Nic nie znaleziono.");
                }
            });
        });
        if modal.should_close() && matches!(outcome, Outcome::Keep) {
            outcome = Outcome::Close;
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_switch_what_is_listed() {
        let root = Path::new(".");
        let mut p = Palette::new(">zapisz");
        p.list(root, &[], &[]);
        assert!(matches!(p.entries[0].outcome, Pick::Command(Command::Save)));
        let mut p = Palette::new(":12");
        p.list(root, &[], &[]);
        assert!(matches!(p.entries[0].outcome, Pick::Line(11)));
        let symbols = [Symbol { line: 4, depth: 0, name: "main".into(), kind: 'f' }];
        let mut p = Palette::new("@ma");
        p.list(root, &symbols, &[]);
        assert!(matches!(p.entries[0].outcome, Pick::Line(4)));
    }
}
