//! Wcześniejsze rozmowy w otwartym projekcie (Claude Code i Codex), żeby dało się je wznowić.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

#[derive(Clone)]
pub struct PastChat {
    pub agent: &'static str,
    pub id: String,
    pub title: String,
    pub at: SystemTime,
    pub path: PathBuf,
}

#[derive(Default)]
struct Shared {
    root: PathBuf,
    chats: Vec<PastChat>,
}

pub struct Past {
    shared: Arc<Mutex<Shared>>,
}

impl Past {
    pub fn start(ctx: &eframe::egui::Context) -> Self {
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let data = shared.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut cache: HashMap<PathBuf, (SystemTime, Option<(PathBuf, PastChat)>)> = HashMap::new();
            let mut done = (PathBuf::new(), SystemTime::UNIX_EPOCH);
            loop {
                let root = data.lock().unwrap().root.clone();
                let due = done.0 != root || done.1.elapsed().unwrap_or_default() > Duration::from_secs(20);
                if due && !root.as_os_str().is_empty() {
                    let chats = scan(&root, &mut cache);
                    let mut s = data.lock().unwrap();
                    if s.root == root {
                        s.chats = chats;
                        ctx.request_repaint();
                    }
                    done = (root, SystemTime::now());
                }
                std::thread::sleep(Duration::from_millis(400));
            }
        });
        Self { shared }
    }

    /// Rozmowy dla projektu; przy zmianie projektu lista chwilę się ładuje.
    pub fn for_project(&self, root: &Path) -> Vec<PastChat> {
        let mut s = self.shared.lock().unwrap();
        if s.root != root {
            s.root = root.to_path_buf();
            s.chats.clear();
        }
        s.chats.clone()
    }
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

/// Claude nazywa folder z rozmowami po ścieżce projektu, ze znakami specjalnymi jako `-`.
pub fn claude_folder(root: &Path) -> String {
    root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Jedna linijka tytułu z dłuższej wiadomości. Wpisy techniczne (`<...>`) pomijamy.
fn title_from(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    if line.starts_with('<') || line.starts_with('#') || line.starts_with('[') {
        return None;
    }
    Some(line.chars().take(60).collect())
}

/// Początek i koniec pliku: tam są pierwsza wiadomość i nadany tytuł.
fn edges(path: &Path) -> Vec<String> {
    const PART: u64 = 192 * 1024;
    let Ok(mut file) = std::fs::File::open(path) else { return Vec::new() };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut lines: Vec<String> = BufReader::new((&mut file).take(PART)).lines().map_while(Result::ok).collect();
    if size > PART && file.seek(SeekFrom::Start(size.saturating_sub(PART).max(PART))).is_ok() {
        let mut tail = Vec::new();
        if file.read_to_end(&mut tail).is_ok() {
            lines.extend(String::from_utf8_lossy(&tail).lines().map(String::from));
        }
    }
    lines
}

fn claude_chat(path: &Path) -> Option<PastChat> {
    let mut first = None;
    let mut named = None;
    for line in edges(path) {
        let custom = line.contains("\"custom-title\"");
        if !custom && (first.is_some() || !line.contains("\"type\":\"user\"")) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if custom {
            named = v["customTitle"].as_str().map(String::from).or(named);
        } else if v["type"] == "user" && v["isSidechain"] != true && v["isMeta"] != true {
            let content = &v["message"]["content"];
            first = match content.as_str() {
                Some(text) => title_from(text),
                None => content.as_array().and_then(|a| a.iter().find_map(|p| title_from(p["text"].as_str()?))),
            };
        }
    }
    Some(PastChat {
        agent: "Claude Code",
        id: path.file_stem()?.to_string_lossy().into_owned(),
        title: named.or(first)?,
        at: path.metadata().ok()?.modified().ok()?,
        path: path.to_path_buf(),
    })
}

fn codex_chat(path: &Path) -> Option<(PathBuf, PastChat)> {
    let file = std::fs::File::open(path).ok()?;
    let (mut cwd, mut id, mut title) = (None, None, None);
    for line in BufReader::new(file).lines().map_while(Result::ok).take(400) {
        if !line.contains("\"session_meta\"") && !line.contains("\"user_message\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let p = &v["payload"];
        if v["type"] == "session_meta" {
            cwd = p["cwd"].as_str().map(PathBuf::from);
            id = p["id"].as_str().map(String::from);
        } else if p["type"] == "user_message" {
            title = p["message"].as_str().and_then(title_from);
            if title.is_some() {
                break;
            }
        }
    }
    let at = path.metadata().ok()?.modified().ok()?;
    let chat = PastChat { agent: "Codex", id: id?, title: title?, at, path: path.to_path_buf() };
    Some((cwd?, chat))
}

fn jsonl(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                jsonl(&p, depth - 1, out);
            }
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

type Cache = HashMap<PathBuf, (SystemTime, Option<(PathBuf, PastChat)>)>;

fn scan(root: &Path, cache: &mut Cache) -> Vec<PastChat> {
    let mut files = Vec::new();
    jsonl(&home().join(".claude/projects").join(claude_folder(root)), 0, &mut files);
    let claude_count = files.len();
    jsonl(&home().join(".codex/sessions"), 4, &mut files);
    let norm = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
    let mut chats = Vec::new();
    for (i, path) in files.into_iter().enumerate() {
        let Ok(at) = path.metadata().and_then(|m| m.modified()) else { continue };
        if cache.get(&path).is_none_or(|(old, _)| *old != at) {
            let found = if i < claude_count {
                claude_chat(&path).map(|c| (root.to_path_buf(), c))
            } else {
                codex_chat(&path)
            };
            cache.insert(path.clone(), (at, found));
        }
        if let Some((_, Some((cwd, chat)))) = cache.get(&path)
            && norm(cwd) == norm(root)
        {
            chats.push(chat.clone());
        }
    }
    chats.sort_by_key(|c| std::cmp::Reverse(c.at));
    chats.truncate(30);
    chats
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_folder_like_claude_and_skips_technical_lines() {
        assert_eq!(claude_folder(Path::new("C:\\Users\\a b\\.x\\y")), "C--Users-a-b--x-y");
        assert_eq!(title_from("\n  napraw to\ndalej"), Some("napraw to".into()));
        assert_eq!(title_from("<system-reminder>"), None);
    }

    /// Prawdziwe logi z tego komputera: folder wyżej ma rozmowy, mają tytuły i nic się nie wywraca.
    #[test]
    fn lists_local_chats() {
        let parent = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let chats = scan(parent, &mut Cache::new());
        println!("rozmowy: {}", chats.len());
        for chat in chats.iter().take(5) {
            let items = crate::talk::history(chat.agent, &chat.path);
            println!("{}: {} wpisów w czacie", chat.agent, items.len());
            assert!(!items.is_empty(), "pusta historia: {}", chat.path.display());
        }
        assert!(chats.iter().all(|c| !c.title.is_empty() && !c.id.is_empty()));
    }
}
