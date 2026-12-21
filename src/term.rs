//! Prawdziwy terminal: ConPTY + parser VT100 + rysowanie w egui.

use eframe::egui::{self, Color32, Event, FontId, Key, Pos2, Rect, Sense, Vec2};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BG: Color32 = crate::theme::BG;
const FG: Color32 = crate::theme::TEXT;

/// Odpowiedzi na zapytania programu (bez tego ConPTY czeka na pozycję kursora).
#[derive(Default)]
struct Replies(Vec<u8>);

impl vt100::Callbacks for Replies {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        _i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (i1, c, first) {
            (None, 'n', 6) => {
                let (r, col) = screen.cursor_position();
                let _ = write!(self.0, "\x1b[{};{}R", r + 1, col + 1);
            }
            (None, 'n', 5) => self.0.extend_from_slice(b"\x1b[0n"),
            (None, 'c', 0) => self.0.extend_from_slice(b"\x1b[?1;2c"),
            _ => {}
        }
    }
}

type Parser = vt100::Parser<Replies>;

pub struct Terminal {
    pub title: String,
    /// Nazwa asystenta i pierwsze polecenie (do listy rozmów).
    pub agent: String,
    pub topic: Option<String>,
    /// Polecenie do wpisania, gdy program będzie gotowy.
    pub pending: Option<String>,
    started: Instant,
    parser: Arc<Mutex<Parser>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    size: (u16, u16),
    selection: Option<((u16, u16), (u16, u16))>,
    scroll_rest: f32,
    pub focus_next: bool,
    /// Początek i koniec ostatniej serii danych z programu.
    activity: Arc<Mutex<Option<(Instant, Instant)>>>,
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap()
}

