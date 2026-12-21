//! Wykrywanie, gdzie użytkownik jest już zalogowany. Sprawdzamy tylko, czy login istnieje;
//! żadnych tokenów ani haseł nie czytamy do wyświetlenia ani nie zapisujemy.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

#[derive(Clone)]
pub struct Login {
    pub logged_in: bool,
    /// Krótki opis, np. "Pro" albo "ChatGPT".
    pub detail: String,
}

#[derive(Clone, Default)]
pub struct Logins(pub HashMap<&'static str, Login>);

pub struct Auth {
    pub logins: Arc<Mutex<Logins>>,
    /// Gdzie leżą narzędzia; zmienia się po doinstalowaniu któregoś.
    exes: Arc<Mutex<HashMap<&'static str, PathBuf>>>,
    now: Arc<AtomicBool>,
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

impl Auth {
    pub fn start(ctx: &eframe::egui::Context, exes: HashMap<&'static str, PathBuf>) -> Self {
        let logins = Arc::new(Mutex::new(Logins::default()));
        let exes = Arc::new(Mutex::new(exes));
        let now = Arc::new(AtomicBool::new(false));
        let (shared, tools, hurry) = (logins.clone(), exes.clone(), now.clone());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // uruchamianie claude.exe i agy.exe jest drogie, więc tylko gdy trzeba
            let mut claude: Option<(Option<SystemTime>, Login)> = None;
            let mut agy: Option<(u32, Login)> = None;
            loop {
                let found = tools.lock().unwrap().clone();
                let asked = hurry.swap(false, Ordering::Relaxed);
                let mut next = HashMap::new();
                if let Some(exe) = found.get("Claude Code") {
                    let stamp = std::fs::metadata(home().join(".claude/.credentials.json"))
                        .and_then(|m| m.modified())
                        .ok();
                    let login = match &claude {
                        Some((old, login)) if *old == stamp && !asked => login.clone(),
                        _ => claude_login(exe),
                    };
                    claude = Some((stamp, login.clone()));
                    next.insert("Claude Code", login);
                }
                if let Some(exe) = found.get("Antigravity") {
                    let login = match &agy {
                        // zalogowanego sprawdzamy rzadko, niezalogowanego co minutę
                        Some((age, login)) if !asked && login.logged_in && *age < 10 => {
                            let login = login.clone();
                            agy = Some((age + 1, login.clone()));
                            login
                        }
                        _ => {
                            let login = agy_login(exe);
                            agy = Some((0, login.clone()));
                            login
                        }
                    };
                    next.insert("Antigravity", login);
                }
                next.insert("Codex", codex_login());
                next.insert("OpenCode", opencode_login());
                *shared.lock().unwrap() = Logins(next);
                ctx.request_repaint();
                for _ in 0..60 {
                    if hurry.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
        Self { logins, exes, now }
    }

    /// Sprawdź od razu, np. po zalogowaniu albo instalacji.
    pub fn refresh(&self, exes: HashMap<&'static str, PathBuf>) {
        *self.exes.lock().unwrap() = exes;
        self.now.store(true, Ordering::Relaxed);
    }
}

fn agy_login(exe: &Path) -> Login {
    let mut cmd = Command::new(exe);
    cmd.args(["login", "--status"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let ok = cmd.output().is_ok_and(|o| o.status.success());
    Login { logged_in: ok, detail: if ok { "Google".into() } else { String::new() } }
}

fn claude_login(exe: &std::path::Path) -> Login {
    let mut cmd = Command::new(exe);
    cmd.args(["auth", "status"]);
    for (key, _) in std::env::vars() {
        if key == "CLAUDECODE" || key.starts_with("CLAUDE_CODE_") || key.starts_with("CLAUDE_AGENT_") {
            cmd.env_remove(key);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // bez okienka konsoli
    }
    let json = cmd
        .output()
        .ok()
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok());
    match json {
        Some(v) if v["loggedIn"] == true => {
            let plan = v["subscriptionType"].as_str().unwrap_or("").to_string();
            let detail = if plan.is_empty() { v["authMethod"].as_str().unwrap_or("").to_string() } else { plan };
            Login { logged_in: true, detail: capitalize(&detail) }
        }
        _ => Login { logged_in: false, detail: String::new() },
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn codex_login() -> Login {
    let text = std::fs::read_to_string(home().join(".codex/auth.json")).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let key = v["OPENAI_API_KEY"].as_str().is_some_and(|k| !k.is_empty());
    let chatgpt = v["tokens"]["access_token"].as_str().is_some_and(|t| !t.is_empty());
    let detail = if chatgpt {
        "ChatGPT"
    } else if key {
        "klucz API"
    } else {
        ""
    };
    Login { logged_in: chatgpt || key, detail: detail.into() }
}

fn opencode_login() -> Login {
    let db = home().join(".local/share/opencode/opencode.db");
    let count = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .ok()
        .and_then(|c| c.query_row("select count(*) from credential", [], |r| r.get::<_, i64>(0)).ok())
        .unwrap_or(0);
    // darmowe modele działają bez logowania
    let detail = if count > 0 { format!("{count} połączone") } else { "darmowe modele".into() };
    Login { logged_in: true, detail }
}
