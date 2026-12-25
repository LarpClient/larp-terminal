//! Otwarte pliki: edytor z numerami linii i szukaniem, widok zmian i podglądy.

use crate::edit::{self, Edit, Symbol};
use crate::fold::Folds;
use crate::project::{diff, Diff, Kind};
use crate::theme;
use eframe::egui::text::{CCursor, CCursorRange, CharIndex};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Align2, Color32, FontId, Key, Modifiers, Rect, RichText, Sense, Stroke, Vec2};
use crate::highlight::highlight;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Zdjęcie otwarte w karcie zamiast tekstu.
pub enum Picture {
    Pending,
    /// (obraz, szerokość i wysokość oryginału, rozmiar pliku w bajtach)
    Ready(egui::TextureHandle, [u32; 2], u64),
    Failed(String),
}

pub struct Document {
    pub path: PathBuf,
    pub text: String,
    /// Treść na dysku, do wykrywania niezapisanych zmian.
    pub saved: String,
    /// Wersja sprzed zmian, z nią porównujemy.
    pub base: String,
    pub crlf: bool,
    pub diff: Diff,
    /// Linia, do której przewinąć edytor.
    pub jump: Option<usize>,
    /// Wiersz widoku zmian, do którego przewinąć.
    pub diff_jump: Option<usize>,
    pub show_diff: bool,
    /// Plik zmienił się na dysku, a w edytorze są niezapisane poprawki.
    pub conflict: bool,
    pub deleted: bool,
    /// Podgląd sformatowanego Markdowna zamiast źródła.
    pub preview: bool,
    pub picture: Option<Picture>,
    pub symbols: Vec<Symbol>,
    /// Zaznaczenie w polu tekstowym (od, do) w znakach.
    pub selection: (usize, usize),
    /// (linia, kolumna) kursora od zera.
    pub cursor: (usize, usize),
    caret: usize,
    /// Zaznaczenie do ustawienia w następnej klatce.
    pub select: Option<(usize, usize)>,
    /// Czy edytor ma dostać kursor.
    pub focus: bool,
    pub edited: Option<Instant>,
    /// Rośnie przy każdej zmianie treści.
    pub version: u64,
    /// Ostatnio pokolorowany tekst, żeby nie robić tego co klatkę.
    colored: Option<egui::text::LayoutJob>,
    /// Długie linie schowane przed edytorem; `text`, `saved` i `base` mają w ich miejscu znaczniki.
    pub folds: Folds,
    /// Ostatnia treść z całymi znacznikami.
    good: String,
    /// Właśnie cofnęliśmy zmianę w środku zwiniętej linii.
    pub rejected: bool,
    /// Błędy w tym pliku: (linia, czy błąd, komunikat).
    pub problems: Vec<(usize, bool, String)>,
    /// Podpowiedź AI do wstawienia Tabem.
    pub ghost: Option<Ghost>,
}

/// Szary tekst od AI: ważny, póki kursor i treść są te same.
pub struct Ghost {
    pub at: usize,
    pub version: u64,
    pub text: String,
}

impl Document {
    pub fn new(path: PathBuf, raw: &str, base: &str, deleted: bool) -> Self {
        let mut folds = Folds::default();
        let text = folds.fold(&raw.replace("\r\n", "\n"));
        let base = folds.fold(&base.replace("\r\n", "\n"));
        let mut doc = Self {
            good: if folds.is_empty() { String::new() } else { text.clone() },
            folds,
            rejected: false,
            problems: Vec::new(),
            ghost: None,
            saved: text.clone(),
            crlf: raw.contains("\r\n"),
            diff: diff(&base, &text),
            symbols: Vec::new(),
            path,
            text,
            base,
            jump: None,
            diff_jump: None,
            show_diff: false,
            conflict: false,
            deleted,
            preview: false,
            picture: None,
            selection: (0, 0),
            cursor: (0, 0),
            caret: 0,
            select: None,
            focus: false,
            edited: None,
            version: 0,
            colored: None,
        };
        doc.symbols = edit::symbols(&doc.text, &doc.extension());
        doc.jump = doc.diff.added.first().copied();
        doc.diff_jump = doc.hunks().first().copied();
        doc
    }

