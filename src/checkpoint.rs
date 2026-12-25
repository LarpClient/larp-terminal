//! Punkty cofania: kopia plików projektu przed każdą robotą AI.
//! Treści są przechowywane raz (po skrócie), więc kolejne punkty zajmują mało miejsca.

use crate::project::skipped;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_TOTAL: u64 = 120 * 1024 * 1024;
const MAX_FILES: usize = 3000;
const KEEP: usize = 30;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Point {
    /// Sekundy od 1970; zarazem nazwa pliku z punktem.
    pub at: u64,
    /// Początek polecenia, przed którym powstał.
    pub label: String,
    /// Ścieżka względem projektu -> skrót treści.
    files: BTreeMap<String, String>,
    /// Pliki za duże na kopię: przy cofaniu ich nie ruszamy.
    skipped: BTreeSet<String>,
    /// Projekt nie zmieścił się w limitach: wtedy niczego nie usuwamy.
    partial: bool,
}

fn key(bytes: &[u8]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    format!("{:016x}-{}", h.finish(), bytes.len())
}

fn folder(store: &Path, root: &Path) -> PathBuf {
    store.join(key(root.to_string_lossy().to_lowercase().as_bytes()))
}

fn store() -> PathBuf {
    crate::disk::home().join("checkpoints")
}

/// Dysku, katalogu domowego ani Dokumentów nie kopiujemy.
fn too_wide(root: &Path) -> bool {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let wide = ["", "Documents", "Desktop", "Downloads"];
    root.parent().is_none() || home.is_some_and(|h| wide.iter().any(|w| root == h.join(w)))
}

/// Pliki projektu bez tych z .gitignore i katalogów budowania: (ścieżka względna, ścieżka, rozmiar).
fn walk(root: &Path) -> Vec<(String, PathBuf, u64)> {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| !skipped(&e.file_name().to_string_lossy()))
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .take(MAX_FILES + 1)
        .filter_map(|e| {
            let size = e.metadata().ok()?.len();
            let path = e.into_path();
            let rel = path.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
            Some((rel, path, size))
        })
        .collect()
}

fn read_points(dir: &Path) -> Vec<Point> {
    let mut points: Vec<Point> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_str(&std::fs::read_to_string(e.path()).ok()?).ok())
        .collect();
    points.sort_by_key(|p| std::cmp::Reverse(p.at));
    points
}

