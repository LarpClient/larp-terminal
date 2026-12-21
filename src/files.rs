//! Menu pod prawym przyciskiem: Eksplorator, kopiuj, wytnij, wklej, zmień nazwę, usuń.

use crate::{name_of, theme, App};
use eframe::egui::{self, Key, RichText};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Copy)]
pub enum Action {
    Reveal,
    Copy,
    Cut,
    Paste,
    CopyPath,
    Rename,
    Delete,
}

pub enum Dialog {
    Rename { path: PathBuf, name: String },
    Delete { path: PathBuf },
}

/// Wywoływane na wierszu drzewa; wynik trafia do `out`.
pub fn menu(response: &egui::Response, path: &Path, can_paste: bool, out: &mut Option<(Action, PathBuf)>) {
    response.context_menu(|ui| {
        ui.set_min_width(210.0);
        let mut pick = |ui: &mut egui::Ui, label: &str, action: Action| {
            if ui.button(label).clicked() {
                *out = Some((action, path.to_path_buf()));
                ui.close();
            }
        };
        pick(ui, "Pokaż w Eksploratorze", Action::Reveal);
        pick(ui, "Kopiuj", Action::Copy);
        pick(ui, "Wytnij", Action::Cut);
        if can_paste {
            pick(ui, "Wklej tutaj", Action::Paste);
        }
        pick(ui, "Kopiuj ścieżkę", Action::CopyPath);
        ui.separator();
        pick(ui, "Zmień nazwę…", Action::Rename);
        pick(ui, "Usuń…", Action::Delete);
    });
}

fn reveal(path: &Path) {
    let mut cmd = std::process::Command::new("explorer.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let quoted = path.to_string_lossy().replace('/', "\\");
        if path.is_dir() {
            cmd.raw_arg(format!("\"{quoted}\""));
        } else {
            cmd.raw_arg(format!("/select,\"{quoted}\""));
        }
    }
    let _ = cmd.spawn();
}

/// Nazwa, która w folderze jeszcze nie istnieje.
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|i| {
            let n = if i == 1 { String::new() } else { format!(" {i}") };
            dir.join(format!("{stem} (kopia{n}){ext}"))
        })
        .find(|p| !p.exists())
        .unwrap_or(first)
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            // dowiązań nie śledzimy, żeby nie kopiować w kółko
            if !entry.file_type()?.is_symlink() {
                copy_all(&entry.path(), &to.join(entry.file_name()))?;
            }
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// Kopiuje albo przenosi `from` do folderu `dir` i zwraca nową ścieżkę.
pub fn paste(from: &Path, dir: &Path, cut: bool) -> Result<PathBuf, String> {
    if dir.starts_with(from) {
        return Err("Nie da się wkleić folderu do niego samego.".into());
    }
    if cut && from.parent() == Some(dir) {
        return Ok(from.to_path_buf());
    }
    let to = free_name(dir, &name_of(from));
    if cut {
        std::fs::rename(from, &to).map_err(|e| e.to_string())?;
    } else {
        copy_all(from, &to).map_err(|e| e.to_string())?;
    }
    Ok(to)
}

impl App {
    /// Zmiany zrobione ręcznie nie mają wyglądać jak praca asystenta.
    fn quiet(&mut self, path: &Path) {
        self.quiet.retain(|(_, at)| at.elapsed().as_secs() < 3);
        self.quiet.push((path.to_path_buf(), Instant::now()));
    }

    fn close_under(&mut self, path: &Path) {
        self.docs.retain(|d| d.dirty() || !d.path.starts_with(path));
        self.active = self.active.min(self.docs.len().saturating_sub(1));
    }