    pub fn picture(path: PathBuf) -> Self {
        let mut doc = Self::new(path, "", "", false);
        doc.picture = Some(Picture::Pending);
        doc
    }

    pub fn extension(&self) -> String {
        self.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
    }

    pub fn is_markdown(&self) -> bool {
        self.extension() == "md"
    }

    /// Czy w tej karcie da się pisać i szukać.
    pub fn is_code(&self) -> bool {
        self.picture.is_none() && !self.deleted && !self.show_diff && !self.preview
    }

    pub fn dirty(&self) -> bool {
        self.text != self.saved
    }

    pub fn refresh_diff(&mut self) {
        self.diff = diff(&self.base, &self.text);
        self.symbols = edit::symbols(&self.text, &self.extension());
        self.version += 1;
    }

    /// Nowa wersja do porównania, z tym samym zwijaniem co treść.
    pub fn set_base(&mut self, base: &str) {
        self.base = self.folds.fold(&base.replace("\r\n", "\n"));
        self.refresh_diff();
    }

    /// Treść zmieniona w edytorze.
    pub fn changed(&mut self) {
        if !self.folds.is_empty() {
            if !self.folds.intact(&self.text) {
                self.text.clone_from(&self.good);
                self.rejected = true;
                return;
            }
            self.good.clone_from(&self.text);
        }
        self.edited = Some(Instant::now());
        self.refresh_diff();
    }

    /// Kursor na początek linii, z przewinięciem do niej.
    pub fn go_to(&mut self, line: usize) {
        let at = edit::index_of(&self.text, line, 0);
        self.show_diff = false;
        self.preview = false;
        self.select = Some((at, at));
        self.jump = Some(line);
        self.focus = true;
    }

    /// Zaznaczony tekst i numery jego linii od zera.
    pub fn selected(&self) -> Option<(String, usize, usize)> {
        let (from, to) = self.selection;
        if from >= to {
            return None;
        }
        let text: String = self.text.chars().skip(from).take(to - from).collect();
        let (first, last) = edit::span(&self.text, from, to);
        Some((text, first, last))
    }

    pub fn counts(&self) -> (usize, usize) {
        counts(&self.diff)
    }

    /// Początki kolejnych bloków zmian w widoku zmian.
    pub fn hunks(&self) -> Vec<usize> {
        let l = &self.diff.lines;
        (0..l.len())
            .filter(|&i| l[i].0 != Kind::Same && (i == 0 || l[i - 1].0 == Kind::Same))
            .collect()
    }
}

pub fn counts(d: &Diff) -> (usize, usize) {
    let added = d.lines.iter().filter(|l| l.0 == Kind::Added).count();
    let removed = d.lines.iter().filter(|l| l.0 == Kind::Removed).count();
    (added, removed)
}

pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp"))
}

/// Szukanie i zamiana w otwartym pliku.
#[derive(Default)]
pub struct Find {
    pub query: String,
    pub replacement: String,
    pub replacing: bool,
    pub current: usize,
    /// Ustawić kursor w polu szukania.
    pub focus: bool,
    /// Przewinąć do bieżącego trafienia.
    pub reveal: bool,
    pub matches: Vec<(usize, usize)>,
    key: (PathBuf, String, u64),
}

impl Find {
    /// Liczy trafienia od nowa tylko po zmianie pliku albo szukanego słowa.
    fn update(&mut self, doc: &Document) {
        let key = (doc.path.clone(), self.query.clone(), doc.version);
        if key == self.key {
            return;
        }
        let new_query = key.1 != self.key.1 || key.0 != self.key.0;
        self.matches = edit::find_all(&doc.text, &self.query);
        self.key = key;
        if new_query {
            // pierwsze trafienie od miejsca, w którym stoi kursor
            self.current = self.matches.iter().position(|m| m.0 >= doc.selection.0).unwrap_or(0);
            self.reveal = true;
        }
        self.current = self.current.min(self.matches.len().saturating_sub(1));
    }