fn take_in(store: &Path, root: &Path, label: &str) -> Result<u64, String> {
    let dir = folder(store, root);
    let objects = dir.join("objects");
    std::fs::create_dir_all(&objects).map_err(|e| e.to_string())?;
    let mut point = Point { label: label.lines().next().unwrap_or_default().chars().take(70).collect(), ..Default::default() };
    let files = walk(root);
    point.partial = files.len() > MAX_FILES;
    let mut total = 0;
    for (rel, path, size) in files {
        if size > MAX_FILE || total + size > MAX_TOTAL {
            point.partial |= size <= MAX_FILE;
            point.skipped.insert(rel);
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            point.skipped.insert(rel);
            continue;
        };
        total += size;
        let name = key(&bytes);
        let object = objects.join(&name);
        if !object.exists() {
            std::fs::write(&object, &bytes).map_err(|e| e.to_string())?;
        }
        point.files.insert(rel, name);
    }
    let older = read_points(&dir);
    // nic się nie zmieniło od ostatniego punktu: nie mnożymy takich samych
    if older.first().is_some_and(|p| p.files == point.files && p.skipped == point.skipped) {
        return Ok(older[0].at);
    }
    point.at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    while dir.join(format!("{}.json", point.at)).exists() {
        point.at += 1;
    }
    let text = serde_json::to_string(&point).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{}.json", point.at)), text).map_err(|e| e.to_string())?;
    // najstarsze wypadają razem z treściami, których nikt już nie potrzebuje
    if older.len() + 1 > KEEP {
        for old in &older[KEEP - 1..] {
            let _ = std::fs::remove_file(dir.join(format!("{}.json", old.at)));
        }
        let used: BTreeSet<String> = read_points(&dir).into_iter().flat_map(|p| p.files.into_values()).collect();
        for entry in std::fs::read_dir(&objects).into_iter().flatten().flatten() {
            if !used.contains(&entry.file_name().to_string_lossy().into_owned()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(point.at)
}

/// Przywraca pliki do stanu z punktu. Pliki, których wtedy nie było, oddaje `discard` (do Kosza).
/// Zwraca (ile przywrócono, ile usunięto).
fn restore_in(store: &Path, root: &Path, at: u64, discard: &dyn Fn(&Path) -> bool) -> Result<(usize, usize), String> {
    let dir = folder(store, root);
    let text = std::fs::read_to_string(dir.join(format!("{at}.json"))).map_err(|_| "Nie ma już tego punktu.".to_string())?;
    let point: Point = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    // najpierw punkt z tym, co jest teraz, żeby dało się cofnąć samo cofnięcie
    take_in(store, root, "przed cofnięciem")?;
    let (mut written, mut removed) = (0, 0);
    for (rel, name) in &point.files {
        let target = root.join(rel);
        if std::fs::read(&target).is_ok_and(|now| key(&now) == *name) {
            continue;
        }
        let bytes = std::fs::read(dir.join("objects").join(name)).map_err(|e| format!("{rel}: {e}"))?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&target, bytes).map_err(|e| format!("{rel}: {e}"))?;
        written += 1;
    }
    if !point.partial {
        for (rel, path, _) in walk(root) {
            if !point.files.contains_key(&rel) && !point.skipped.contains(&rel) && discard(&path) {
                removed += 1;
            }
        }
    }
    Ok((written, removed))
}

pub fn take(root: &Path, label: &str) {
    if !too_wide(root) {
        let _ = take_in(&store(), root, label);
    }
}

pub fn list(root: &Path) -> Vec<Point> {
    read_points(&folder(&store(), root))
}

pub fn restore(root: &Path, at: u64) -> Result<(usize, usize), String> {
    if too_wide(root) {
        return Err("W tym folderze cofanie nie działa.".into());
    }
    restore_in(&store(), root, at, &|path| trash::delete(path).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_changed_deleted_and_new_files() {
        let base = std::env::temp_dir().join(format!("larp-point-{}", std::process::id()));
        let (store, root) = (base.join("store"), base.join("project"));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join(".gitignore"), "secret.env\n").unwrap();
        std::fs::write(root.join("src/a.txt"), "stare").unwrap();
        std::fs::write(root.join("b.txt"), "b").unwrap();
        let at = take_in(&store, &root, "popraw coś\ndruga linia").unwrap();
        // ten sam stan nie robi drugiego punktu
        assert_eq!(take_in(&store, &root, "znowu").unwrap(), at);
        std::fs::write(root.join("src/a.txt"), "nowe").unwrap();
        std::fs::remove_file(root.join("b.txt")).unwrap();
        std::fs::write(root.join("c.txt"), "dodane").unwrap();
        std::fs::write(root.join("secret.env"), "x").unwrap();
        let removed = |p: &Path| std::fs::remove_file(p).is_ok();
        assert_eq!(restore_in(&store, &root, at, &removed).unwrap(), (2, 1));
        assert_eq!(std::fs::read_to_string(root.join("src/a.txt")).unwrap(), "stare");
        assert_eq!(std::fs::read_to_string(root.join("b.txt")).unwrap(), "b");
        assert!(!root.join("c.txt").exists());
        // pliki z .gitignore zostają nietknięte
        assert!(root.join("secret.env").exists());
        let points = read_points(&folder(&store, &root));
        assert_eq!(points.len(), 2);
        assert!(points.iter().any(|p| p.label == "popraw coś"));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
