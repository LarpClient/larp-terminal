//! Błędy w kodzie: JSON sprawdzamy sami, Pythona i JavaScript ich własnymi narzędziami,
//! a Rusta `cargo check` na życzenie (bo uruchamia skrypty budowania projektu).

use eframe::egui;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub path: PathBuf,
    /// Linia od zera.
    pub line: usize,
    pub message: String,
    pub error: bool,
}

#[derive(Default)]
pub struct Checker {
    pub found: Arc<Mutex<Vec<Problem>>>,
    busy: Arc<AtomicBool>,
}

fn run(program: &str, args: &[&str], cwd: &Path) -> Option<(bool, String, String)> {
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    Some((out.status.success(), text(&out.stdout), text(&out.stderr)))
}

fn problem(path: &Path, line: usize, message: impl Into<String>) -> Problem {
    Problem { path: path.into(), line, message: message.into(), error: true }
}

fn check_json(path: &Path, text: &str) -> Vec<Problem> {
    // pliki ustawień VS Code i TypeScriptu dopuszczają komentarze
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    if name.starts_with("tsconfig") || path.to_string_lossy().contains(".vscode") {
        return Vec::new();
    }
    match serde_json::from_str::<serde::de::IgnoredAny>(text.trim_start_matches('\u{feff}')) {
        Ok(_) => Vec::new(),
        Err(e) => vec![problem(path, e.line().saturating_sub(1), e.to_string())],
    }
}

/// Ostatnia linia „plik:numer” i ostatni komunikat z wyjścia Pythona albo Node.
fn parse_script(path: &Path, output: &str) -> Vec<Problem> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let line = output.lines().filter(|l| l.contains(&name)).find_map(|l| {
        let after = l.split_once("line ").map(|x| x.1).or_else(|| l.rsplit_once(&format!("{name}:")).map(|x| x.1))?;
        after.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<usize>().ok()
    });
    let message = output.lines().find(|l| l.contains("Error:")).unwrap_or("Błąd składni").trim();
    vec![problem(path, line.unwrap_or(1).saturating_sub(1), message)]
}

/// Jeden plik po zapisaniu. Żadne z tych sprawdzeń nie uruchamia kodu z pliku.
fn check_file(path: &Path) -> Vec<Problem> {
    let Some(dir) = path.parent() else { return Vec::new() };
    let file = path.to_string_lossy();
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let result = match extension.as_str() {
        "json" => return std::fs::read_to_string(path).map(|t| check_json(path, &t)).unwrap_or_default(),
        "py" => {
            let script = "import ast,sys;ast.parse(open(sys.argv[1],'rb').read(),sys.argv[1])";
            // -I: nie wczytuj nic z folderu projektu
            run("python", &["-I", "-c", script, &file], dir)
        }
        "js" | "cjs" | "mjs" => run("node", &["--check", &file], dir),
        _ => None,
    };
    match result {
        Some((false, _, error)) if error.contains("Error") => parse_script(path, &error),
        _ => Vec::new(),
    }
}

/// Wynik `cargo check --message-format=json`.
fn parse_cargo(root: &Path, output: &str) -> Vec<Problem> {
    let mut out = Vec::new();
    for line in output.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let m = &v["message"];
        let level = m["level"].as_str().unwrap_or_default();
        if v["reason"] != "compiler-message" || !matches!(level, "error" | "warning") {
            continue;
        }
        let Some(span) = m["spans"].as_array().and_then(|s| s.iter().find(|s| s["is_primary"] == true)) else { continue };
        let mut path = root.to_path_buf();
        path.extend(span["file_name"].as_str().unwrap_or_default().split(['/', '\\']));
        let item = Problem {
            path,
            line: span["line_start"].as_u64().unwrap_or(1).saturating_sub(1) as usize,
            message: m["message"].as_str().unwrap_or_default().to_string(),
            error: level == "error",
        };
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out.sort_by_key(|p| !p.error);
    out
}

impl Checker {
    /// Po zapisaniu albo otwarciu pliku.
    pub fn file(&self, ctx: &egui::Context, path: PathBuf) {
        let (ctx, found) = (ctx.clone(), self.found.clone());
        std::thread::spawn(move || {
            let new = check_file(&path);
            let mut all = found.lock().unwrap();
            let changed = !new.is_empty() || all.iter().any(|p| p.path == path);
            all.retain(|p| p.path != path);
            all.extend(new);
            drop(all);
            if changed {
                ctx.request_repaint();
            }
        });
    }

    /// Cały projekt w Ruście; `false`, gdy nie ma czego sprawdzać.
    pub fn project(&self, ctx: &egui::Context, root: PathBuf) -> bool {
        if !root.join("Cargo.toml").is_file() || self.busy.swap(true, Ordering::Relaxed) {
            return false;
        }
        let (ctx, found, busy) = (ctx.clone(), self.found.clone(), self.busy.clone());
        std::thread::spawn(move || {
            let result = run("cargo", &["check", "--message-format=json"], &root);
            let new = match result {
                Some((ok, out, err)) => {
                    let parsed = parse_cargo(&root, &out);
                    // błąd, który nie wskazuje linii (np. zła zależność), też pokazujemy
                    if !ok && !parsed.iter().any(|p| p.error) {
                        let why = err.lines().find(|l| l.starts_with("error")).unwrap_or("cargo check się nie udał");
                        vec![problem(&root.join("Cargo.toml"), 0, why)]
                    } else {
                        parsed
                    }
                }
                None => vec![problem(&root.join("Cargo.toml"), 0, "Nie znalazłem cargo na tym komputerze.")],
            };
            *found.lock().unwrap() = new;
            busy.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_problems_and_their_lines() {
        assert!(check_json(Path::new("a.json"), "{\"a\": 1}").is_empty());
        assert_eq!(check_json(Path::new("a.json"), "{\n \"a\": ,\n}")[0].line, 1);
        let python = "Traceback\n  File \"<string>\", line 1, in <module>\n  File \"C:\\x\\a.py\", line 7\n    def (\nSyntaxError: invalid syntax";
        let found = parse_script(Path::new("C:\\x\\a.py"), python);
        assert_eq!((found[0].line, found[0].message.as_str()), (6, "SyntaxError: invalid syntax"));
        let node = "C:\\x\\b.js:3\n  }\n  ^\n\nSyntaxError: Unexpected token '}'";
        assert_eq!(parse_script(Path::new("C:\\x\\b.js"), node)[0].line, 2);
        let cargo = r#"{"reason":"compiler-message","message":{"level":"warning","message":"w","spans":[{"is_primary":true,"file_name":"src/a.rs","line_start":2}]}}
{"reason":"compiler-message","message":{"level":"error","message":"e","spans":[{"is_primary":true,"file_name":"src/a.rs","line_start":5}]}}
{"reason":"build-finished","success":false}"#;
        let found = parse_cargo(Path::new("P"), cargo);
        assert_eq!(found.len(), 2);
        assert!(found[0].error && found[0].line == 4);
    }
}
