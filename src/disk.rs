//! Drobny stan programu w `%USERPROFILE%\.larp-terminal`: otwarte karty i lista zadań.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub fn home() -> PathBuf {
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(".larp-terminal")
}

pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read_to_string(home().join(name)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save<T: Serialize>(name: &str, value: &T) {
    let Ok(text) = serde_json::to_string_pretty(value) else { return };
    let _ = std::fs::create_dir_all(home());
    let _ = std::fs::write(home().join(name), text);
}

/// Karty otwarte w jednym projekcie.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
pub struct Tabs {
    /// (plik, linia z kursorem)
    pub files: Vec<(PathBuf, usize)>,
    pub active: usize,
}

/// Folder projektu -> karty.
pub type AllTabs = BTreeMap<String, Tabs>;
