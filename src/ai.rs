//! Jedno pytanie do asystenta bez otwierania rozmowy: „popraw to”, podpowiedzi i pomysły.
//! Asystent nie dostaje narzędzi do zmieniania plików.

use crate::agents::Agent;
use eframe::egui;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

type Answer = Arc<Mutex<Option<Result<String, String>>>>;

pub struct Job {
    answer: Answer,
    child: Arc<Mutex<Option<u32>>>,
    pub since: Instant,
}

fn hidden(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // bez okienka konsoli
    }
}

impl Job {
    /// Gotowa odpowiedź, raz.
    pub fn take(&self) -> Option<Result<String, String>> {
        self.answer.lock().unwrap().take()
    }
}

impl Drop for Job {
    /// Porzucone pytanie nie ma dalej zużywać limitu.
    fn drop(&mut self) {
        if let Some(id) = self.child.lock().unwrap().take() {
            let mut cmd = Command::new("taskkill");
            cmd.args(["/T", "/F", "/PID", &id.to_string()]).stdout(Stdio::null()).stderr(Stdio::null());
            hidden(&mut cmd);
            let _ = cmd.spawn();
        }
    }
}

fn arguments(agent: &str, model: Option<&str>, output: &Path, prompt: &str) -> (Vec<String>, bool) {
    let mut args: Vec<String> = Vec::new();
    let mut add = |list: &[&str]| args.extend(list.iter().map(|s| s.to_string()));
    let on_input = match agent {
        "Claude Code" => {
            add(&["-p", "--output-format", "text", "--no-session-persistence", "--tools", ""]);
            add(&["--strict-mcp-config"]);
            true
        }
        "Codex" => {
            add(&["exec", "--skip-git-repo-check", "--ephemeral", "--sandbox", "read-only"]);
            add(&["--output-last-message", &output.to_string_lossy()]);
            true
        }
        "Antigravity" => {
            add(&["--mode", "plan"]);
            add(&[&format!("--print={prompt}")]);
            false
        }
        _ => {
            add(&["run", "--standalone"]);
            false
        }
    };
    if let Some(m) = model {
        add(&["--model", m]);
    }
    match agent {
        "Codex" => add(&["-"]),
        "OpenCode" => add(&["--", prompt]),
        _ => {}
    }
    (args, on_input)
}

/// `quick`: podpowiedź w trakcie pisania, więc u Claude'a najszybszy model.
pub fn ask(ctx: &egui::Context, agent: &Agent, cwd: &Path, prompt: String, quick: bool) -> Job {
    let answer: Answer = Arc::default();
    let child: Arc<Mutex<Option<u32>>> = Arc::default();
    let (out, running) = (answer.clone(), child.clone());
    let name = agent.name;
    let exe: PathBuf = agent.exe.clone();
    let model = match (quick, name) {
        (true, "Claude Code") => Some("haiku".to_string()),
        _ => agent.selected.clone(),
    };
    let cwd = cwd.to_path_buf();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let file = std::env::temp_dir().join(format!("larp-ask-{}-{:?}.txt", std::process::id(), Instant::now()).replace([':', ' ', '{', '}', ','], ""));
        // argumenty mają ograniczoną długość, wejście nie
        let short: String = prompt.chars().take(24_000).collect();
        let (args, on_input) = arguments(name, model.as_deref(), &file, &short);
        let mut cmd = Command::new(exe);
        cmd.args(args).current_dir(&cwd).env("PWD", &cwd);
        for (key, _) in std::env::vars() {
            if key == "CLAUDECODE" || key.starts_with("CLAUDE_CODE_") || key.starts_with("CLAUDE_AGENT_") {
                cmd.env_remove(key);
            }
        }
        cmd.stdin(if on_input { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        hidden(&mut cmd);
        let result = (|| {
            let mut process = cmd.spawn().map_err(|e| format!("Nie udało się uruchomić {name}: {e}"))?;
            *running.lock().unwrap() = Some(process.id());
            if let Some(mut input) = process.stdin.take() {
                let _ = input.write_all(prompt.as_bytes());
            }
            let done = process.wait_with_output().map_err(|e| e.to_string())?;
            running.lock().unwrap().take();
            let last = std::fs::read_to_string(&file).ok().filter(|t| !t.trim().is_empty());
            let text = last.unwrap_or_else(|| String::from_utf8_lossy(&done.stdout).into_owned());
            if done.status.success() && !text.trim().is_empty() {
                Ok(text)
            } else {
                let error = String::from_utf8_lossy(&done.stderr);
                let why = if error.trim().is_empty() { text } else { error.into_owned() };
                let why: String = why.trim().chars().take(300).collect();
                Err(if why.is_empty() { "Asystent nic nie odpowiedział.".into() } else { why })
            }
        })();
        let _ = std::fs::remove_file(&file);
        *out.lock().unwrap() = Some(result);
        ctx.request_repaint();
    });
    Job { answer, child, since: Instant::now() }
}

/// Sam kod z odpowiedzi: bez płotków ``` i bez gadania dookoła nich.
pub fn code_only(answer: &str) -> String {
    let answer = answer.replace("\r\n", "\n");
    let mut lines = answer.lines();
    if lines.by_ref().any(|l| l.trim_start().starts_with("```")) {
        let block: Vec<&str> = lines.take_while(|l| l.trim_end() != "```").collect();
        return block.join("\n");
    }
    answer.trim_matches('\n').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_fences_and_talk() {
        assert_eq!(code_only("Proszę:\n```rust\n  let a = 1;\n```\nGotowe."), "  let a = 1;");
        assert_eq!(code_only("\n  x\r\n"), "  x");
    }

    #[test]
    fn assistants_get_no_write_access() {
        let out = Path::new("o.txt");
        assert!(arguments("Claude Code", None, out, "p").0.windows(2).any(|w| w == ["--tools", ""]));
        assert!(arguments("Codex", None, out, "p").0.windows(2).any(|w| w == ["--sandbox", "read-only"]));
        assert!(arguments("Antigravity", None, out, "p").0.windows(2).any(|w| w == ["--mode", "plan"]));
    }
}