    fn step(&mut self, forward: bool) {
        let count = self.matches.len();
        if count == 0 {
            return;
        }
        self.current = if forward { (self.current + 1) % count } else { (self.current + count - 1) % count };
        self.reveal = true;
    }
}

/// Pasek nad kodem. Zwraca `true`, gdy trzeba go zamknąć.
pub fn find_bar(ui: &mut egui::Ui, doc: &mut Document, find: &mut Find) -> bool {
    find.update(doc);
    let id = egui::Id::NULL.with("find-query");
    let replace_id = egui::Id::NULL.with("find-replace");
    let mut close = false;
    let typing = ui.memory(|m| m.has_focus(id));
    let replacing_now = ui.memory(|m| m.has_focus(replace_id));
    let (mut next, mut previous, mut one, mut all) = (false, false, false, false);
    if typing || replacing_now {
        ui.input_mut(|i| {
            previous = i.consume_key(Modifiers::SHIFT, Key::Enter);
            let enter = i.consume_key(Modifiers::NONE, Key::Enter);
            next = typing && enter;
            one = replacing_now && enter;
            close = i.consume_key(Modifiers::NONE, Key::Escape);
        });
    }
    egui::Frame::new().fill(theme::SURFACE).stroke((1.0, theme::edge())).corner_radius(10.0).inner_margin(6.0).show(
        ui,
        |ui| {
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut find.query).id(id).hint_text("Znajdź w pliku…").desired_width(220.0),
                );
                if find.focus {
                    edit.request_focus();
                    find.focus = false;
                }
                let count = if find.query.is_empty() {
                    String::new()
                } else if find.matches.is_empty() {
                    "brak".into()
                } else {
                    format!("{} z {}", find.current + 1, find.matches.len())
                };
                ui.add_sized([70.0, 20.0], egui::Label::new(RichText::new(count).size(12.0).color(theme::MUTED)));
                previous |= ui.button("↑").on_hover_text("Poprzednie (Shift+Enter)").clicked();
                next |= ui.button("↓").on_hover_text("Następne (Enter)").clicked();
                if ui.selectable_label(find.replacing, "Zamień").clicked() {
                    find.replacing = !find.replacing;
                }
                close |= ui.button("×").on_hover_text("Zamknij (Esc)").clicked();
            });
            if find.replacing {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut find.replacement)
                            .id(replace_id)
                            .hint_text("Zamień na…")
                            .desired_width(220.0),
                    );
                    one |= ui.button("Zamień to").clicked();
                    all |= ui.button("Zamień wszystkie").clicked();
                });
            }
        },
    );
    find.update(doc);
    if next || previous {
        find.step(next);
    }
    if (one || all) && !find.matches.is_empty() {
        let ranges = if all { find.matches.clone() } else { vec![find.matches[find.current]] };
        doc.text = edit::replace(&doc.text, &ranges, &find.replacement);
        doc.changed();
        find.update(doc);
        find.reveal = true;
    }
    if find.reveal && let Some(&found) = find.matches.get(find.current) {
        doc.select = Some(found);
    }
    find.reveal = false;
    close
}

/// Ustawienia wyglądu kodu.
#[derive(Clone, Copy)]
pub struct Look {
    pub size: f32,
    pub wrap: bool,
    pub minimap: bool,
}

