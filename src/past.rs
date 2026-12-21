//! Wcześniejsze rozmowy w otwartym projekcie (Claude Code i Codex), żeby dało się je wznowić.

use crate::store;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

#[derive(Clone)]
pub struct PastChat {
    pub agent: &'static str,
    pub id: String,
    pub title: String,
    pub at: SystemTime,
    pub path: PathBuf,
    /// Czat zapisany przez Larp Terminal (z całym zespołem), a nie sama sesja narzędzia.
    pub saved: bool,
    /// Wszystkie numery tej rozmowy: jej własny i sesje narzędzi.
    pub ids: Vec<String>,
}

static PAUSED: AtomicBool = AtomicBool::new(false);

/// Przy schowanym oknie listy rozmów nikt nie ogląda.
pub fn pause(on: bool) {
    PAUSED.store(on, Ordering::Relaxed);
}

#[derive(Default)]
struct Shared {
    roots: Vec<PathBuf>,
    chats: HashMap<PathBuf, Vec<PastChat>>,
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
            let mut cache = Cache::new();
            let mut done = (Vec::new(), SystemTime::UNIX_EPOCH);
            let mut version = 0;
            loop {
                let roots = data.lock().unwrap().roots.clone();
                let due = done.0 != roots
                    || version != store::changes()
                    || done.1.elapsed().unwrap_or_default() > Duration::from_secs(20);
                if due && !roots.is_empty() && !PAUSED.load(Ordering::Relaxed) {
                    version = store::changes();
                    for root in &roots {
                        let chats = scan(root, &mut cache);
                        data.lock().unwrap().chats.insert(root.clone(), chats);
                        ctx.request_repaint();
                    }
                    done = (roots, SystemTime::now());
                }
                std::thread::sleep(Duration::from_millis(400));
            }
        });
        Self { shared }
    }

    /// Rozmowy kolejnych projektów; nowo dodany chwilę się ładuje.
    pub fn for_projects(&self, roots: &[PathBuf]) -> Vec<Vec<PastChat>> {
        let mut s = self.shared.lock().unwrap();
        if s.roots != roots {
            s.roots = roots.to_vec();
        }
        roots.iter().map(|r| s.chats.get(r).cloned().unwrap_or_default()).collect()
    }
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

/// Claude nazywa folder z rozmowami po ścieżce projektu, ze znakami specjalnymi jako `-`.
pub fn claude_folder(root: &Path) -> String {
    root.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Rozmowy, które zespół otworzył dla pomocników; na liście zostaje tylko ta lidera.
fn helper(line: &str) -> bool {
    line.contains("[Larp Terminal] Pracujesz w zespole")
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
        if first.is_none() && helper(&line) {
            return None;
        }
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
        saved: false,
        ids: Vec::new(),
    })
}

