//! Otwarty folder: obserwowanie zmian, stan "sprzed zmian" i różnice.

use notify::{RecursiveMode, Watcher};
use similar::{ChangeTag, TextDiff};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

pub const MAX_FILE: u64 = 1024 * 1024;
const MAX_SNAPSHOT_FILES: usize = 4000;
const MAX_SNAPSHOT_BYTES: usize = 48 * 1024 * 1024;

/// Katalogi, których nie pokazujemy ani nie obserwujemy.
const SKIP: [&str; 6] = [".git", "target", "node_modules", "__pycache__", ".gradle", "build"];

pub fn skipped(name: &str) -> bool {
    SKIP.contains(&name)
}

pub fn read_text(path: &Path) -> Option<String> {
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let text = String::from_utf8(std::fs::read(path).ok()?).ok()?;
    (!text.contains('\0')).then_some(text)
}

pub struct Project {
    pub root: PathBuf,
    /// Treść plików sprzed zmian (z chwili otwarcia folderu lub akceptacji).
    pub baseline: Arc<Mutex<HashMap<PathBuf, String>>>,
    /// Pliki zmienione od otwarcia.
    pub changed: BTreeSet<PathBuf>,
    events: Receiver<PathBuf>,
    _watcher: Option<notify::RecommendedWatcher>,
    opened: std::time::SystemTime,
    /// Dysk albo katalog domowy: nie śledzimy podfolderów.
    pub huge: bool,
    pub git: crate::git::Git,
}

impl Project {
    pub fn open(ctx: &eframe::egui::Context, root: PathBuf) -> Self {
        let opened = std::time::SystemTime::now();
        let baseline = Arc::new(Mutex::new(HashMap::new()));
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
        let documents = home.as_ref().map(|h| h.join("Documents"));
        let huge = root.parent().is_none() || [home.as_deref(), documents.as_deref()].contains(&Some(root.as_path()));
        if !huge {
            let baseline = baseline.clone();
            let root = root.clone();
            std::thread::spawn(move || snapshot(&root, &baseline));
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let base = root.clone();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else { return };
            if event.kind.is_access() {
                return;
            }
            for path in event.paths {
                let hidden = path.strip_prefix(&base).is_ok_and(|rel| {
                    rel.components().any(|c| skipped(&c.as_os_str().to_string_lossy()))
                });
                if !hidden && !crate::settings::is_own(&path) {
                    let _ = tx.send(path);
                    ctx.request_repaint();
                }
            }
        })
        .ok();
        if let Some(w) = &mut watcher {
            let mode = if huge { RecursiveMode::NonRecursive } else { RecursiveMode::Recursive };
            let _ = w.watch(&root, mode);
        }
        Self { root, baseline, changed: BTreeSet::new(), events: rx, _watcher: watcher, opened, huge, git: Default::default() }
    }

    /// Ścieżki, które faktycznie zmieniły treść od ostatniej klatki.
    pub fn poll(&mut self) -> Vec<PathBuf> {
        let paths: BTreeSet<PathBuf> = self.events.try_iter().collect();
        let mut out = Vec::new();
        for path in paths {
            if path.is_dir() {
                continue;
            }
            if !path.exists() {
                if self.changed.contains(&path) || self.baseline.lock().unwrap().contains_key(&path) {
                    self.changed.insert(path.clone());
                    out.push(path);
                }
                continue;
            }
            let Some(text) = read_text(&path) else { continue };
            let base = self.baseline.lock().unwrap().get(&path).cloned();
            match base {
                Some(old) if old == text => {
                    self.changed.remove(&path);
                }
                Some(_) => {
                    self.changed.insert(path.clone());
                }
                None => {
                    // brak w migawce: pokazujemy tylko pliki zapisane po otwarciu
                    let fresh = path
                        .metadata()
                        .and_then(|m| m.modified())
                        .is_ok_and(|t| t >= self.opened);
                    if !fresh {
                        continue;
                    }
                    self.changed.insert(path.clone());
                }
            }
            out.push(path);
        }
        out
    }

    pub fn accept(&mut self, path: &Path) {
        let mut base = self.baseline.lock().unwrap();
        match read_text(path) {
            Some(text) => base.insert(path.to_path_buf(), text),
            None => base.remove(path),
        };
        self.changed.remove(path);
    }

    pub fn has_baseline(&self, path: &Path) -> bool {
        self.baseline.lock().unwrap().contains_key(path)
    }

    pub fn old_text(&self, path: &Path) -> String {
        self.baseline.lock().unwrap().get(path).cloned().unwrap_or_default()
    }
}

fn snapshot(root: &Path, out: &Mutex<HashMap<PathBuf, String>>) {
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| !skipped(&e.file_name().to_string_lossy()))
        .build();
    let (mut files, mut bytes) = (0, 0);
    for entry in walker.flatten() {
        if files >= MAX_SNAPSHOT_FILES || bytes >= MAX_SNAPSHOT_BYTES {
            break;
        }
        if let Some(text) = read_text(entry.path()) {
            files += 1;
            bytes += text.len();
            // nie nadpisujemy, jeśli coś już zaakceptowano
            out.lock().unwrap().entry(entry.into_path()).or_insert(text);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Same,
    Added,
    Removed,
}

pub struct Diff {
    pub lines: Vec<(Kind, String)>,
    /// Numery (od 0) linii nowej wersji, które są nowe lub zmienione.
    pub added: BTreeSet<usize>,
}

pub fn diff(old: &str, new: &str) -> Diff {
    let old = old.replace("\r\n", "\n");
    let new = new.replace("\r\n", "\n");
    let mut lines = Vec::new();
    let mut added = BTreeSet::new();
    let mut line = 0;
    for change in TextDiff::from_lines(&old, &new).iter_all_changes() {
        let kind = match change.tag() {
            ChangeTag::Equal => Kind::Same,
            ChangeTag::Insert => Kind::Added,
            ChangeTag::Delete => Kind::Removed,
        };
        if kind == Kind::Added {
            added.insert(line);
        }
        if kind != Kind::Removed {
            line += 1;
        }
        lines.push((kind, change.to_string_lossy().trim_end_matches('\n').to_string()));
    }
    Diff { lines, added }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_marks_changed_lines() {
        let d = diff("a\nb\nc\n", "a\r\nB\r\nc\r\nd\r\n");
        assert_eq!(d.added.into_iter().collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(d.lines.iter().filter(|l| l.0 == Kind::Removed).count(), 1);
    }
}
