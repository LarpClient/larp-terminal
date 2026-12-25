//! Ustawienia zapisywane obok programu.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
pub enum Background {
    // stary wybór "Glass" przechodzi na gwiazdy, reszta ustawień zostaje
    #[serde(alias = "Glass")]
    Stars,
    Aurora,
    Sunset,
    Ocean,
    Forest,
    Plain,
    Image,
    /// Ciemne, przez całe okno widać pulpit i inne programy.
    Lucid,
    /// Płynne szkło: rozmyty pulpit za oknem i blask na krawędziach.
    LiquidGlass,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
pub enum Animation {
    Off,
    Soft,
    Shine,
    Neon,
    Spring,
}

pub const ACCENTS: [(&str, [u8; 3]); 6] = [
    ("Fiolet", [150, 105, 255]),
    ("Niebieski", [70, 160, 255]),
    ("Różowy", [255, 100, 170]),
    ("Zielony", [70, 205, 140]),
    ("Pomarańczowy", [255, 150, 70]),
    ("Biały", [215, 218, 228]),
];

/// Dodatkowy model, który pracuje w projekcie razem z wybranym.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Member {
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub background: Background,
    pub animation: Animation,
    /// Numer koloru z [`ACCENTS`].
    pub accent: usize,
    /// Ścieżka własnego zdjęcia na tło.
    pub image: Option<String>,
    /// Przyciemnienie zdjęcia, 0..1.
    pub dim: f32,
    pub top_only: bool,
    pub star_density: f32,
    pub speed: f32,
    pub follow: bool,
    pub notify: bool,
    pub show_media: bool,
    pub zoom: f32,
    /// Asystent wybrany ostatnio na ekranie nowej rozmowy.
    pub last_agent: String,
    /// Tryb zgód Claude'a w czacie (patrz `talk_view::PERMISSIONS`).
    pub permission: String,
    /// Czy pytać GitHuba o nowe wersje.
    pub check_updates: bool,
    /// Krzyżyk chowa okno do ikonki przy zegarku zamiast zamykać program.
    pub close_to_tray: bool,
    /// Projekty zwinięte na liście rozmów.
    pub collapsed: std::collections::BTreeSet<String>,
    /// Własne katalogi na rozmowy, w kolejności tworzenia.
    pub catalogs: Vec<String>,
    /// Numer rozmowy -> katalog, własna nazwa, ukrycie po usunięciu.
    pub chat_catalog: std::collections::BTreeMap<String, String>,
    pub chat_names: std::collections::BTreeMap<String, String>,
    pub hidden_chats: std::collections::BTreeSet<String>,
    /// Ile prześwituje przy tle Lucid, 0..1.
    pub see_through: f32,
    /// Lekkie rozmycie tego, co widać przez okno: 0 = ostre, inne = włączone.
    pub blur: u8,
    /// Folder projektu -> dodatkowe modele w każdym czacie tego projektu.
    pub teams: std::collections::BTreeMap<String, Vec<Member>>,
    /// Numer wyglądu; starsze ustawienia dostają raz nowy, czarny.
    #[serde(default)]
    pub look: u8,
    /// Wielkość liter w edytorze.
    pub font_size: f32,
    pub word_wrap: bool,
    /// Zapisywanie plików samo, chwilę po pisaniu.
    pub autosave: bool,
    /// Pomniejszony podgląd pliku przy prawej krawędzi edytora.
    pub minimap: bool,
    /// Folder projektu -> [polecenie budowania, polecenie uruchamiania].
    pub commands: std::collections::BTreeMap<String, [String; 2]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            background: Background::Plain,
            animation: Animation::Shine,
            accent: 1,
            image: None,
            dim: 0.45,
            top_only: false,
            star_density: 1.0,
            speed: 1.0,
            follow: true,
            notify: true,
            show_media: true,
            zoom: 1.0,
            last_agent: String::new(),
            permission: "manual".into(),
            check_updates: true,
            close_to_tray: true,
            collapsed: Default::default(),
            catalogs: Vec::new(),
            chat_catalog: Default::default(),
            chat_names: Default::default(),
            hidden_chats: Default::default(),
            see_through: 0.22,
            blur: 1,
            teams: Default::default(),
            look: 1,
            commands: Default::default(),
            font_size: 13.5,
            word_wrap: false,
            autosave: false,
            minimap: true,
        }
    }
}

/// Czy to plik stanu samego programu (leży obok exe i ma jego nazwę).
pub fn is_own(path: &std::path::Path) -> bool {
    ["settings", "recent", "limits", "claude.json", "glass.log"].iter().any(|ext| path == file(ext))
}

pub fn file(ext: &str) -> PathBuf {
    std::env::current_exe().unwrap_or_default().with_extension(ext)
}

impl Settings {
    pub fn load() -> Self {
        let mut settings: Self = std::fs::read_to_string(file("settings"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if settings.look == 0 {
            settings.look = 1;
            settings.background = Background::Plain;
            settings.accent = 1;
        }
        settings
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(file("settings"), text);
        }
    }
}
