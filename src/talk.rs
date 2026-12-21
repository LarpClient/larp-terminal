//! Rozmowa jako zwykły czat: asystent działa w tle i oddaje zdarzenia w JSON,
//! a my zbieramy z nich wiadomości, czynności i pytania o zgodę.

use crate::settings;
use eframe::egui;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Narzędzia, z którymi umiemy rozmawiać bez terminala.
pub fn supports(agent: &str) -> bool {
    matches!(agent, "Claude Code" | "Codex" | "OpenCode")
}

#[derive(Clone, Copy, PartialEq)]
pub enum Outcome {
    Running,
    Done,
    Failed,
}

pub struct Tool {
    pub id: String,
    /// Krótko i po ludzku, np. „Czyta plik”.
    pub title: String,
    /// Czego dotyczy: ścieżka, polecenie, szukany tekst.
    pub detail: String,
    pub output: String,
    /// (było, jest) przy edycji pliku.
    pub change: Option<(String, String)>,
    pub outcome: Outcome,
}

pub enum Item {
    User(String),
    Text(String),
    Thought(String),
    Tool(Tool),
    Note(String),
}

pub struct Question {
    pub text: String,
    pub options: Vec<(String, String)>,
    pub many: bool,
    pub chosen: Vec<usize>,
}

/// Asystent czeka na decyzję użytkownika.
pub struct Ask {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub change: Option<(String, String)>,
    input: Value,
    /// Niepuste, gdy to pytanie z odpowiedziami do wyboru.
    pub questions: Vec<Question>,
}

#[derive(Default)]
pub struct State {
    pub items: Vec<Item>,
    pub asks: Vec<Ask>,
    /// Od kiedy trwa odpowiedź; `None`, gdy asystent czeka na nas.
    pub since: Option<Instant>,
    session: Option<String>,
    /// Numer działającego procesu; wątki starszych nic już nie zmieniają.
    generation: u64,
    /// Czy w tej odpowiedzi przyszły kawałki tekstu na żywo.
    streamed: HashSet<String>,
    message: String,
    finished: bool,
    errors: VecDeque<String>,
}

impl State {
    fn note(&mut self, text: impl Into<String>) {
        self.items.push(Item::Note(text.into()));
    }

    fn end_turn(&mut self) {
        if let Some(since) = self.since.take() {
            self.finished = since.elapsed() > Duration::from_secs(8);
        }
        self.asks.clear();
        for item in &mut self.items {
            if let Item::Tool(t) = item
                && t.outcome == Outcome::Running
            {
                t.outcome = Outcome::Done;
            }
        }
    }

    fn append(&mut self, thought: bool, delta: &str) {
        match self.items.last_mut() {
            Some(Item::Text(t)) if !thought => t.push_str(delta),
            Some(Item::Thought(t)) if thought => t.push_str(delta),
            _ if thought => self.items.push(Item::Thought(delta.into())),
            _ => self.items.push(Item::Text(delta.into())),
        }
    }

    fn tool(&mut self, id: &str) -> Option<&mut Tool> {
        self.items.iter_mut().rev().find_map(|i| match i {
            Item::Tool(t) if t.id == id => Some(t),
            _ => None,
        })
    }

    /// Dodaje czynność albo aktualizuje tę o tym samym numerze.
    fn put_tool(&mut self, tool: Tool) {
        match self.tool(&tool.id) {
            Some(old) => *old = tool,
            None => self.items.push(Item::Tool(tool)),
        }
    }
}

