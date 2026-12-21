//! Wykrywanie, gdzie użytkownik jest już zalogowany. Sprawdzamy tylko, czy login istnieje;
//! żadnych tokenów ani haseł nie czytamy do wyświetlenia ani nie zapisujemy.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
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
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

impl Auth {
    pub fn start(ctx: &eframe::egui::Context, claude: Option<PathBuf>) -> Self {
        let logins = Arc::new(Mutex::new(Logins::default()));
        let shared = logins.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // uruchamianie claude.exe jest drogie, więc tylko po zmianie logowania
            let mut seen: Option<(Option<SystemTime>, Login)> = None;
            loop {
                let mut next = HashMap::new();
                if let Some(exe) = &claude {
                    let stamp = std::fs::metadata(home().join(".claude/.credentials.json"))
                        .and_then(|m| m.modified())
                        .ok();
                    let login = match &seen {
                        Some((old, login)) if *old == stamp => login.clone(),
                        _ => claude_login(exe),
                    };
                    seen = Some((stamp, login.clone()));
                    next.insert("Claude Code", login);
                }
                next.insert("Codex", codex_login());
                next.insert("OpenCode", opencode_login());
                *shared.lock().unwrap() = Logins(next);
                ctx.request_repaint();
                std::thread::sleep(Duration::from_secs(60));
            }
        });
        Self { logins }
    }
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