pub fn diff_view(ui: &mut egui::Ui, doc: &mut Document, look: Look) {
    if doc.counts() == (0, 0) {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            ui.colored_label(theme::MUTED, "Nic się w tym pliku nie zmieniło.")
        });
        return;
    }
    let font = FontId::monospace(look.size);
    let (ch, cw) = ui.fonts_mut(|f| (f.row_height(&font) + 2.0, f.glyph_width(&font, 'M')));
    ui.spacing_mut().item_spacing.y = 0.0;

    // długości bloków, żeby podpisać "usunięto 3 linie"
    let lines = &doc.diff.lines;
    let mut old_no = vec![0usize; lines.len()];
    let mut new_no = vec![0usize; lines.len()];
    let (mut o, mut n, mut longest) = (0, 0, 0);
    for (i, (kind, text)) in lines.iter().enumerate() {
        if *kind != Kind::Added {
            o += 1;
            old_no[i] = o;
        }
        if *kind != Kind::Removed {
            n += 1;
            new_no[i] = n;
        }
        longest = longest.max(text.len());
    }

    let mut area = egui::ScrollArea::both().id_salt(("diff", &doc.path)).auto_shrink([false, false]);
    if let Some(row) = doc.diff_jump.take() {
        area = area.vertical_scroll_offset((row as f32 * ch - 4.0 * ch).max(0.0));
    }
    area.show_rows(ui, ch, lines.len(), |ui, range| {
        let width = (110.0 + longest as f32 * cw + 190.0).max(ui.available_width());
        for i in range {
            let (kind, text) = &lines[i];
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ch), Sense::hover());
            let painter = ui.painter();
            let (sign, color, fill) = match kind {
                Kind::Same => (" ", theme::MUTED, None),
                Kind::Added => ("+", theme::ADDED, Some(Color32::from_rgb(30, 52, 34))),
                Kind::Removed => ("−", theme::REMOVED, Some(Color32::from_rgb(58, 30, 33))),
            };
            if let Some(fill) = fill {
                painter.rect_filled(rect, 0.0, fill);
                painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, ch)), 0.0, color);
            }
            let y = rect.center().y;
            for (x, number) in [(36.0, old_no[i]), (74.0, new_no[i])] {
                if number > 0 {
                    painter.text(
                        egui::pos2(rect.left() + x, y),
                        Align2::RIGHT_CENTER,
                        number.to_string(),
                        font.clone(),
                        theme::MUTED,
                    );
                }
            }
            painter.text(egui::pos2(rect.left() + 86.0, y), Align2::LEFT_CENTER, sign, font.clone(), color);
            painter.text(
                egui::pos2(rect.left() + 104.0, y),
                Align2::LEFT_CENTER,
                text,
                font.clone(),
                if *kind == Kind::Same { theme::MUTED } else { theme::TEXT },
            );
            if *kind != Kind::Same && (i == 0 || lines[i - 1].0 != *kind) {
                let len = lines[i..].iter().take_while(|l| l.0 == *kind).count();
                let word = if *kind == Kind::Added { "DODANE" } else { "USUNIĘTE" };
                let right = ui.clip_rect().right().min(rect.right());
                let label = painter.layout_no_wrap(format!("{word}  {len}"), FontId::proportional(11.0), color);
                let tag = Rect::from_min_size(
                    egui::pos2(right - label.size().x - 18.0, rect.top() + 1.0),
                    Vec2::new(label.size().x + 12.0, ch - 2.0),
                );
                painter.rect(tag, 4.0, theme::BG, Stroke::new(1.0, color), egui::StrokeKind::Inside);
                painter.galley(tag.center() - label.size() / 2.0, label, color);
            }
        }
    });
}

fn apply(ctx: &egui::Context, id: egui::Id, mut state: TextEditState, doc: &mut Document, edit: Edit) {
    // osobny punkt cofania, żeby Ctrl+Z wracał dokładnie sprzed tej operacji
    if let Some(range) = state.cursor.char_range() {
        let mut undo = state.undoer();
        undo.add_undo(&(range, doc.text.clone()));
        state.set_undoer(undo);
    }
    doc.text = edit.text;
    doc.selection = (edit.from, edit.to);
    let range = CCursorRange::two(CCursor::new(edit.from), CCursor::new(edit.to));
    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
    doc.changed();
}