fn clip(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if out.len() < text.len() {
        out.push_str("\n…");
    }
    out
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Nazwa narzędzia i jego argumenty po ludzku.
fn describe(name: &str, input: &Value) -> (String, String, Option<(String, String)>) {
    let get = |keys: &[&str]| keys.iter().find_map(|k| input[*k].as_str()).unwrap_or_default().to_string();
    let path = get(&["file_path", "filePath", "path", "notebook_path"]);
    let (title, detail) = match name.to_ascii_lowercase().as_str() {
        "read" => ("Czyta plik", path.clone()),
        "write" => ("Zapisuje plik", path.clone()),
        "edit" | "multiedit" | "notebookedit" | "patch" | "apply_patch" => ("Zmienia plik", path.clone()),
        "bash" | "powershell" | "shell" | "shell_command" | "exec_command" => {
            ("Uruchamia polecenie", get(&["command", "cmd"]))
        }
        "grep" | "glob" => ("Przeszukuje projekt", get(&["pattern", "query"])),
        "websearch" => ("Szuka w internecie", get(&["query"])),
        "webfetch" => ("Otwiera stronę", get(&["url"])),
        "task" | "agent" => ("Daje zadanie pomocnikowi", get(&["description", "prompt"])),
        "todowrite" | "update_plan" => ("Planuje", String::new()),
        "exitplanmode" => ("Pokazuje plan", get(&["plan"])),
        _ => (name, get(&["description", "command", "query", "url", "path"])),
    };
    let old = get(&["old_string", "oldString"]);
    let new = get(&["new_string", "newString", "content"]);
    let change = (!old.is_empty() || !new.is_empty()).then(|| (clip(&old, 4000), clip(&new, 4000)));
    (title.to_string(), detail, change)
}

fn tool_from(id: &str, name: &str, input: &Value) -> Tool {
    let (title, detail, change) = describe(name, input);
    Tool { id: id.into(), title, detail, change, output: String::new(), outcome: Outcome::Running }
}

/// Claude Code daje limity w trakcie odpowiedzi; zapisujemy je dla pasków limitów.
fn save_limits(info: &Value) {
    let mut out = serde_json::Map::new();
    for key in ["five_hour", "seven_day"] {
        let w = &info["unifiedWindows"][key];
        if let Some(used) = w["utilization"].as_f64() {
            out.insert(key.into(), json!({ "used_percentage": used * 100.0, "resets_at": w["resetsAt"] }));
        }
    }
    if !out.is_empty() {
        let _ = std::fs::write(settings::file("limits"), Value::Object(out).to_string());
    }
}

fn claude_event(s: &mut State, v: &Value, stdin: &Mutex<ChildStdin>) {
    // wiadomości pomocników (podzadań) nie mieszamy z rozmową
    let nested = !v["parent_tool_use_id"].is_null();
    match v["type"].as_str().unwrap_or_default() {
        "system" if v["subtype"] == "init" => s.session = v["session_id"].as_str().map(String::from),
        "stream_event" if !nested => {
            let e = &v["event"];
            if e["type"] == "message_start" {
                s.message = e["message"]["id"].as_str().unwrap_or_default().into();
            } else if e["type"] == "content_block_start" && e["content_block"]["type"] == "text" {
                s.items.push(Item::Text(String::new()));
            } else if e["type"] == "content_block_delta" {
                if let Some(text) = e["delta"]["text"].as_str() {
                    s.streamed.insert(s.message.clone());
                    s.append(false, text);
                } else if let Some(text) = e["delta"]["thinking"].as_str()
                    && !text.is_empty()
                {
                    s.append(true, text);
                }
            }
        }
        "assistant" if !nested => {
            let live = s.streamed.contains(v["message"]["id"].as_str().unwrap_or_default());
            for part in v["message"]["content"].as_array().into_iter().flatten() {
                match part["type"].as_str() {
                    Some("text") if !live => s.append(false, part["text"].as_str().unwrap_or_default()),
                    Some("tool_use") if part["name"] != "AskUserQuestion" => {
                        let tool = tool_from(
                            part["id"].as_str().unwrap_or_default(),
                            part["name"].as_str().unwrap_or_default(),
                            &part["input"],
                        );
                        s.put_tool(tool);
                    }
                    _ => {}
                }
            }
        }
        "user" if !nested => {
            for part in v["message"]["content"].as_array().into_iter().flatten() {
                if part["type"] != "tool_result" {
                    continue;
                }
                if let Some(t) = s.tool(part["tool_use_id"].as_str().unwrap_or_default()) {
                    t.output = clip(&text_of(&part["content"]), 6000);
                    t.outcome = if part["is_error"] == true { Outcome::Failed } else { Outcome::Done };
                }
            }
        }
        "control_request" => {
            let id = v["request_id"].as_str().unwrap_or_default().to_string();
            let r = &v["request"];
            if r["subtype"] != "can_use_tool" {
                let reply = json!({ "type": "control_response",
                    "response": { "subtype": "error", "request_id": id, "error": "nieobsługiwane" } });
                write_line(stdin, &reply);
                return;
            }
            let input = r["input"].clone();
            let (title, detail, change) = describe(r["tool_name"].as_str().unwrap_or_default(), &input);
            let questions = if r["tool_name"] == "AskUserQuestion" { questions(&input) } else { Vec::new() };
            s.asks.push(Ask { id, title, detail, change, input, questions });
        }
        "control_cancel_request" => s.asks.retain(|a| v["request_id"] != a.id.as_str()),
        "rate_limit_event" => save_limits(&v["rate_limit_info"]),
        "result" => {
            if v["is_error"] == true {
                let text = v["result"].as_str().map(String::from).unwrap_or_else(|| text_of(&v["errors"]));
                s.note(if text.is_empty() { "Odpowiedź przerwana błędem.".into() } else { text });
            }
            s.end_turn();
        }
        _ => {}
    }
}

fn questions(input: &Value) -> Vec<Question> {
    input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|q| Question {
            text: q["question"].as_str().unwrap_or_default().into(),
            options: q["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| {
                    let get = |k: &str| o[k].as_str().unwrap_or_default().to_string();
                    (get("label"), get("description"))
                })
                .collect(),
            many: q["multiSelect"] == true,
            chosen: Vec::new(),
        })
        .collect()
}

