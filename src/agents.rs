//! Wykrywanie narzędzi AI zainstalowanych na komputerze i ich modeli.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Agent {
    pub name: &'static str,
    pub exe: PathBuf,
    /// Flaga wyboru modelu (np. `--model`).
    pub model_flag: &'static str,
    /// Lista modeli; OpenCode uzupełnia ją w tle.
    pub models: Arc<Mutex<Vec<String>>>,
    /// Wybrany model, `None` = domyślny narzędzia.
    pub selected: Option<String>,
    /// Poziom myślenia (Claude Code i Codex), `None` = domyślny.
    pub effort: Option<String>,
}

fn env_dir(name: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_default()
}

fn on_path(file: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(file))
        .find(|p| p.is_file())
}

/// Wszystkie pliki `name` pod `root`, do podanej głębokości.
fn find_below(root: &Path, name: &str, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                find_below(&p, name, depth - 1, out);
            }
        } else if e.file_name().eq_ignore_ascii_case(name) {
            out.push(p);
        }
    }
}

/// Claude Code bywa zainstalowany osobno albo razem z aplikacją Claude.
fn find_claude() -> Option<PathBuf> {
    let home = env_dir("USERPROFILE");
    let local = env_dir("LOCALAPPDATA");
    if let Some(p) = on_path("claude.exe") {
        return Some(p);
    }
    let p = home.join(".local/bin/claude.exe");
    if p.is_file() {
        return Some(p);
    }
    let mut found = Vec::new();
    find_below(&local.join("Claude-Data"), "claude.exe", 4, &mut found);
    find_below(&env_dir("APPDATA").join("Claude/claude-code"), "claude.exe", 2, &mut found);
    if let Ok(packages) = std::fs::read_dir(local.join("Packages")) {
        for p in packages.flatten() {
            if p.file_name().to_string_lossy().starts_with("Claude_") {
                let cache = p.path().join("LocalCache");
                find_below(&cache.join("Roaming/Claude/claude-code"), "claude.exe", 2, &mut found);
                find_below(&cache.join("Local/Claude-Data"), "claude.exe", 4, &mut found);
            }
        }
    }
    // najnowszy plik wygrywa
    found.into_iter().max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

/// Konsolowa wersja Antigravity (`agy`), osobna od okienkowego IDE.
pub fn find_agy() -> Option<PathBuf> {
    let p = env_dir("LOCALAPPDATA").join("agy/bin/agy.exe");
    if p.is_file() {
        Some(p)
    } else {
        on_path("agy.exe")
    }
}

fn codex_models() -> Vec<String> {
    let path = env_dir("USERPROFILE").join(".codex/models_cache.json");
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    json["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| m["slug"].as_str().map(String::from))
        .collect()
}

fn agent(name: &'static str, exe: PathBuf, model_flag: &'static str, models: Vec<String>) -> Agent {
    Agent { name, exe, model_flag, models: Arc::new(Mutex::new(models)), selected: None, effort: None }
}

pub fn detect(ctx: &eframe::egui::Context) -> Vec<Agent> {
    let local = env_dir("LOCALAPPDATA");
    let mut list = Vec::new();

    if let Some(exe) = find_claude() {
        let models = ["opus", "sonnet", "haiku", "fable"].map(String::from).to_vec();
        list.push(agent("Claude Code", exe, "--model", models));
    }

    let codex = local.join("Programs/OpenAI/Codex/bin/codex.exe");
    if let Some(exe) = codex.is_file().then_some(codex).or_else(|| on_path("codex.exe")) {
        list.push(agent("Codex", exe, "--model", codex_models()));
    }

    let opencode = local.join("Programs/ai.opencode.desktop/resources/opencode-cli.exe");
    if let Some(exe) = opencode.is_file().then_some(opencode).or_else(|| on_path("opencode.exe")) {
        let a = agent("OpenCode", exe.clone(), "--model", Vec::new());
        let models = a.models.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut cmd = Command::new(exe);
            cmd.arg("models");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000); // bez okienka konsoli
            }
            if let Ok(out) = cmd.output() {
                *models.lock().unwrap() = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|l| l.contains('/') && !l.contains(' '))
                    .map(String::from)
                    .collect();
                ctx.request_repaint();
            }
        });
        list.push(a);
    }

    if let Some(exe) = find_agy() {
        list.push(agent("Antigravity", exe, "--model", Vec::new()));
    }

    if let Some(exe) = on_path("gemini.cmd") {
        list.push(agent("Gemini", exe, "--model", Vec::new()));
    }

    let shell = on_path("pwsh.exe")
        .or_else(|| on_path("powershell.exe"))
        .unwrap_or_else(|| PathBuf::from("cmd.exe"));
    list.push(agent("PowerShell", shell, "", Vec::new()));
    list
}