impl Terminal {
    pub fn spawn(
        ctx: &egui::Context,
        title: String,
        exe: &Path,
        args: &[String],
        cwd: &Path,
    ) -> anyhow::Result<Self> {
        let size = (30u16, 90u16);
        let pair = native_pty_system().openpty(PtySize {
            rows: size.0,
            cols: size.1,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut cmd = CommandBuilder::new(exe);
        cmd.args(args);
        cmd.cwd(cwd);
        // Gdy aplikację odpalono z innej sesji AI, jej zmienne mylą nowe narzędzie.
        for (key, _) in std::env::vars() {
            if key == "CLAUDECODE" || key.starts_with("CLAUDE_CODE_") || key.starts_with("CLAUDE_AGENT_") {
                cmd.env_remove(key);
            }
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);

        let parser = Arc::new(Mutex::new(Parser::new_with_callbacks(
            nz(size.0),
            nz(size.1),
            5000,
            Replies::default(),
        )));
        let writer = Arc::new(Mutex::new(pair.master.take_writer()?));
        let mut reader = pair.master.try_clone_reader()?;
        let activity: Arc<Mutex<Option<(Instant, Instant)>>> = Arc::default();
        {
            let activity = activity.clone();
            let parser = parser.clone();
            let writer = writer.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                while let Ok(n) = reader.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let reply = {
                        let mut p = parser.lock().unwrap();
                        p.process(&buf[..n]);
                        std::mem::take(&mut p.callbacks_mut().0)
                    };
                    if !reply.is_empty() {
                        let mut w = writer.lock().unwrap();
                        let _ = w.write_all(&reply);
                        let _ = w.flush();
                    }
                    {
                        let now = Instant::now();
                        let mut a = activity.lock().unwrap();
                        let start = match *a {
                            Some((s, last)) if now - last < Duration::from_secs(3) => s,
                            _ => now,
                        };
                        *a = Some((start, now));
                    }
                    ctx.request_repaint();
                }
            });
        }
        Ok(Self {
            title,
            agent: String::new(),
            topic: None,
            pending: None,
            started: Instant::now(),
            parser,
            writer,
            master: pair.master,
            child,
            size,
            selection: None,
            scroll_rest: 0.0,
            focus_next: true,
            activity,
        })
    }

    pub fn exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// `true` raz, gdy po dłuższej pracy (ponad 8 s) program ucichł.
    pub fn just_finished(&mut self) -> bool {
        let mut a = self.activity.lock().unwrap();
        match *a {
            Some((start, last)) if last.elapsed() > Duration::from_secs(5) => {
                *a = None;
                last - start > Duration::from_secs(8)
            }
            _ => false,
        }
    }

    /// Wpisuje tekst w terminal bez zatwierdzania, żeby dało się go poprawić.
    pub fn type_text(&mut self, text: &str) {
        self.parser.lock().unwrap().screen_mut().set_scrollback(0);
        self.send(text.as_bytes());
        self.focus_next = true;
    }

    /// Wpisuje polecenie i od razu je zatwierdza. Czyści to, co było w polu.
    pub fn run_command(&mut self, command: &str) {
        self.type_text("\x15");
        self.type_text(command);
        // chwila przerwy, żeby Enter nie został uznany za część wklejonego tekstu
        let writer = self.writer.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            let mut w = writer.lock().unwrap();
            let _ = w.write_all(b"\r");
            let _ = w.flush();
        });
    }

    /// `None`, dopóki program działa.
    pub fn exit_ok(&mut self) -> Option<bool> {
        self.child.try_wait().ok().flatten().map(|s| s.success())
    }

    /// Czy przed chwilą coś wypisywał.
    pub fn busy(&self) -> bool {
        self.activity.lock().unwrap().is_some_and(|(_, last)| last.elapsed() < Duration::from_secs(2))
    }

    /// Ostatnie niepuste linie z ekranu.
    pub fn tail(&self, lines: usize) -> String {
        let text = self.parser.lock().unwrap().screen().contents();
        let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        all[all.len().saturating_sub(lines)..].join("\n")
    }

    /// Wkleja dłuższy tekst bez zatwierdzania.
    pub fn paste(&mut self, text: &str) {
        let bracketed = self.parser.lock().unwrap().screen().bracketed_paste();
        let body = text.replace('\n', "\r").replace('\x1b', "");
        if bracketed {
            self.type_text(&format!("\x1b[200~{body}\x1b[201~"));
        } else {
            self.type_text(&body.replace('\r', " "));
        }
    }

    /// Enter chwilę po wklejeniu, żeby nie zlał się z tekstem.
    fn run_enter(&self) {
        let writer = self.writer.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            let mut w = writer.lock().unwrap();
            let _ = w.write_all(b"\r");
            let _ = w.flush();
        });
    }

    fn send(&self, bytes: &[u8]) {
        let mut w = self.writer.lock().unwrap();
        let _ = w.write_all(bytes);
        let _ = w.flush();
    }

    /// Zwraca `true`, gdy ten terminal ma klawiaturę.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let font = FontId::monospace(13.0);
        let (cw, ch) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let id = response.id;

        let rows = ((rect.height() / ch) as u16).clamp(2, 500);
        let cols = ((rect.width() / cw) as u16).clamp(10, 500);
        if (rows, cols) != self.size {
            self.size = (rows, cols);
            self.parser.lock().unwrap().screen_mut().set_size(nz(rows), nz(cols));
            let _ = self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        }

        if self.focus_next || response.clicked() || response.drag_started() {
            response.request_focus();
            self.focus_next = false;
        }
        let cell_at = |p: Pos2| {
            let r = ((p.y - rect.top()) / ch).max(0.0) as u16;
            let c = ((p.x - rect.left()) / cw).max(0.0) as u16;
            (r.min(rows - 1), c.min(cols - 1))
        };
        if response.drag_started() {
            self.selection = response.interact_pointer_pos().map(|p| (cell_at(p), cell_at(p)));
        } else if response.dragged() {
            if let (Some(sel), Some(p)) = (&mut self.selection, response.interact_pointer_pos()) {
                sel.1 = cell_at(p);
            }
        } else if response.clicked() {
            self.selection = None;
        }

        // programy z obsługą myszy (np. OpenCode) dostają też kliknięcia
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let wants_mouse = {
                let p = self.parser.lock().unwrap();
                p.screen().mouse_protocol_mode() != vt100::MouseProtocolMode::None
                    && p.screen().mouse_protocol_encoding() == vt100::MouseProtocolEncoding::Sgr
            };
            if wants_mouse {
                let (row, col) = cell_at(pos);
                self.send(format!("\x1b[<0;{};{}M\x1b[<0;{};{}m", col + 1, row + 1, col + 1, row + 1).as_bytes());
            }
        }

        // polecenie dla narzędzi bez argumentu startowego: gdy się rozgości i ucichnie
        if self.pending.is_some() {
            if self.started.elapsed() > Duration::from_secs(3) && !self.busy() {
                let text = self.pending.take().unwrap_or_default();
                self.paste(&text);
                self.run_enter();
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(300));
            }
        }

        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
            self.input(ui);
        }
        if response.hovered() {
            self.scroll(ui, rect, cw, ch);
        }
        self.paint(ui, rect, &font, cw, ch, response.has_focus());
        response.has_focus()
    }

    fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection?;
        if a == b {
            return None;
        }
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let p = self.parser.lock().unwrap();
        Some(p.screen().contents_between(start.0, start.1, end.0, end.1 + 1))
    }

    fn input(&mut self, ui: &mut egui::Ui) {
        let events = ui.input(|i| i.events.clone());
        let (app_cursor, bracketed) = {
            let p = self.parser.lock().unwrap();
            (p.screen().application_cursor(), p.screen().bracketed_paste())
        };
        let mut out = Vec::new();
        for event in events {
            match event {
                Event::Text(t) => out.extend_from_slice(t.as_bytes()),
                // Ctrl+C kopiuje, gdy coś zaznaczono; inaczej przerywa program.
                Event::Copy => match self.selected_text() {
                    Some(text) => {
                        ui.ctx().copy_text(text);
                        self.selection = None;
                    }
                    None => out.push(0x03),
                },
                Event::Cut => out.push(0x18),
                Event::Paste(text) => {
                    let text = text.replace('\n', "\r");
                    if bracketed {
                        out.extend_from_slice(b"\x1b[200~");
                        out.extend_from_slice(text.as_bytes());
                        out.extend_from_slice(b"\x1b[201~");
                    } else {
                        out.extend_from_slice(text.as_bytes());
                    }
                }
                // Sam obrazek w schowku: Claude Code i Codex same go czytają po Alt+V / Ctrl+V.
                Event::PasteImage(_) => out.push(0x16),
                Event::Key { key, pressed: true, modifiers, .. } => {
                    encode_key(key, modifiers, app_cursor, &mut out)
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            self.parser.lock().unwrap().screen_mut().set_scrollback(0);
            self.send(&out);
        }
    }

    fn scroll(&mut self, ui: &egui::Ui, rect: Rect, cw: f32, ch: f32) {
        let (delta, pos) = ui.input(|i| (i.smooth_scroll_delta().y, i.pointer.hover_pos()));
        self.scroll_rest += delta / ch;
        let lines = self.scroll_rest.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_rest -= lines as f32;
        let mut p = self.parser.lock().unwrap();
        let screen = p.screen_mut();
        if screen.mouse_protocol_mode() != vt100::MouseProtocolMode::None {
            let pos = pos.unwrap_or(rect.min);
            let col = ((pos.x - rect.left()) / cw) as u16 + 1;
            let row = ((pos.y - rect.top()) / ch) as u16 + 1;
            let button = if lines > 0 { 64 } else { 65 };
            drop(p);
            for _ in 0..lines.unsigned_abs() {
                self.send(format!("\x1b[<{button};{col};{row}M").as_bytes());
            }
        } else {
            let now = screen.scrollback() as i32;
            screen.set_scrollback((now + lines).max(0) as usize);
            self.selection = None;
        }
    }

    fn paint(&self, ui: &egui::Ui, rect: Rect, font: &FontId, cw: f32, ch: f32, focused: bool) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, crate::theme::main_fill());
        let parser = self.parser.lock().unwrap();
        let screen = parser.screen();
        let selection = self.selection.map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
        let (rows, cols) = self.size;

        for r in 0..rows {
            let y = rect.top() + r as f32 * ch;
            // ciąg znaków ASCII w jednym kolorze rysujemy jednym wywołaniem
            let mut run = String::new();
            let mut run_col = 0u16;
            let mut run_color = FG;
            let flush = |run: &mut String, col: u16, color: Color32| {
                if !run.trim().is_empty() {
                    painter.text(
                        Pos2::new(rect.left() + col as f32 * cw, y),
                        egui::Align2::LEFT_TOP,
                        &run,
                        font.clone(),
                        color,
                    );
                }
                run.clear();
            };
            for c in 0..cols {
                let Some(cell) = screen.cell(r, c) else { continue };
                if cell.is_wide_continuation() {
                    continue;
                }
                let mut fg = color(cell.fgcolor(), FG, cell.bold());
                let mut bg = color(cell.bgcolor(), BG, false);
                if cell.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if cell.dim() {
                    fg = fg.gamma_multiply(0.6);
                }
                let width = if cell.is_wide() { 2.0 * cw } else { cw };
                let cell_rect = Rect::from_min_size(
                    Pos2::new(rect.left() + c as f32 * cw, y),
                    Vec2::new(width, ch),
                );
                if bg != BG {
                    painter.rect_filled(cell_rect.expand(0.3), 0.0, bg);
                }
                if selection.is_some_and(|(a, b)| a != b && (r, c) >= a && (r, c) <= b) {
                    painter.rect_filled(cell_rect, 0.0, Color32::from_rgba_unmultiplied(90, 140, 255, 80));
                }
                if cell.underline() {
                    painter.hline(cell_rect.x_range(), cell_rect.bottom() - 1.0, (1.0, fg));
                }
                let text = cell.contents();
                let ascii = text.len() == 1 && text.is_ascii();
                if !ascii || fg != run_color || run.is_empty() {
                    flush(&mut run, run_col, run_color);
                    run_col = c;
                    run_color = fg;
                }
                if ascii {
                    run.push_str(text);
                } else if !text.is_empty() {
                    painter.text(cell_rect.left_top(), egui::Align2::LEFT_TOP, text, font.clone(), fg);
                }
            }
            flush(&mut run, run_col, run_color);
        }

        if !screen.hide_cursor() && screen.scrollback() == 0 {
            let (r, c) = screen.cursor_position();
            let cursor = Rect::from_min_size(
                rect.min + Vec2::new(c as f32 * cw, r as f32 * ch),
                Vec2::new(cw, ch),
            );
            if focused {
                painter.rect_filled(cursor, 0.0, Color32::from_rgba_unmultiplied(220, 220, 230, 110));
            } else {
                painter.rect_stroke(cursor, 0.0, (1.0, FG), egui::StrokeKind::Inside);
            }
        }
    }
}