fn codex_event(s: &mut State, v: &Value) {
    match v["type"].as_str().unwrap_or_default() {
        "thread.started" => s.session = v["thread_id"].as_str().map(String::from),
        "item.started" | "item.updated" | "item.completed" => {
            let done = v["type"] == "item.completed";
            let item = &v["item"];
            let get = |k: &str| item[k].as_str().unwrap_or_default().to_string();
            // numery Codexa zaczynają się od zera w każdej odpowiedzi
            let id = format!("{}-{}", s.generation, get("id"));
            let failed = item["status"] == "failed" || item["exit_code"].as_i64().is_some_and(|c| c != 0);
            let outcome = match (done, failed) {
                (false, _) => Outcome::Running,
                (true, true) => Outcome::Failed,
                (true, false) => Outcome::Done,
            };
            let tool = |title: &str, detail: String, output: String| Tool {
                id: id.clone(),
                title: title.into(),
                detail,
                output: clip(&output, 6000),
                change: None,
                outcome,
            };
            match item["type"].as_str().unwrap_or_default() {
                "agent_message" if done => s.items.push(Item::Text(get("text"))),
                "reasoning" if done => s.items.push(Item::Thought(get("text"))),
                "command_execution" => {
                    s.put_tool(tool("Uruchamia polecenie", get("command"), get("aggregated_output")))
                }
                "file_change" => {
                    let list: Vec<String> = item["changes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| {
                            let kind = match c["kind"].as_str() {
                                Some("add") => "nowy",
                                Some("delete") => "usunięty",
                                _ => "zmieniony",
                            };
                            format!("{} ({kind})", c["path"].as_str().unwrap_or_default())
                        })
                        .collect();
                    s.put_tool(tool("Zmienia pliki", list.join(", "), String::new()));
                }
                "mcp_tool_call" => s.put_tool(tool(&get("tool"), get("server"), String::new())),
                "web_search" => s.put_tool(tool("Szuka w internecie", get("query"), String::new())),
                "error" if done => s.note(get("message")),
                _ => {}
            }
        }
        "turn.completed" => s.end_turn(),
        "turn.failed" => {
            s.note(v["error"]["message"].as_str().unwrap_or("Odpowiedź przerwana błędem."));
            s.end_turn();
        }
        "error" => s.note(v["message"].as_str().unwrap_or("Błąd Codexa.")),
        _ => {}
    }
}