fn codex_chat(path: &Path) -> Option<(PathBuf, PastChat)> {
    let file = std::fs::File::open(path).ok()?;
    let (mut cwd, mut id, mut title) = (None, None, None);
    for line in BufReader::new(file).lines().map_while(Result::ok).take(400) {
        if !line.contains("\"session_meta\"") && !line.contains("\"user_message\"") {
            continue;
        }
        if helper(&line) {
            return None;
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
    let chat = PastChat { agent: "Codex", id: id?, title: title?, at, path: path.to_path_buf(), saved: false, ids: Vec::new() };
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
    chats.extend(opencode_chats(root));
    // czaty zapisane przez program zastępują pojedyncze sesje, z których się składają
    let mut known = HashSet::new();
    let mut own = Vec::new();
    let entries = std::fs::read_dir(store::dir()).into_iter().flatten().flatten();
    for path in entries.map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
        let Ok(at) = path.metadata().and_then(|m| m.modified()) else { continue };
        let Some(saved) = summary(&path, at) else { continue };
        if norm(Path::new(&saved.root)) != norm(root) {
            continue;
        }
        known.extend(saved.sessions.iter().cloned());
        let Some(agent) = ["Claude Code", "Codex", "OpenCode", "Antigravity"].into_iter().find(|a| *a == saved.leader) else {
            continue;
        };
        let mut ids = vec![saved.id.clone()];
        ids.extend(saved.sessions.iter().cloned());
        own.push(PastChat { agent, id: saved.id, title: saved.title, at, path, saved: true, ids });
    }
    chats.retain(|c| !known.contains(&c.id));
    for chat in &mut chats {
        chat.ids = vec![chat.id.clone()];
    }
    chats.extend(own);
    chats.sort_by_key(|c| std::cmp::Reverse(c.at));
    chats.truncate(40);
    chats
}

/// Tyle z zapisanego czatu potrzeba na listę; pełne rozmowy bywają duże.
#[derive(Clone)]
struct Summary {
    root: String,
    id: String,
    title: String,
    leader: String,
    sessions: Vec<String>,
}

fn summary(path: &Path, at: SystemTime) -> Option<Summary> {
    static KNOWN: Mutex<Option<HashMap<PathBuf, (SystemTime, Summary)>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap();
    let known = known.get_or_insert_default();
    if let Some((old, summary)) = known.get(path)
        && *old == at
    {
        return Some(summary.clone());
    }
    let saved = store::load(path)?;
    let summary = Summary {
        leader: saved.seats.first()?.agent.clone(),
        sessions: saved.seats.iter().filter_map(|s| s.session.clone()).collect(),
        root: saved.root,
        id: saved.id,
        title: saved.title,
    };
    known.insert(path.to_path_buf(), (at, summary.clone()));
    Some(summary)
}

fn norm(path: &Path) -> String {
    path.to_string_lossy().to_lowercase().replace('/', "\\")
}

/// Rozmowy OpenCode dla folderu, bez tych, które zespół otworzył dla pomocników.
fn opencode_chats(root: &Path) -> Vec<PastChat> {
    use rusqlite::{Connection, OpenFlags};
    let database = home().join(".local/share/opencode/opencode.db");
    let Ok(db) = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY) else { return Vec::new() };
    let sql = "select s.id, s.directory, s.time_updated, \
               (select data from session_message m where m.session_id = s.id and m.type = 'user' order by m.seq limit 1) \
               from session_v2 s where s.parent_id is null order by s.time_updated desc limit 300";
    let Ok(mut query) = db.prepare(sql) else { return Vec::new() };
    let rows = query.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<String>>(3)?))
    });
    let Ok(rows) = rows else { return Vec::new() };
    rows.flatten()
        .filter(|(_, directory, _, _)| norm(Path::new(directory)) == norm(root))
        .filter_map(|(id, _, updated, first)| {
            let first = first?;
            if helper(&first) {
                return None;
            }
            let title = title_from(serde_json::from_str::<Value>(&first).ok()?["text"].as_str()?)?;
            let at = SystemTime::UNIX_EPOCH + Duration::from_millis(updated.try_into().ok()?);
            Some(PastChat { agent: "OpenCode", id, title, at, path: database.clone(), saved: false, ids: Vec::new() })
        })
        .take(20)
        .collect()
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

    #[test]
    fn saved_team_chat_comes_back_once() {
        use crate::talk::{Item, Seat, Talk};
        let root = std::env::temp_dir().join(format!("larp-project-{}", std::process::id()));
        let seat = || Seat::new("OpenCode", Path::new("x"), None, None);
        {
            let mut talk = Talk::new(&root, seat());
            talk.seats.push(Seat::new("Claude Code", Path::new("x"), None, None));
            talk.resume("ses_leader", vec![Item::User("zrób symulator".into()), Item::Text("robię".into())]);
            talk.title = "zrób symulator".into();
            talk.touch();
        } // zamknięcie czatu zapisuje go
        let chats = scan(&root, &mut Cache::new());
        assert_eq!(chats.len(), 1);
        assert!(chats[0].saved && chats[0].title == "zrób symulator");
        let saved = store::load(&chats[0].path).unwrap();
        let talk = Talk::restore(&root, saved, vec![seat(), seat()]).unwrap();
        assert!(talk.log.len() == 2 && talk.seats.len() == 2 && talk.holds("ses_leader"));
        let _ = std::fs::remove_dir_all(store::dir());
    }

    /// Co lista pokaże dla folderu z `LARP_ROOT` i ile wpisów ma każda rozmowa.
    #[test]
    #[ignore]
    fn shows_chats_of_a_folder() {
        let root = PathBuf::from(std::env::var("LARP_ROOT").unwrap());
        for chat in scan(&root, &mut Cache::new()).iter().filter(|c| !c.saved) {
            let items = crate::talk::history(chat.agent, &chat.path, &chat.id);
            println!("{} | {} | {} wpisów", chat.agent, chat.title, items.len());
        }
    }

    /// Prawdziwe logi z tego komputera: folder wyżej ma rozmowy, mają tytuły i nic się nie wywraca.
    #[test]
    fn lists_local_chats() {
        let parent = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let chats = scan(parent, &mut Cache::new());
        println!("rozmowy: {}", chats.len());
        for chat in chats.iter().filter(|c| !c.saved).take(5) {
            let items = crate::talk::history(chat.agent, &chat.path, &chat.id);
            println!("{}: {} wpisów w czacie", chat.agent, items.len());
            assert!(!items.is_empty(), "pusta historia: {}", chat.path.display());
        }
        assert!(chats.iter().all(|c| !c.title.is_empty() && !c.id.is_empty()));
    }
}