fn encode_key(key: Key, m: egui::Modifiers, app_cursor: bool, out: &mut Vec<u8>) {
    // kod modyfikatora w sekwencjach xterm
    let code = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
    let mut arrow = |c: char| {
        let seq = if code > 1 {
            format!("\x1b[1;{code}{c}")
        } else if app_cursor {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[{c}")
        };
        out.extend_from_slice(seq.as_bytes());
    };
    match key {
        Key::ArrowUp => arrow('A'),
        Key::ArrowDown => arrow('B'),
        Key::ArrowRight => arrow('C'),
        Key::ArrowLeft => arrow('D'),
        Key::Home => arrow('H'),
        Key::End => arrow('F'),
        // Shift/Alt+Enter = nowa linia w polu promptu
        Key::Enter if m.shift || m.alt => out.extend_from_slice(b"\x1b\r"),
        Key::Enter => out.push(b'\r'),
        Key::Tab if m.shift => out.extend_from_slice(b"\x1b[Z"),
        Key::Tab => out.push(b'\t'),
        Key::Backspace if m.ctrl => out.push(0x08),
        Key::Backspace => out.push(0x7f),
        Key::Escape => out.push(0x1b),
        Key::Insert => out.extend_from_slice(b"\x1b[2~"),
        Key::Delete => out.extend_from_slice(b"\x1b[3~"),
        Key::PageUp => out.extend_from_slice(b"\x1b[5~"),
        Key::PageDown => out.extend_from_slice(b"\x1b[6~"),
        _ => {
            let name = key.name();
            if name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase() {
                let letter = name.as_bytes()[0];
                // AltGr (Ctrl+Alt) to polskie znaki, przychodzą jako tekst.
                if m.ctrl && !m.alt {
                    out.push(letter - b'A' + 1);
                } else if m.alt && !m.ctrl {
                    out.push(0x1b);
                    out.push(letter.to_ascii_lowercase());
                }
            }
        }
    }
}

fn color(c: vt100::Color, default: Color32, bold: bool) -> Color32 {
    const ANSI: [(u8, u8, u8); 16] = [
        (40, 42, 48), (224, 108, 117), (140, 195, 110), (220, 180, 100),
        (97, 160, 235), (190, 130, 220), (80, 185, 195), (200, 202, 208),
        (110, 115, 128), (245, 130, 138), (165, 220, 135), (240, 205, 125),
        (125, 185, 255), (215, 155, 245), (110, 215, 225), (245, 246, 250),
    ];
    match c {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(i) => {
            let i = if bold && i < 8 { i + 8 } else { i };
            match i {
                0..=15 => {
                    let (r, g, b) = ANSI[i as usize];
                    Color32::from_rgb(r, g, b)
                }
                16..=231 => {
                    let v = i - 16;
                    let level = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
                    Color32::from_rgb(level(v / 36), level((v / 6) % 6), level(v % 6))
                }
                _ => Color32::from_gray(8 + (i - 232) * 10),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prawdziwy ConPTY: program startuje, a jego tekst trafia na ekran.
    #[test]
    fn shell_output_reaches_screen() {
        let ctx = egui::Context::default();
        let args = ["-NoProfile".to_string(), "-Command".into(), "Write-Output ('siema-' + (6*7))".into()];
        let t = Terminal::spawn(&ctx, "test".into(), Path::new("powershell.exe"), &args, Path::new(".")).unwrap();
        let start = Instant::now();
        while !t.parser.lock().unwrap().screen().contents().contains("siema-42") {
            assert!(start.elapsed() < Duration::from_secs(20), "brak tekstu z terminala");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