fn opencode_event(s: &mut State, v: &Value) {
    if let Some(id) = v["sessionID"].as_str() {
        s.session = Some(id.into());
    }
    let part = &v["part"];
    match v["type"].as_str().unwrap_or_default() {
        "text" => s.items.push(Item::Text(part["text"].as_str().unwrap_or_default().into())),
        "reasoning" => s.items.push(Item::Thought(part["text"].as_str().unwrap_or_default().into())),
        "tool_use" => {
            let state = &part["state"];
            let mut tool = tool_from(
                part["id"].as_str().unwrap_or_default(),
                part["tool"].as_str().unwrap_or_default(),
                &state["input"],
            );
            tool.output = clip(state["output"].as_str().or(state["error"].as_str()).unwrap_or_default(), 6000);
            tool.outcome = match state["status"].as_str() {
                Some("error") => Outcome::Failed,
                Some("completed") => Outcome::Done,
                _ => Outcome::Running,
            };
            s.put_tool(tool);
        }
        "error" => {
            let e = &v["error"];
            let text = e["data"]["message"].as_str().or(e["message"].as_str()).map(String::from);
            s.note(text.unwrap_or_else(|| e.to_string()));
        }
        _ => {}
    }
}

fn write_line(stdin: &Mutex<ChildStdin>, value: &Value) {
    let mut w = stdin.lock().unwrap();
    let _ = writeln!(w, "{value}");
    let _ = w.flush();
}

fn hidden(mut cmd: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // bez okienka konsoli
    }
    cmd
}

struct Process {
    child: Child,
    stdin: Option<Arc<Mutex<ChildStdin>>>,
    /// Ustawienia, z którymi wystartował; po ich zmianie startujemy od nowa.
    setup: (Option<String>, Option<String>, String),
}

impl Process {
    /// Kończy asystenta razem z tym, co sam uruchomił.
    fn kill(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let mut cmd = hidden(Command::new("taskkill"));
            cmd.args(["/T", "/F", "/PID", &self.child.id().to_string()]);
            let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status();
            let _ = self.child.kill();
        }
    }
}

pub struct Talk {
    pub state: Arc<Mutex<State>>,
    agent: String,
    exe: PathBuf,
    cwd: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Tryb zgód Claude'a: `manual`, `acceptEdits` albo `plan`.
    pub permission: String,
    /// Tekst w polu pod rozmową.
    pub input: String,
    process: Option<Process>,
    queue: VecDeque<String>,
}

impl Drop for Talk {
    fn drop(&mut self) {
        if let Some(p) = &mut self.process {
            p.kill();
        }
    }
}

impl Talk {
    pub fn new(agent: &str, exe: &Path, cwd: &Path) -> Self {
        Self {
            state: Arc::default(),
            agent: agent.into(),
            exe: exe.into(),
            cwd: cwd.into(),
            model: None,
            effort: None,
            permission: "manual".into(),
            input: String::new(),
            process: None,
            queue: VecDeque::new(),
        }
    }

    /// Wznowiona rozmowa: numer sesji i to, co już w niej padło.
    pub fn resume(&mut self, id: &str, history: Vec<Item>) {
        let mut s = self.state.lock().unwrap();
        s.session = Some(id.into());
        s.items = history;
    }

    pub fn busy(&self) -> bool {
        self.state.lock().unwrap().since.is_some()
    }

    pub fn just_finished(&mut self) -> bool {
        std::mem::take(&mut self.state.lock().unwrap().finished)
    }

    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// Wysyła teraz, a w trakcie odpowiedzi ustawia w kolejce.
    pub fn send(&mut self, ctx: &egui::Context, text: String) {
        self.queue.push_back(text);
        self.pump(ctx);
    }

    pub fn pump(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let Some(text) = self.queue.pop_front() else { return };
        {
            let mut s = self.state.lock().unwrap();
            s.items.push(Item::User(text.clone()));
            s.since = Some(Instant::now());
            s.streamed.clear();
        }
        if let Err(e) = self.deliver(ctx, &text) {
            let mut s = self.state.lock().unwrap();
            s.note(format!("Nie udało się uruchomić {}: {e}", self.agent));
            s.end_turn();
        }
    }

    pub fn stop(&mut self) {
        self.queue.clear();
        let mut s = self.state.lock().unwrap();
        s.generation += 1;
        if s.since.is_some() {
            s.note("Zatrzymane.");
        }
        s.end_turn();
        s.finished = false;
        drop(s);
        if let Some(mut p) = self.process.take() {
            p.kill();
        }
    }