/// Klawisze edytora obsługiwane przed polem tekstowym, żeby nie dostało ich dwa razy.
fn keys(ui: &mut egui::Ui, id: egui::Id, doc: &mut Document) {
    let Some(state) = TextEditState::load(ui.ctx(), id) else { return };
    let Some(range) = state.cursor.char_range() else { return };
    let chars = range.as_sorted_char_range();
    let (from, to) = (chars.start.0, chars.end.0);
    let extension = doc.extension();
    // podpowiedź: Tab przyjmuje, Esc odrzuca
    if let Some(ghost) = doc.ghost.take_if(|g| g.version == doc.version && g.at == from && from == to) {
        let (accept, dismiss) = ui.input_mut(|i| {
            (i.consume_key(Modifiers::NONE, Key::Tab), i.consume_key(Modifiers::NONE, Key::Escape))
        });
        if accept {
            let edit = Edit {
                text: edit::replace(&doc.text, &[(from, from)], &ghost.text),
                from: from + ghost.text.chars().count(),
                to: from + ghost.text.chars().count(),
            };
            apply(ui.ctx(), id, state, doc, edit);
            return;
        }
        if !dismiss {
            doc.ghost = Some(ghost);
        }
    }
    let edit = ui.input_mut(|i| {
        // AltGr to Ctrl+Alt: polskie literki nie mogą odpalać skrótów
        let command = !i.modifiers.alt;
        if command && i.consume_key(Modifiers::COMMAND, Key::Slash) {
            edit::comment_mark(&extension).map(|mark| edit::toggle_comment(&doc.text, from, to, mark))
        } else if command && i.consume_key(Modifiers::COMMAND, Key::D) {
            Some(edit::duplicate(&doc.text, from, to))
        } else if i.consume_key(Modifiers::ALT, Key::ArrowUp) {
            edit::move_lines(&doc.text, from, to, true)
        } else if i.consume_key(Modifiers::ALT, Key::ArrowDown) {
            edit::move_lines(&doc.text, from, to, false)
        } else if i.consume_key(Modifiers::SHIFT, Key::Tab) {
            Some(edit::tab(&doc.text, from, to, true))
        } else if i.consume_key(Modifiers::NONE, Key::Tab) {
            Some(edit::tab(&doc.text, from, to, false))
        } else if i.consume_key(Modifiers::NONE, Key::Enter) {
            Some(edit::newline(&doc.text, from, to, extension == "py"))
        } else {
            None
        }
    });
    if let Some(edit) = edit {
        apply(ui.ctx(), id, state, doc, edit);
    }
}

pub fn code_id(path: &Path) -> egui::Id {
    egui::Id::NULL.with(("code-edit", path))
}