    pub fn file_action(&mut self, ctx: &egui::Context, action: Action, path: PathBuf) {
        match action {
            Action::Reveal => reveal(&path),
            Action::Copy | Action::Cut => {
                let cut = matches!(action, Action::Cut);
                self.status = format!(
                    "{}: {}. Kliknij folder prawym i wybierz „Wklej tutaj”.",
                    if cut { "Wycięto" } else { "Skopiowano" },
                    name_of(&path)
                );
                self.clipboard = Some((path, cut));
            }
            Action::Paste => {
                let Some((from, cut)) = self.clipboard.clone() else { return };
                let dir = if path.is_dir() { path } else { path.parent().unwrap_or(&path).to_path_buf() };
                self.quiet(&dir);
                if cut {
                    self.quiet(&from);
                }
                match paste(&from, &dir, cut) {
                    Ok(to) => {
                        self.quiet(&to);
                        if cut {
                            self.close_under(&from);
                            self.clipboard = None;
                        }
                        self.expanded.insert(dir);
                        self.status = format!("Wklejono {}", name_of(&to));
                    }
                    Err(e) => self.status = format!("Nie udało się wkleić: {e}"),
                }
            }
            Action::CopyPath => {
                ctx.copy_text(path.to_string_lossy().into_owned());
                self.status = "Ścieżka jest w schowku.".into();
            }
            Action::Rename => {
                let name = name_of(&path);
                self.file_dialog = Some(Dialog::Rename { path, name });
            }
            Action::Delete => self.file_dialog = Some(Dialog::Delete { path }),
        }
    }

    pub fn file_dialog_window(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.file_dialog else { return };
        let (mut ok, mut cancel) = (false, false);
        let modal = egui::Modal::new(egui::Id::NULL.with("file-dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            match dialog {
                Dialog::Rename { name, .. } => {
                    ui.label(RichText::new("Zmień nazwę").size(17.0).strong());
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY)).request_focus();
                    ok = ui.input(|i| i.key_pressed(Key::Enter));
                }
                Dialog::Delete { path } => {
                    ui.label(RichText::new(format!("Usunąć „{}”?", name_of(path))).size(17.0).strong());
                    let what = if path.is_dir() { "Folder z całą zawartością" } else { "Plik" };
                    ui.colored_label(theme::MUTED, format!("{what} trafi do Kosza, skąd można go przywrócić."));
                }
            }
            ui.horizontal(|ui| {
                let label = if matches!(dialog, Dialog::Delete { .. }) { "Usuń" } else { "Zapisz" };
                ok |= theme::primary(ui, label).clicked();
                cancel = crate::fx::button(ui, "Anuluj").clicked();
            });
        });
        if cancel || modal.should_close() {
            self.file_dialog = None;
            return;
        }
        if !ok {
            return;
        }
        match self.file_dialog.take() {
            Some(Dialog::Rename { path, name }) => {
                let name = name.trim();
                let bad = name.is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
                let to = path.with_file_name(name);
                // sama zmiana wielkości liter jest dozwolona
                let same = name.to_lowercase() == name_of(&path).to_lowercase();
                if bad || (!same && to.exists()) {
                    self.status = "Ta nazwa jest zajęta albo ma niedozwolone znaki.".into();
                    return;
                }
                self.quiet(&path);
                self.quiet(&to);
                match std::fs::rename(&path, &to) {
                    Ok(()) => self.close_under(&path),
                    Err(e) => self.status = format!("Nie udało się zmienić nazwy: {e}"),
                }
            }
            Some(Dialog::Delete { path }) => {
                self.quiet(&path);
                match trash::delete(&path) {
                    Ok(()) => {
                        self.close_under(&path);
                        self.status = format!("{} jest w Koszu.", name_of(&path));
                    }
                    Err(e) => self.status = format!("Nie udało się usunąć: {e}"),
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_copies_moves_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("larp-paste-{}", std::process::id()));
        let inner = dir.join("folder");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        let one = paste(&dir.join("a.txt"), &inner, false).unwrap();
        let two = paste(&dir.join("a.txt"), &inner, false).unwrap();
        assert_ne!(one, two);
        assert!(one.exists() && two.exists() && dir.join("a.txt").exists());
        assert!(paste(&inner, &inner, false).is_err());
        let moved = paste(&dir.join("a.txt"), &inner, true).unwrap();
        assert!(moved.exists() && !dir.join("a.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