    /// Odpowiedź na pytanie o zgodę.
    pub fn answer(&mut self, id: &str, allow: bool) {
        let mut s = self.state.lock().unwrap();
        let Some(i) = s.asks.iter().position(|a| a.id == id) else { return };
        let ask = s.asks.remove(i);
        drop(s);
        let response = if allow {
            let mut input = ask.input;
            if !ask.questions.is_empty() {
                let answers: serde_json::Map<String, Value> = ask
                    .questions
                    .iter()
                    .map(|q| {
                        let picked: Vec<&str> = q.chosen.iter().map(|i| q.options[*i].0.as_str()).collect();
                        (q.text.clone(), Value::String(picked.join(", ")))
                    })
                    .collect();
                input["answers"] = Value::Object(answers);
            }
            json!({ "behavior": "allow", "updatedInput": input })
        } else {
            json!({ "behavior": "deny", "message": "Użytkownik się nie zgodził." })
        };
        if let Some(stdin) = self.process.as_ref().and_then(|p| p.stdin.as_ref()) {
            let reply = json!({ "type": "control_response",
                "response": { "subtype": "success", "request_id": ask.id, "response": response } });
            write_line(stdin, &reply);
        }
    }

    fn command(&self, text: &str) -> Command {
        let session = self.state.lock().unwrap().session.clone();
        let mut args: Vec<String> = Vec::new();
        let mut add = |list: &[&str]| args.extend(list.iter().map(|s| s.to_string()));
        match self.agent.as_str() {
            "Claude Code" => {
                add(&["-p", "--verbose", "--include-partial-messages"]);
                add(&["--input-format", "stream-json", "--output-format", "stream-json"]);
                add(&["--permission-prompt-tool", "stdio", "--permission-mode", &self.permission]);
                if let Some(id) = &session {
                    add(&["--resume", id]);
                }
                if let Some(m) = &self.model {
                    add(&["--model", m]);
                }
                if let Some(e) = &self.effort {
                    add(&["--effort", e]);
                }
            }
            "Codex" => {
                add(&["exec"]);
                if session.is_some() {
                    add(&["resume"]);
                }
                // Codex w tym trybie nie pyta o zgodę: zmienia pliki tylko w projekcie
                add(&["--json", "--skip-git-repo-check", "-c", "sandbox_mode=\"workspace-write\""]);
                if let Some(m) = &self.model {
                    add(&["--model", m]);
                }
                if let Some(e) = &self.effort {
                    add(&["-c", &format!("model_reasoning_effort={e}")]);
                }
                if let Some(id) = &session {
                    add(&[id]);
                }
                add(&["-"]);
            }
            _ => {
                add(&["run", "--format", "json", "--thinking"]);
                if let Some(id) = &session {
                    add(&["--session", id]);
                }
                if let Some(m) = &self.model {
                    add(&["--model", m]);
                }
                add(&["--", text]);
            }
        }
        let mut cmd = hidden(Command::new(&self.exe));
        cmd.args(args).current_dir(&self.cwd);
        // Gdy aplikację odpalono z innej sesji AI, jej zmienne mylą nowe narzędzie.
        for (key, _) in std::env::vars() {
            if key == "CLAUDECODE" || key.starts_with("CLAUDE_CODE_") || key.starts_with("CLAUDE_AGENT_") {
                cmd.env_remove(key);
            }
        }
        cmd
    }