/// `find` to trafienia do podświetlenia i numer bieżącego.
pub fn code_view(ui: &mut egui::Ui, doc: &mut Document, look: Look, find: Option<(&[(usize, usize)], usize)>) {
    let font = FontId::monospace(look.size);
    let language = doc.extension();
    let id = code_id(&doc.path);
    if ui.memory(|m| m.has_focus(id)) {
        keys(ui, id, doc);
    }
    let mut reveal = None;
    if let Some((from, to)) = doc.select.take() {
        let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        state.store(ui.ctx(), id);
        doc.selection = (from, to);
        reveal = Some(from);
    }
    if std::mem::take(&mut doc.focus) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let jump = doc.jump.take().filter(|_| reveal.is_none());
    let mut colored = doc.colored.take();
    let mut edited = false;
    let mut range = None;
    // minimapa dostaje pasek po prawej, żeby nic na nic nie nachodziło
    let whole = ui.available_rect_before_wrap();
    let map = (look.minimap && whole.width() > 420.0)
        .then(|| Rect::from_min_max(egui::pos2(whole.right() - 84.0, whole.top()), whole.max));
    let code = map.map_or(whole, |m| Rect::from_min_max(whole.min, egui::pos2(m.left() - 8.0, whole.bottom())));
    let mut inner = ui.new_child(egui::UiBuilder::new().id_salt(("code-space", &doc.path)).max_rect(code));
    inner.set_clip_rect(code.intersect(ui.clip_rect()));
    let area = if look.wrap { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
    let scrolled = area.id_salt(("code", &doc.path)).auto_shrink([false, false]).show(&mut inner, |ui| {
        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
            let fresh = colored.as_ref().is_some_and(|job| {
                job.text == text.as_str() && job.sections.first().is_none_or(|s| s.format.font_id.size == look.size)
            });
            if !fresh {
                colored = Some(highlight(text.as_str(), &language, look.size));
            }
            let mut job = colored.clone().unwrap_or_default();
            job.wrap.max_width = if look.wrap { wrap } else { f32::INFINITY };
            ui.fonts_mut(|f| f.layout_job(job))
        };
        ui.horizontal_top(|ui| {
            let digit = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
            let count = doc.text.bytes().filter(|&b| b == b'\n').count() + 1;
            let gutter = count.to_string().len().max(3) as f32 * digit + 22.0;
            let gutter_left = ui.cursor().left();
            ui.add_space(gutter);
            let out = egui::TextEdit::multiline(&mut doc.text)
                .id(id)
                .code_editor()
                .frame(egui::Frame::NONE)
                .desired_width(if look.wrap { ui.available_width() } else { f32::INFINITY })
                .layouter(&mut layouter)
                .show(ui);
            edited = out.response.changed();
            range = out.cursor_range;

            if let Some(index) = reveal {
                let at = out.galley.pos_from_cursor(CCursor::new(index)).translate(out.galley_pos.to_vec2());
                ui.scroll_to_rect(at.expand2(Vec2::new(60.0, 0.0)), Some(egui::Align::Center));
            }
            // numery linii, zmienione linie, linia z kursorem i trafienia szukania
            let painter = ui.painter();
            let clip = ui.clip_rect();
            let focused = out.response.has_focus();
            let (mut line, mut offset, mut fresh) = (0usize, 0usize, true);
            for row in &out.galley.rows {
                let top = out.galley_pos.y + row.pos.y;
                let height = row.row.size.y;
                let chars = row.row.glyphs.len();
                if jump == Some(line) && fresh {
                    let target = Rect::from_x_y_ranges(clip.x_range(), top..=top + height);
                    ui.scroll_to_rect(target, Some(egui::Align::Center));
                }
                if top + height >= clip.top() && top <= clip.bottom() {
                    let whole = Rect::from_x_y_ranges(gutter_left..=clip.right(), top..=top + height);
                    let changed = doc.diff.added.contains(&line);
                    if changed {
                        painter.rect_filled(whole, 0.0, Color32::from_rgba_unmultiplied(110, 190, 90, 34));
                        let bar = Rect::from_min_size(whole.min, Vec2::new(3.0, height));
                        painter.rect_filled(bar, 0.0, theme::ADDED);
                    }
                    let problem = doc.problems.iter().find(|p| p.0 == line);
                    if let Some((_, error, message)) = problem {
                        let color = if *error { theme::REMOVED } else { theme::CHANGED };
                        // falka pod tekstem i kropka przy numerze
                        let x = out.galley_pos.x + row.pos.x;
                        let start = x + row.row.x_offset(CharIndex(row.row.glyphs.iter().take_while(|g| g.chr.is_whitespace()).count()));
                        let end = (x + row.row.size.x).min(clip.right()).max(start + 24.0);
                        let mut wave = Vec::new();
                        let mut at = start;
                        while at <= end {
                            wave.push(egui::pos2(at, top + height - 1.0 - if wave.len() % 2 == 0 { 0.0 } else { 2.5 }));
                            at += 3.0;
                        }
                        painter.add(egui::Shape::line(wave, Stroke::new(1.0, color)));
                        painter.circle_filled(egui::pos2(gutter_left + 8.0, top + height / 2.0), 3.5, color);
                        let spot = Rect::from_min_size(egui::pos2(gutter_left, top), Vec2::new(gutter, height));
                        ui.interact(spot, id.with(("problem", line)), Sense::hover()).on_hover_text(message.as_str());
                    }
                    let here = focused && line == doc.cursor.0;
                    if here {
                        painter.rect_filled(whole, 0.0, Color32::from_white_alpha(9));
                    }
                    if let Some((matches, current)) = find {
                        let first = matches.partition_point(|m| m.1 <= offset);
                        for (n, &(from, to)) in matches.iter().enumerate().skip(first) {
                            if from >= offset + chars {
                                break;
                            }
                            let left = row.row.x_offset(CharIndex(from.saturating_sub(offset)));
                            let right = row.row.x_offset(CharIndex((to - offset).min(chars)));
                            let x = out.galley_pos.x + row.pos.x;
                            let spot = Rect::from_x_y_ranges(x + left..=x + right, top..=top + height);
                            let strength = if n == current { 90 } else { 40 };
                            painter.rect_filled(spot, 3.0, Color32::from_rgba_unmultiplied(232, 180, 90, strength));
                        }
                    }
                    if fresh {
                        let ink = if changed {
                            theme::ADDED
                        } else if here {
                            theme::TEXT
                        } else {
                            Color32::from_rgb(110, 112, 126)
                        };
                        painter.text(
                            egui::pos2(gutter_left + gutter - 10.0, top),
                            Align2::RIGHT_TOP,
                            (line + 1).to_string(),
                            font.clone(),
                            ink,
                        );
                    }
                }
                if let Some(ghost) = &doc.ghost
                    && ghost.version == doc.version
                    && ghost.at >= offset
                    && ghost.at <= offset + chars
                {
                    let x = out.galley_pos.x + row.pos.x + row.row.x_offset(CharIndex(ghost.at - offset));
                    let grey = Color32::from_rgb(130, 132, 148);
                    let text: String = ghost.text.lines().take(14).collect::<Vec<_>>().join("\n");
                    let shown = painter.layout_no_wrap(text, font.clone(), grey);
                    let back = Rect::from_min_size(egui::pos2(x, top), shown.size()).expand2(Vec2::new(2.0, 0.0));
                    painter.rect_filled(back, 4.0, theme::SURFACE);
                    painter.galley(egui::pos2(x, top), shown, grey);
                    let hint = egui::pos2(back.right() + 8.0, top + height / 2.0);
                    painter.text(hint, Align2::LEFT_CENTER, "Tab ✓   Esc ✗", FontId::proportional(11.0), theme::accent());
                }
                offset += chars + usize::from(row.ends_with_newline);
                fresh = row.ends_with_newline;
                line += usize::from(row.ends_with_newline);
            }
        });
    });
    doc.colored = colored;
    if let Some(map) = map {
        let view = (scrolled.state.clamped_offset().y, scrolled.inner_rect.height(), scrolled.content_size.y);
        minimap(ui, doc, map, view);
    }
    ui.advance_cursor_after_rect(whole);
    if let Some(range) = range {
        let sorted = range.as_sorted_char_range();
        doc.selection = (sorted.start.0, sorted.end.0);
        let caret = range.primary.index.0;
        if caret != doc.caret || edited {
            doc.caret = caret;
            doc.cursor = edit::line_col(&doc.text, caret);
        }
    }
    if edited {
        doc.changed();
    }
}

