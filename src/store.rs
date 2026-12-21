//! Zapisane czaty: cała rozmowa z zespołem, żeby po zamknięciu dało się do niej wrócić.

use crate::talk::Item;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Clone)]
pub struct SavedSeat {
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub session: Option<String>,
    pub seen: usize,
}

#[derive(Serialize, Deserialize)]
pub struct Saved {
    pub id: String,
    /// Folder projektu.
    pub root: String,
    pub title: String,
    pub seats: Vec<SavedSeat>,
    pub log: Vec<Item>,
    /// Sesje modeli, które już z tej rozmowy wyszły; bez nich pokazywałyby się jako osobne czaty.
    #[serde(default)]
    pub retired: Vec<String>,
}

/// Rośnie po każdym zapisie, żeby lista rozmów odświeżyła się od razu.
static CHANGES: AtomicU64 = AtomicU64::new(0);

pub fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

pub fn dir() -> PathBuf {
    // testy nie dopisują niczego do prawdziwej listy rozmów
    if cfg!(test) {
        return std::env::temp_dir().join(format!("larp-chats-{}", std::process::id()));
    }
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    home.join(".larp-terminal").join("chats")
}

pub fn new_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    format!("{now}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

pub fn save(chat: &Saved) {
    let folder = dir();
    let Ok(text) = serde_json::to_string(chat) else { return };
    // najpierw plik obok, potem podmiana: przerwany zapis nie zniszczy starej wersji
    let part = folder.join(format!("{}.part", chat.id));
    let done = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&part, text))
        .and_then(|()| std::fs::rename(&part, folder.join(format!("{}.json", chat.id))));
    if done.is_ok() {
        CHANGES.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn load(path: &Path) -> Option<Saved> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}