    fn deliver(&mut self, ctx: &egui::Context, text: &str) -> std::io::Result<()> {
        let claude = self.agent == "Claude Code";
        let message = json!({ "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": text }] } });
        let setup = (self.model.clone(), self.effort.clone(), self.permission.clone());
        // Claude czeka na kolejne wiadomości, więc ten sam proces obsługuje całą rozmowę
        if claude
            && let Some(p) = &mut self.process
            && p.setup == setup
            && matches!(p.child.try_wait(), Ok(None))
            && let Some(stdin) = &p.stdin
        {
            write_line(stdin, &message);
            return Ok(());
        }
        if let Some(mut old) = self.process.take() {
            self.state.lock().unwrap().generation += 1;
            old.kill();
        }

        let mut cmd = self.command(text);
        let input = if self.agent == "OpenCode" { Stdio::null() } else { Stdio::piped() };
        let mut child = cmd.stdin(input).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let stdin = child.stdin.take().map(|s| Arc::new(Mutex::new(s)));
        let stdin = match (claude, stdin) {
            (true, Some(pipe)) => {
                write_line(&pipe, &message);
                Some(pipe)
            }
            (false, Some(pipe)) => {
                // Codex dostaje polecenie na wejściu i koniec danych
                let _ = pipe.lock().unwrap().write_all(text.as_bytes());
                None
            }
            _ => None,
        };
        let generation = {
            let mut s = self.state.lock().unwrap();
            s.generation += 1;
            s.errors.clear();
            s.generation
        };
        let stderr = child.stderr.take();
        let errors = stderr.map(|pipe| {
            let state = self.state.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    let mut s = state.lock().unwrap();
                    if s.generation == generation && !line.trim().is_empty() {
                        s.errors.push_back(line);
                        if s.errors.len() > 8 {
                            s.errors.pop_front();
                        }
                    }
                }
            })
        });
        let stdout = child.stdout.take();
        let state = self.state.clone();
        let agent = self.agent.clone();
        let pipe = stdin.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Some(out) = stdout {
                read_events(out, &state, generation, &agent, pipe.as_deref(), &ctx);
            }
            if let Some(thread) = errors {
                let _ = thread.join();
            }
            let mut s = state.lock().unwrap();
            if s.generation == generation && s.since.is_some() {
                // OpenCode kończy odpowiedź zamknięciem programu; u reszty to znak błędu
                let answered = matches!(s.items.last(), Some(Item::Text(_) | Item::Tool(_) | Item::Note(_)));
                if agent != "OpenCode" || !answered {
                    let why: Vec<String> = s.errors.iter().cloned().collect();
                    let why = if why.is_empty() { "Asystent zakończył się bez odpowiedzi.".into() } else { why.join("\n") };
                    s.note(why);
                }
                s.end_turn();
            }
            drop(s);
            ctx.request_repaint();
        });
        self.process = Some(Process { child, stdin, setup });
        Ok(())
    }
}

fn read_events(
    out: impl Read,
    state: &Mutex<State>,
    generation: u64,
    agent: &str,
    stdin: Option<&Mutex<ChildStdin>>,
    ctx: &egui::Context,
) {
    for line in BufReader::new(out).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let mut s = state.lock().unwrap();
        if s.generation != generation {
            return;
        }
        match (agent, stdin) {
            ("Claude Code", Some(pipe)) => claude_event(&mut s, &v, pipe),
            ("Codex", _) => codex_event(&mut s, &v),
            _ => opencode_event(&mut s, &v),
        }
        drop(s);
        ctx.request_repaint();
    }
}

/// Wcześniejsza rozmowa z pliku na dysku, żeby po wznowieniu było widać, o czym była.
pub fn history(agent: &str, path: &Path) -> Vec<Item> {
    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    let mut s = State::default();
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if agent == "Codex" {
            codex_line(&mut s, &v);
        } else {
            claude_line(&mut s, &v);
        }
        if s.items.len() > 600 {
            s.items.drain(..200);
        }
    }
    s.end_turn();
    s.items
}

/// Wpisy techniczne (`<...>`) to nie są słowa użytkownika.
fn said(s: &mut State, text: &str) {
    let text = text.trim();
    if !text.is_empty() && !text.starts_with('<') {
        s.items.push(Item::User(clip(text, 6000)));
    }
}

