//! Git w otwartym folderze: gałąź, zmienione pliki i zapisywanie wersji (commit).
//! Wszystko leci w tle, żeby okno nie stawało na dużych repozytoriach.

use eframe::egui;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct State {
    pub repo: bool,
    pub branch: String,
    /// Plik -> litera: M zmieniony, U nowy, D usunięty, A dodany, R przeniesiony.
    pub files: BTreeMap<PathBuf, char>,
    /// Wynik ostatniego zapisu wersji: (czy się udało, co powiedzieć).
    pub note: Option<(bool, String)>,
}

#[derive(Default)]
pub struct Git {
    pub state: Arc<Mutex<State>>,
    busy: Arc<AtomicBool>,
    asked: Option<Instant>,
}

fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = std::process::Command::new("git");
    command.current_dir(root).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // bez okna konsoli
    }
    let out = command.output().map_err(|_| "Nie znalazłem Gita na tym komputerze.".to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let text = if err.trim().is_empty() { String::from_utf8_lossy(&out.stdout) } else { err };
        Err(text.trim().chars().take(400).collect())
    }
}

/// Treść pliku z ostatniego commita; pusta, gdy pliku tam jeszcze nie ma.
pub fn head_text(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
    run(root, &["show", &format!("HEAD:./{rel}")]).unwrap_or_default()
}

/// Rozbiera `git status --porcelain=v1 -b -z`. `prefix` to podfolder projektu w repozytorium.
pub fn parse(output: &str, prefix: &str, root: &Path) -> (String, BTreeMap<PathBuf, char>) {
    let mut branch = String::new();
    let mut files = BTreeMap::new();
    let mut entries = output.split('\0');
    while let Some(entry) = entries.next() {
        if let Some(head) = entry.strip_prefix("## ") {
            let name = head.strip_prefix("No commits yet on ").unwrap_or(head);
            branch = name.split("...").next().unwrap_or(name).to_string();
            if branch.starts_with("HEAD (") {
                branch = "bez gałęzi".into();
            }
            for (word, arrow) in [("ahead ", "↑"), ("behind ", "↓")] {
                if let Some((_, rest)) = head.split_once(word) {
                    let count: String = rest.chars().take_while(char::is_ascii_digit).collect();
                    branch.push_str(&format!(" {arrow}{count}"));
                }
            }
            continue;
        }
        let Some((code, path)) = entry.split_at_checked(3) else { continue };
        let code = code.trim_end();
        // przy zmianie nazwy następny wpis to stara ścieżka
        if code.contains(['R', 'C']) {
            entries.next();
        }
        let letter = if code.contains('?') {
            'U'
        } else {
            ['D', 'A', 'R'].into_iter().find(|c| code.contains(*c)).unwrap_or('M')
        };
        let Some(rel) = path.strip_prefix(prefix) else { continue };
        let mut full = root.to_path_buf();
        full.extend(rel.split('/').filter(|p| !p.is_empty()));
        files.insert(full, letter);
    }
    (branch, files)
}

fn read(root: &Path, state: &Mutex<State>) {
    let prefix = run(root, &["rev-parse", "--show-prefix"]);
    let status = prefix.as_ref().ok().and_then(|_| {
        run(root, &["--no-optional-locks", "status", "--porcelain=v1", "-b", "-z", "--untracked-files=all", "--", "."])
            .ok()
    });
    let mut state = state.lock().unwrap();
    match (prefix, status) {
        (Ok(prefix), Some(status)) => {
            let (branch, files) = parse(&status, prefix.trim(), root);
            state.repo = true;
            state.branch = branch;
            state.files = files;
        }
        _ => {
            state.repo = false;
            state.files.clear();
        }
    }
}

impl Git {
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed)
    }

    /// Następne `refresh` zapyta od razu.
    pub fn stale(&mut self) {
        self.asked = None;
    }

    /// Odświeża najwyżej raz na `max_age`.
    pub fn refresh(&mut self, ctx: &egui::Context, root: &Path, max_age: Duration) {
        if self.asked.is_some_and(|at| at.elapsed() < max_age) || self.busy.swap(true, Ordering::Relaxed) {
            return;
        }
        self.asked = Some(Instant::now());
        let (ctx, root, state, busy) = (ctx.clone(), root.to_path_buf(), self.state.clone(), self.busy.clone());
        std::thread::spawn(move || {
            read(&root, &state);
            busy.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

    /// Zapisuje wszystkie zmiany z folderu projektu jako nową wersję.
    pub fn commit(&mut self, ctx: &egui::Context, root: &Path, message: String) {
        if self.busy.swap(true, Ordering::Relaxed) {
            return;
        }
        let (ctx, root, state, busy) = (ctx.clone(), root.to_path_buf(), self.state.clone(), self.busy.clone());
        std::thread::spawn(move || {
            let done = run(&root, &["add", "-A", "--", "."])
                .and_then(|_| run(&root, &["commit", "-m", &message, "--", "."]));
            state.lock().unwrap().note = Some(match done {
                Ok(_) => (true, "Zapisano nową wersję.".into()),
                Err(e) => (false, e),
            });
            read(&root, &state);
            busy.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_porcelain_status() {
        let out = "## main...origin/main [ahead 2]\0 M app/src/a.rs\0?? app/new.txt\0R  app/to.rs\0app/from.rs\0 D app/x\0 M other/y\0";
        let (branch, files) = parse(out, "app/", Path::new("P"));
        assert_eq!(branch, "main ↑2");
        let letters: Vec<char> = files.values().copied().collect();
        assert_eq!(files.len(), 4);
        assert_eq!(files[&Path::new("P").join("src").join("a.rs")], 'M');
        assert!(letters.contains(&'U') && letters.contains(&'R') && letters.contains(&'D'));
    }

    #[test]
    fn commits_only_the_project_folder() {
        let dir = std::env::temp_dir().join(format!("larp-git-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("app")).unwrap();
        if run(&dir, &["init", "-q"]).is_err() {
            return; // bez Gita nie ma czego sprawdzać
        }
        run(&dir, &["config", "user.name", "Test"]).unwrap();
        run(&dir, &["config", "user.email", "test@example.invalid"]).unwrap();
        std::fs::write(dir.join("app/a.txt"), "a").unwrap();
        std::fs::write(dir.join("outside.txt"), "b").unwrap();
        run(&dir.join("app"), &["add", "-A", "--", "."]).unwrap();
        run(&dir.join("app"), &["commit", "-qm", "one", "--", "."]).unwrap();
        let state = Mutex::new(State::default());
        read(&dir.join("app"), &state);
        assert!(state.lock().unwrap().repo);
        assert!(state.lock().unwrap().files.is_empty());
        assert!(run(&dir, &["status", "--porcelain"]).unwrap().contains("outside.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