/// Cały plik w pomniejszeniu; klik albo przeciągnięcie przewija. `view` to (przesunięcie, widoczne, całość).
fn minimap(ui: &mut egui::Ui, doc: &mut Document, area: Rect, view: (f32, f32, f32)) {
    let response = ui.interact(area, code_id(&doc.path).with("minimap"), Sense::click_and_drag());
    let painter = ui.painter().with_clip_rect(area);
    painter.rect_filled(area, 6.0, Color32::from_white_alpha(5));
    let lines = doc.text.bytes().filter(|&b| b == b'\n').count() + 1;
    let step = (area.height() / lines as f32).min(3.0);
    let thick = (step * 0.7).clamp(1.0, 2.0);
    let mut drawn = f32::MIN;
    for (i, line) in doc.text.lines().enumerate() {
        let y = area.top() + i as f32 * step;
        let marked = doc.problems.iter().find(|p| p.0 == i);
        let changed = doc.diff.added.contains(&i);
        // w dużym pliku na jeden rząd pikseli przypada wiele linii
        if y - drawn < thick && marked.is_none() && !changed {
            continue;
        }
        drawn = y;
        let indent = line.len() - line.trim_start().len();
        let length = line.trim().len();
        let left = area.left() + 4.0 + (indent as f32 * 0.7).min(30.0);
        let width = (length as f32 * 0.7).min(area.right() - left - 2.0);
        let color = match marked {
            Some((_, true, _)) => theme::REMOVED,
            Some(_) => theme::CHANGED,
            None if changed => theme::ADDED,
            None => Color32::from_white_alpha(50),
        };
        if length > 0 {
            painter.rect_filled(Rect::from_min_size(egui::pos2(left, y), Vec2::new(width.max(1.0), thick)), 0.0, color);
        }
    }
    let (offset, visible, content) = view;
    let height = lines as f32 * step;
    if content > visible {
        let top = area.top() + offset / content * height;
        let window = Rect::from_min_size(egui::pos2(area.left(), top), Vec2::new(area.width(), (visible / content * height).max(12.0)));
        painter.rect_filled(window, 4.0, Color32::from_white_alpha(22));
    }
    if (response.clicked() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        doc.jump = Some((((pointer.y - area.top()) / step).max(0.0) as usize).min(lines - 1));
        ui.ctx().request_repaint();
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
}

fn load_picture(ctx: &egui::Context, path: &Path) -> Picture {
    let bytes = match std::fs::metadata(path) {
        Ok(m) if m.len() <= 30 * 1024 * 1024 => m.len(),
        Ok(_) => return Picture::Failed("Zdjęcie jest za duże na podgląd.".into()),
        Err(e) => return Picture::Failed(e.to_string()),
    };
    let decoded = std::fs::read(path).map_err(|e| e.to_string()).and_then(|data| {
        image::load_from_memory(&data).map_err(|e| e.to_string())
    });
    match decoded {
        Ok(img) => {
            let size = [img.width(), img.height()];
            // karta graficzna nie przyjmie dowolnie dużych tekstur
            let limit = ctx.input(|i| i.max_texture_side).min(4096) as u32;
            let img = if size[0] > limit || size[1] > limit { img.thumbnail(limit, limit) } else { img };
            let rgba = img.to_rgba8();
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            );
            let texture = ctx.load_texture(path.to_string_lossy(), pixels, egui::TextureOptions::LINEAR);
            Picture::Ready(texture, size, bytes)
        }
        Err(e) => Picture::Failed(format!("Nie umiem wyświetlić tego zdjęcia: {e}")),
    }
}