fn claude_line(s: &mut State, v: &Value) {
    if v["isSidechain"] == true || v["isMeta"] == true {
        return;
    }
    let content = &v["message"]["content"];
    match v["type"].as_str() {
        Some("user") => {
            if let Some(text) = content.as_str() {
                said(s, text);
            }
            for part in content.as_array().into_iter().flatten() {
                if part["type"] == "text" {
                    said(s, part["text"].as_str().unwrap_or_default());
                } else if part["type"] == "tool_result"
                    && let Some(t) = s.tool(part["tool_use_id"].as_str().unwrap_or_default())
                {
                    t.output = clip(&text_of(&part["content"]), 6000);
                    t.outcome = if part["is_error"] == true { Outcome::Failed } else { Outcome::Done };
                }
            }
        }
        Some("assistant") => {
            for part in content.as_array().into_iter().flatten() {
                match part["type"].as_str() {
                    Some("text") => s.items.push(Item::Text(part["text"].as_str().unwrap_or_default().into())),
                    Some("tool_use") => s.put_tool(tool_from(
                        part["id"].as_str().unwrap_or_default(),
                        part["name"].as_str().unwrap_or_default(),
                        &part["input"],
                    )),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn codex_line(s: &mut State, v: &Value) {
    let p = &v["payload"];
    let text = p["message"].as_str().unwrap_or_default();
    match p["type"].as_str().unwrap_or_default() {
        "user_message" => said(s, text),
        "agent_message" => s.items.push(Item::Text(text.into())),
        "function_call" | "custom_tool_call" => {
            let raw = p["arguments"].as_str().or(p["input"].as_str()).unwrap_or_default();
            let input = serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!({ "command": raw }));
            let tool =
                tool_from(p["call_id"].as_str().unwrap_or_default(), p["name"].as_str().unwrap_or_default(), &input);
            s.put_tool(tool);
        }
        "function_call_output" | "custom_tool_call_output" => {
            if let Some(t) = s.tool(p["call_id"].as_str().unwrap_or_default()) {
                t.output = clip(&text_of(&p["output"]), 6000);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(events: &[&str], parse: fn(&mut State, &Value)) -> State {
        let mut s = State { since: Some(Instant::now()), ..Default::default() };
        for e in events {
            parse(&mut s, &serde_json::from_str(e).unwrap());
        }
        s
    }

    #[test]
    fn reads_codex_events() {
        let s = run(
            &[
                r#"{"type":"thread.started","thread_id":"abc"}"#,
                r#"{"type":"item.started","item":{"id":"i1","type":"command_execution","command":"dir"}}"#,
                r#"{"type":"item.completed","item":{"id":"i1","type":"command_execution","command":"dir","aggregated_output":"a","exit_code":0}}"#,
                r#"{"type":"item.completed","item":{"id":"i2","type":"agent_message","text":"ok"}}"#,
                r#"{"type":"turn.completed"}"#,
            ],
            codex_event,
        );
        assert_eq!(s.session.as_deref(), Some("abc"));
        assert_eq!(s.items.len(), 2);
        assert!(matches!(&s.items[0], Item::Tool(t) if t.outcome == Outcome::Done && t.output == "a"));
        assert!(s.since.is_none());
    }

    #[test]
    fn reads_opencode_events() {
        let s = run(
            &[
                r#"{"type":"tool_use","sessionID":"ses_1","part":{"id":"p1","tool":"shell","state":{"status":"completed","input":{"command":"echo hi"},"output":"hi"}}}"#,
                r#"{"type":"text","sessionID":"ses_1","part":{"text":"Done."}}"#,
            ],
            opencode_event,
        );
        assert_eq!(s.session.as_deref(), Some("ses_1"));
        assert!(matches!(&s.items[0], Item::Tool(t) if t.detail == "echo hi"));
        assert!(matches!(&s.items[1], Item::Text(t) if t == "Done."));
    }

    /// Prawdziwa rozmowa przez czat z darmowym i tanim modelem (wymaga zalogowanych narzędzi).
    #[test]
    #[ignore]
    fn talks_to_installed_assistants() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("larp-talk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for a in crate::agents::detect(&ctx) {
            if !supports(a.name) {
                continue;
            }
            let mut talk = Talk::new(a.name, &a.exe, &dir);
            talk.model = match a.name {
                "Claude Code" => Some("haiku".into()),
                "OpenCode" => Some("opencode/deepseek-v4.1-flash-free".into()),
                _ => None,
            };
            for (turn, prompt) in ["Remember the word banana. Reply with: ok", "Which word? Reply with that word only."]
                .into_iter()
                .enumerate()
            {
                talk.send(&ctx, prompt.into());
                let start = Instant::now();
                while talk.busy() && start.elapsed() < Duration::from_secs(90) {
                    std::thread::sleep(Duration::from_millis(200));
                }
                let s = talk.state.lock().unwrap();
                let answer: String = s
                    .items
                    .iter()
                    .rev()
                    .find_map(|i| match i {
                        Item::Text(t) | Item::Note(t) => Some(t.clone()),
                        _ => None,
                    })
                    .unwrap_or_default();
                println!("{} tura {}: {answer:?}", a.name, turn + 1);
                if turn == 1 {
                    assert!(answer.to_lowercase().contains("banana"), "{}: {answer}", a.name);
                }
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