pub fn picture_view(ui: &mut egui::Ui, doc: &mut Document) {
    if matches!(doc.picture, Some(Picture::Pending)) {
        doc.picture = Some(load_picture(ui.ctx(), &doc.path));
    }
    match &doc.picture {
        Some(Picture::Ready(texture, size, bytes)) => {
            let info = format!("{} × {} px   ·   {} KB", size[0], size[1], bytes.div_ceil(1024));
            ui.label(RichText::new(info).size(12.0).color(theme::MUTED));
            let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            let real = Vec2::new(size[0] as f32, size[1] as f32);
            let scale = (area.width() / real.x).min(area.height() / real.y).min(1.0);
            let spot = Rect::from_center_size(area.center(), real * scale);
            ui.painter().rect_filled(spot, 6.0, Color32::from_white_alpha(14));
            let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            ui.painter().image(texture.id(), spot, uv, Color32::WHITE);
        }
        Some(Picture::Failed(why)) => {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.colored_label(theme::MUTED, why));
        }
        _ => {}
    }
}

pub fn preview_view(ui: &mut egui::Ui, doc: &Document) {
    egui::ScrollArea::vertical().id_salt(("preview", &doc.path)).auto_shrink([false, false]).show(ui, |ui| {
        let width = (ui.available_width() - 40.0).min(820.0);
        ui.horizontal_top(|ui| {
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                crate::talk_view::markdown(ui, &doc.text);
            });
        });
    });
}
