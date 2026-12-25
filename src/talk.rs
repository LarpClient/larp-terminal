//! Rozmowa jako zwykły czat: asystent działa w tle i oddaje zdarzenia w JSON,
//! a my zbieramy z nich wiadomości, czynności i pytania o zgodę.

use crate::settings;
use crate::store::{self, Saved, SavedSeat};
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Tryb zgód „pełny dostęp”: o nic nie pytają i mogą działać na całym komputerze.
pub const FULL: &str = "full";

/// Narzędzia, z którymi umiemy rozmawiać bez terminala.
pub fn supports(agent: &str) -> bool {
    matches!(agent, "Claude Code" | "Codex" | "OpenCode" | "Antigravity")
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
pub enum Outcome {
    Running,
    Done,
    Failed,
}

#[derive(Serialize, Deserialize, Clone)]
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

#[derive(Serialize, Deserialize, Clone)]
pub enum Item {
    User(String),
    /// Kto odpowiada poniżej (gdy w rozmowie jest więcej niż jeden model).
    Speaker { agent: String, name: String },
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
    /// Proces, którego odpowiedź teraz zbieramy; zdarzenia z pozostałych pomijamy.
    generation: u64,
    /// Ile procesów już wystartowało (do nadawania numerów).
    spawned: u64,
    /// Czy w tej odpowiedzi przyszły kawałki tekstu na żywo.
    streamed: HashSet<String>,
    message: String,
    errors: VecDeque<String>,
}

impl State {
    fn note(&mut self, text: impl Into<String>) {
        self.items.push(Item::Note(text.into()));
    }

    fn end_turn(&mut self) {
        self.since = None;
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
        // dodatki (MCP) mają długie, techniczne nazwy: pokazujemy sam koniec
        other if other.starts_with("mcp__") => {
            let short = name.rsplit("__").next().unwrap_or(name);
            ("Używa dodatku", format!("{short}  {}", get(&["query", "url", "path", "description"])))
        }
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

/// Antigravity nazywa argumenty po swojemu; sprowadzamy je do wspólnych nazw.
fn agy_tool(id: &str, info: &Value) -> Tool {
    let p = &info["parameters"];
    let get = |keys: &[&str]| keys.iter().find_map(|k| p[*k].as_str()).unwrap_or_default();
    let name = match info["name"].as_str().unwrap_or_default() {
        "run_command" => "shell",
        "view_file" => "read",
        "write_to_file" => "write",
        "replace_file_content" | "multi_replace_file_content" => "edit",
        "grep_search" | "find_by_name" | "list_dir" => "grep",
        "search_web" => "websearch",
        "read_url_content" => "webfetch",
        other => other,
    };
    let input = json!({
        "command": get(&["CommandLine"]),
        "file_path": get(&["TargetFile", "AbsolutePath"]),
        "old_string": get(&["TargetContent"]),
        "new_string": get(&["ReplacementContent", "CodeContent"]),
        "pattern": get(&["Query", "Pattern", "DirectoryPath"]),
        "query": get(&["query", "Query"]),
        "url": get(&["Url"]),
    });
    tool_from(id, name, &input)
}

fn agy_event(s: &mut State, v: &Value) {
    match v["event"].as_str().unwrap_or_default() {
        "init" => s.session = v["conversation_id"].as_str().map(String::from),
        "step_update" => {
            let step = &v["step_update"];
            match step["step_type"].as_str().unwrap_or_default() {
                "agent_response" => {
                    if let Some(delta) = step["text_delta"].as_str() {
                        s.append(false, delta);
                    }
                }
                "tool" => {
                    let id = format!("{}-{}", s.generation, step["step_index"]);
                    let info = &step["tool_info"];
                    let mut tool = agy_tool(&id, info);
                    let error = info["error"]["message"].as_str();
                    tool.output = clip(error.or(info["output"].as_str()).unwrap_or_default(), 6000);
                    tool.outcome = match step["state"].as_str() {
                        _ if error.is_some() => Outcome::Failed,
                        Some("ERROR") => Outcome::Failed,
                        Some("DONE") => Outcome::Done,
                        _ => Outcome::Running,
                    };
                    s.put_tool(tool);
                }
                _ => {}
            }
        }
        "result" => {
            let r = &v["result"];
            if let Some(id) = r["conversation_id"].as_str() {
                s.session = Some(id.into());
            }
            let answered = s.items.iter().any(|i| matches!(i, Item::Text(_)));
            if let Some(text) = r["response"].as_str().filter(|t| !t.trim().is_empty() && !answered) {
                s.items.push(Item::Text(text.into()));
            }
            let denied: Vec<&str> =
                r["denied_actions"].as_array().into_iter().flatten().filter_map(|d| d["display_name"].as_str()).collect();
            if !denied.is_empty() {
                s.note(format!(
                    "Antigravity nie dostał zgody na: {}. Wybierz tryb „Sam zmienia pliki” albo „Pełny dostęp” i wyślij jeszcze raz.",
                    denied.join(", ")
                ));
            }
            if let Some(error) = r["error"].as_str().filter(|e| !e.is_empty()) {
                s.note(if error.contains("safety filter") {
                    // komunikat Google jest długi i pełen linków; tłumaczymy, co z tym zrobić
                    "Filtr bezpieczeństwa Google zablokował tę wiadomość. To bywa pomyłka: przeformułuj polecenie \
                     (bez przekleństw i ostrych słów) albo wybierz innego asystenta w menu pod nazwą modelu."
                        .to_string()
                } else {
                    format!("Antigravity: {error}")
                });
            }
            s.end_turn();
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
    id: u64,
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

/// Jeden model w rozmowie: własna sesja, własny proces i własna bieżąca odpowiedź.
pub struct Seat {
    pub agent: String,
    exe: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Odpowiedź w trakcie; po skończeniu przenosimy ją do rozmowy.
    pub state: Arc<Mutex<State>>,
    process: Option<Process>,
    /// Ile wpisów rozmowy ten model już zna.
    seen: usize,
    /// Rola w bieżącej pracy zespołu.
    pub role: String,
}

impl Seat {
    pub fn new(agent: &str, exe: &Path, model: Option<String>, effort: Option<String>) -> Self {
        Self {
            agent: agent.into(),
            exe: exe.into(),
            model,
            effort,
            state: Arc::default(),
            process: None,
            seen: 0,
            role: String::new(),
        }
    }

    pub fn name(&self) -> String {
        crate::picker::pretty(&self.agent, self.model.as_deref()).0
    }

    pub fn working(&self) -> bool {
        self.state.lock().unwrap().since.is_some()
    }

    fn stop(&mut self) {
        if let Some(mut p) = self.process.take() {
            p.kill();
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Po tym znaczniku w wiadomości jest dopisek programu dla modelu, nie słowa użytkownika.
const EXTRA: &str = "\n\n[Larp Terminal]";
/// Słowo, którym lider zgłasza, że całość jest gotowa.
const DONE: &str = "KONIEC";
/// Ile razy lider może rozdać kolejne zadania, zanim przerwiemy (bezpiecznik na limit).
const MAX_CYCLES: u32 = 4;

fn says_done(text: &str) -> bool {
    let last = text.trim_end().lines().next_back().unwrap_or_default();
    last.trim_matches(|c: char| !c.is_alphanumeric()).ends_with(DONE)
}

/// Wyciąga z odpowiedzi lidera bloki „ZADANIE n: …” dla `count` osób.
fn parse_tasks(text: &str, count: usize) -> Vec<Option<String>> {
    let mut tasks: Vec<Option<String>> = vec![None; count];
    let mut current = None;
    for line in text.lines() {
        let clean = line.trim_start_matches(|c: char| "*#-> ".contains(c));
        if clean.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("ZADANIE ")) {
            let rest = &clean[8..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            current = digits.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|i| *i < count);
            if let Some(i) = current {
                let body = rest[digits.len()..].trim_start_matches(|c: char| ":.-–—)* ".contains(c));
                tasks[i] = Some(body.replace("**", ""));
            }
        } else if says_done(line) {
            current = None;
        } else if let Some(task) = current.and_then(|i| tasks[i].as_mut()) {
            task.push('\n');
            task.push_str(line);
        }
    }
    tasks
}

/// Liderzy numerują zadania po swojemu, więc ważniejsze od numeru jest imię na początku zadania.
/// Zadania bez imienia zostają przy swoim numerze, a jeśli jest zajęty, dostaje je ktoś wolny.
fn assign(tasks: Vec<Option<String>>, names: &[String]) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = vec![None; names.len()];
    let mut rest = Vec::new();
    for (number, task) in tasks.into_iter().enumerate() {
        let Some(task) = task else { continue };
        let head: String = task.lines().next().unwrap_or_default().chars().take(60).collect::<String>().to_lowercase();
        // najwcześniejsze imię, a przy remisie dłuższe („Claude Haiku 2” przed „Claude Haiku”)
        let named = names
            .iter()
            .enumerate()
            .filter_map(|(i, name)| head.find(&name.to_lowercase()).map(|at| (at, usize::MAX - name.len(), i)))
            .min();
        match named {
            Some((_, _, i)) if out[i].is_none() => out[i] = Some(task),
            _ => rest.push((number, task)),
        }
    }
    for (number, task) in rest {
        let free = |i: &usize| out.get(*i).is_some_and(Option::is_none);
        if let Some(i) = Some(number).filter(free).or_else(|| (0..names.len()).find(free)) {
            out[i] = Some(task);
        }
    }
    out
}

/// Co inni powiedzieli i zrobili, odkąd ten model ostatnio odpowiadał.
fn transcript(items: &[Item], skip: usize, from: usize) -> String {
    let mut speaker = "Asystent".to_string();
    let mut out = String::new();
    for (i, item) in items.iter().enumerate() {
        if let Item::Speaker { name, .. } = item {
            speaker.clone_from(name);
        }
        if i < from || i == skip {
            continue;
        }
        match item {
            Item::User(t) => out.push_str(&format!("Użytkownik: {t}\n")),
            Item::Text(t) if !t.trim().is_empty() => out.push_str(&format!("{speaker}: {t}\n")),
            Item::Tool(t) => out.push_str(&format!("{speaker} ({}): {}\n", t.title, clip(&t.detail, 200))),
            _ => {}
        }
    }
    // najważniejszy jest koniec
    let extra = out.chars().count().saturating_sub(16_000);
    out.chars().skip(extra).collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Stage {
    Idle,
    /// Jeden model, zwykła rozmowa.
    Solo,
    /// Lider układa plan i rozdaje role.
    Plan,
    /// Wszyscy naraz robią swoje części.
    Work,
    /// Lider skleja i sprawdza całość.
    Check,
}

/// Rozmowa: jeden model albo zespół, który planuje, pracuje jednocześnie i sprawdza.
pub struct Talk {
    /// Skończone wpisy rozmowy.
    pub log: Vec<Item>,
    cwd: PathBuf,
    /// Nigdy nie jest puste. Pierwszy jest liderem zespołu.
    pub seats: Vec<Seat>,
    /// Tryb zgód: `manual`, `acceptEdits`, `plan` (te trzy dotyczą Claude'a) albo [`FULL`].
    pub permission: String,
    /// Tekst w polu pod rozmową i to, co do niego dołączono.
    pub input: String,
    pub attachments: Vec<PathBuf>,
    queue: VecDeque<String>,
    pub stage: Stage,
    /// Kto bierze udział w bieżącym etapie.
    pub active: Vec<usize>,
    /// Bieżące polecenie i jego miejsce w rozmowie.
    prompt: (String, usize),
    cycle: u32,
    started: Option<Instant>,
    finished: bool,
    /// Pod tym numerem czat leży na dysku.
    pub id: String,
    pub title: String,
    /// Sesje zdjętych i podmienionych modeli.
    retired: Vec<String>,
    /// Czy coś tu napisano; samo oglądanie starej rozmowy nie tworzy jej kopii.
    touched: bool,
    saved_at: Instant,
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.save();
    }
}

/// Co wyszło z etapu od jednego modelu.
struct Reply {
    text: String,
    failed: bool,
}

impl Talk {
    pub fn new(cwd: &Path, seat: Seat) -> Self {
        Self {
            log: Vec::new(),
            cwd: cwd.into(),
            seats: vec![seat],
            permission: "manual".into(),
            input: String::new(),
            attachments: Vec::new(),
            queue: VecDeque::new(),
            stage: Stage::Idle,
            active: Vec::new(),
            prompt: Default::default(),
            cycle: 0,
            started: None,
            finished: false,
            id: store::new_id(),
            title: String::new(),
            retired: Vec::new(),
            touched: false,
            saved_at: Instant::now(),
        }
    }

    /// Wznowiona rozmowa: numer sesji i to, co już w niej padło.
    pub fn resume(&mut self, id: &str, history: Vec<Item>) {
        self.seats[0].state.lock().unwrap().session = Some(id.into());
        self.seats[0].seen = history.len();
        self.log = history;
    }

    /// Czat zapisany wcześniej na dysku; `seats` są już zbudowane w tej samej kolejności.
    pub fn restore(cwd: &Path, saved: Saved, seats: Vec<Seat>) -> Option<Self> {
        let mut seats = seats.into_iter();
        let mut talk = Self::new(cwd, seats.next()?);
        talk.seats.extend(seats);
        for (seat, old) in talk.seats.iter_mut().zip(&saved.seats) {
            seat.state.lock().unwrap().session.clone_from(&old.session);
            seat.seen = old.seen.min(saved.log.len());
        }
        talk.id = saved.id;
        talk.title = saved.title;
        talk.log = saved.log;
        talk.retired = saved.retired;
        Some(talk)
    }

    /// Numer czatu i sesje wszystkich modeli.
    pub fn ids(&self) -> Vec<String> {
        let mut ids = vec![self.id.clone()];
        ids.extend(self.seats.iter().filter_map(|s| s.state.lock().unwrap().session.clone()));
        ids.extend(self.retired.iter().cloned());
        ids
    }

    /// Czy to ta rozmowa: po numerze czatu albo sesji któregoś modelu.
    pub fn holds(&self, id: &str) -> bool {
        self.ids().iter().any(|known| known == id)
    }

    #[cfg(test)]
    pub fn touch(&mut self) {
        self.touched = true;
    }

    fn save(&mut self) {
        if !self.touched {
            return;
        }
        let mut log = self.log.clone();
        // to, co właśnie powstaje, też nie może przepaść
        for &i in &self.active {
            let name = self.label(i);
            let items = self.seats[i].state.lock().unwrap().items.clone();
            if !items.is_empty() {
                log.push(Item::Speaker { agent: self.seats[i].agent.clone(), name });
                log.extend(items);
            }
        }
        if log.is_empty() {
            return;
        }
        let seats = self
            .seats
            .iter()
            .map(|s| SavedSeat {
                agent: s.agent.clone(),
                model: s.model.clone(),
                effort: s.effort.clone(),
                session: s.state.lock().unwrap().session.clone(),
                seen: s.seen,
            })
            .collect();
        let (root, id, title) = (self.cwd.to_string_lossy().into_owned(), self.id.clone(), self.title.clone());
        store::save(&Saved { id, root, title, seats, log, retired: self.retired.clone() });
        self.saved_at = Instant::now();
    }

    pub fn busy(&self) -> bool {
        self.stage != Stage::Idle
    }

    pub fn just_finished(&mut self) -> bool {
        std::mem::take(&mut self.finished)
    }

    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// Zmienia model albo całe narzędzie na danym miejscu; rozmowa zostaje.
    pub fn change(&mut self, index: usize, new: Seat) {
        let Some(seat) = self.seats.get_mut(index) else { return };
        if seat.agent == new.agent {
            seat.model = new.model.clone();
            seat.effort = new.effort.clone();
        } else {
            // nowe narzędzie dostanie przy pierwszej odpowiedzi całą dotychczasową rozmowę
            self.retired.extend(seat.state.lock().unwrap().session.clone());
            *seat = new;
        }
    }

    /// Wskazany model zaczyna planować i sprawdzać za cały zespół.
    pub fn lead(&mut self, index: usize) {
        if !self.busy() && index < self.seats.len() {
            self.seats.swap(0, index);
        }
    }

    pub fn remove(&mut self, index: usize) {
        if !self.busy() && self.seats.len() > 1 && index < self.seats.len() {
            let gone = self.seats.remove(index);
            self.retired.extend(gone.state.lock().unwrap().session.clone());
        }
    }

    /// Wysyła teraz, a w trakcie pracy ustawia w kolejce.
    pub fn send(&mut self, ctx: &egui::Context, text: String) {
        self.queue.push_back(text);
        self.pump(ctx);
    }

    /// Nazwa w zespole; dwa takie same modele dostają numerki.
    pub fn label(&self, index: usize) -> String {
        let name = self.seats[index].name();
        if self.seats.iter().filter(|s| s.name() == name).count() < 2 {
            return name;
        }
        let number = self.seats[..=index].iter().filter(|s| s.name() == name).count();
        format!("{name} {number}")
    }

    /// Przenosi skończone odpowiedzi do rozmowy.
    fn collect(&mut self) -> Vec<Reply> {
        let start = self.log.len();
        let team = self.seats.len() > 1;
        let mut replies = Vec::new();
        for index in std::mem::take(&mut self.active) {
            let name = self.label(index);
            let items = std::mem::take(&mut self.seats[index].state.lock().unwrap().items);
            let last = self.log.iter().rev().find_map(|i| match i {
                Item::Speaker { name, .. } => Some(name.as_str()),
                _ => None,
            });
            // podpis, gdy mówi ktoś inny niż dotąd
            let changed = last.is_some_and(|l| l != name) || (last.is_none() && self.seats[index].seen == 0 && start > 1);
            if (team || changed) && !items.is_empty() {
                self.log.push(Item::Speaker { agent: self.seats[index].agent.clone(), name });
            }
            let text = items.iter().filter_map(|i| if let Item::Text(t) = i { Some(t.as_str()) } else { None });
            replies.push(Reply {
                text: text.collect::<Vec<_>>().join("\n"),
                failed: matches!(items.last(), Some(Item::Note(_))),
            });
            self.log.extend(items);
            // od tego miejsca są wpisy, których inni z tego etapu jeszcze nie widzieli
            self.seats[index].seen = start;
        }
        replies
    }

    /// Posuwa pracę dalej, gdy wszyscy z bieżącego etapu skończyli.
    pub fn pump(&mut self, ctx: &egui::Context) {
        if self.stage != Stage::Idle {
            if self.active.iter().any(|i| self.seats[*i].working()) {
                if self.saved_at.elapsed() > Duration::from_secs(10) {
                    self.save();
                }
                return;
            }
            let replies = self.collect();
            let stage = std::mem::replace(&mut self.stage, Stage::Idle);
            // nowa wiadomość od użytkownika ma pierwszeństwo przed dalszymi etapami
            if self.queue.is_empty() {
                self.advance(ctx, stage, &replies);
            }
            if self.stage == Stage::Idle {
                self.finished = self.started.take().is_some_and(|t| t.elapsed() > Duration::from_secs(3));
            }
            self.save();
            ctx.request_repaint();
        }
        if self.stage != Stage::Idle {
            return;
        }
        let Some(text) = self.queue.pop_front() else { return };
        // zanim asystent cokolwiek ruszy, zapamiętujemy pliki, żeby dało się wrócić
        if !cfg!(test) {
            crate::checkpoint::take(&self.cwd, &text);
        }
        self.prompt = (text.clone(), self.log.len());
        if self.title.is_empty() {
            self.title = text.lines().next().unwrap_or_default().chars().take(60).collect();
        }
        self.log.push(Item::User(text));
        self.touched = true;
        self.cycle = 1;
        self.started = Some(Instant::now());
        for seat in &mut self.seats {
            seat.role.clear();
        }
        if self.seats.len() == 1 {
            self.stage = Stage::Solo;
            self.start(ctx, 0, "");
        } else {
            self.stage = Stage::Plan;
            let order = self.plan_order();
            self.start(ctx, 0, &order);
        }
        self.save();
    }

    fn names(&self) -> Vec<String> {
        (0..self.seats.len()).map(|i| self.label(i)).collect()
    }

    fn team_list(&self, me: usize) -> String {
        (0..self.seats.len())
            .map(|i| format!("{}. {}{}", i + 1, self.label(i), if i == me { " (Ty)" } else { "" }))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn plan_order(&self) -> String {
        format!(
            " Jesteś liderem zespołu {n} AI pracujących w jednym folderze projektu. Zespół: {team}. Teraz tylko \
             zaplanuj: niczego jeszcze nie zmieniaj i nie uruchamiaj poleceń (możesz przeczytać pliki). Opisz krótko wspólny plan: \
             jak części się łączą, nazwy plików i to, na czym wszyscy muszą polegać. Potem przydziel każdemu \
             osobną rolę (np. wygląd, logika, treści, testy) i osobne pliki, żeby wszyscy mogli pracować \
             jednocześnie bez wchodzenia sobie w drogę. Zakończ {n} blokami, każdy od nowej linii: \
             „ZADANIE 1: imię — rola — co zrobić i w których plikach”, „ZADANIE 2: …” i tak dalej. Numer i imię \
             muszą być takie jak na liście zespołu. Siebie też uwzględnij.",
            n = self.seats.len(),
            team = self.team_list(0),
        )
    }

    fn check_order(&self) -> String {
        format!(
            " Jesteś liderem zespołu: {}. Wszyscy skończyli swoje części. Sprawdź całość: czy części do siebie \
             pasują, czy działają i czy zadanie jest zrobione. Drobne rzeczy popraw sam. Jeśli wszystko gotowe, \
             napisz krótkie podsumowanie i zakończ osobną linią ze słowem {DONE}. Jeśli potrzeba jeszcze pracy \
             zespołu, podaj nowy podział liniami „ZADANIE n: …”.",
            self.team_list(0)
        )
    }

    fn advance(&mut self, ctx: &egui::Context, stage: Stage, replies: &[Reply]) {
        let Some(first) = replies.first() else { return };
        match stage {
            Stage::Plan if !first.failed && first.text.trim().is_empty() => {
                let text = "Lider nie ułożył planu. Ustaw inny model jako lidera (menu pod jego nazwą) i wyślij jeszcze raz.";
                self.log.push(Item::Note(text.into()));
            }
            Stage::Plan if !first.failed && self.seats.len() > 1 => {
                let tasks = assign(parse_tasks(&first.text, self.seats.len()), &self.names());
                self.work(ctx, tasks);
            }
            Stage::Work => {
                self.stage = Stage::Check;
                let order = self.check_order();
                self.start(ctx, 0, &order);
            }
            Stage::Check if !first.failed && !says_done(&first.text) => {
                let tasks = assign(parse_tasks(&first.text, self.seats.len()), &self.names());
                if tasks.iter().all(Option::is_none) {
                    return;
                }
                if self.cycle >= MAX_CYCLES {
                    self.log.push(Item::Note("Zatrzymuję zespół po czterech podejściach. Napisz, jeśli mają robić dalej.".into()));
                    return;
                }
                self.cycle += 1;
                self.work(ctx, tasks);
            }
            _ => {}
        }
    }

    /// Wszyscy z zadaniem ruszają jednocześnie.
    fn work(&mut self, ctx: &egui::Context, tasks: Vec<Option<String>>) {
        let none = tasks.iter().all(Option::is_none);
        let mut orders = Vec::new();
        for (i, task) in tasks.into_iter().enumerate().take(self.seats.len()) {
            let task = match task {
                Some(task) => task,
                None if none => format!("część numer {} z planu lidera", i + 1),
                None => continue,
            };
            self.seats[i].role = task.lines().next().unwrap_or_default().chars().take(90).collect();
            orders.push((
                i,
                format!(
                    " Pracujesz w zespole: {}. Wszyscy pracują teraz JEDNOCZEŚNIE w tym samym folderze. Zrób \
                     tylko swoje zadanie: {}\nNie zmieniaj plików przydzielonych innym; mogą jeszcze nie istnieć, \
                     trzymaj się ustaleń z planu. Na koniec napisz krótko, co zrobiłeś.",
                    self.team_list(i),
                    task.trim()
                ),
            ));
        }
        self.stage = Stage::Work;
        for (i, order) in orders {
            self.start(ctx, i, &order);
        }
    }

    /// Uruchamia odpowiedź jednego modelu: polecenie użytkownika, jego rola i to, czego nie widział.
    fn start(&mut self, ctx: &egui::Context, index: usize, order: &str) {
        let missed = transcript(&self.log, self.prompt.1, self.seats[index].seen);
        let mut extra = order.to_string();
        if !missed.trim().is_empty() {
            extra.push_str(&format!("\nCo działo się w tej rozmowie przed Tobą:\n{missed}"));
        }
        let message =
            if extra.is_empty() { self.prompt.0.clone() } else { format!("{}{EXTRA}{extra}", self.prompt.0) };
        {
            let mut s = self.seats[index].state.lock().unwrap();
            s.items.clear();
            s.since = Some(Instant::now());
            s.streamed.clear();
        }
        self.active.push(index);
        if let Err(e) = self.deliver(ctx, index, &message) {
            let mut s = self.seats[index].state.lock().unwrap();
            s.note(format!("Nie udało się uruchomić {}: {e}", self.seats[index].agent));
            s.end_turn();
        }
        ctx.request_repaint();
    }

    pub fn stop(&mut self) {
        self.queue.clear();
        for &i in &self.active {
            let seat = &mut self.seats[i];
            let working = seat.working();
            {
                let mut s = seat.state.lock().unwrap();
                s.generation = 0;
                s.end_turn();
            }
            if working {
                seat.stop();
            }
        }
        self.collect();
        if self.stage != Stage::Idle {
            self.log.push(Item::Note("Zatrzymane.".into()));
        }
        self.stage = Stage::Idle;
        self.started = None;
        self.save();
    }

    /// Odpowiedź na pytanie o zgodę.
    pub fn answer(&mut self, id: &str, allow: bool) {
        let found = self.seats.iter().find_map(|seat| {
            let mut s = seat.state.lock().unwrap();
            let i = s.asks.iter().position(|a| a.id == id)?;
            Some((s.asks.remove(i), seat.process.as_ref()?.stdin.clone()?))
        });
        let Some((ask, stdin)) = found else { return };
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
        let reply = json!({ "type": "control_response",
            "response": { "subtype": "success", "request_id": ask.id, "response": response } });
        write_line(&stdin, &reply);
    }

    fn command(&self, seat: &Seat, text: &str) -> Command {
        let session = &seat.state.lock().unwrap().session.clone();
        let mut args: Vec<String> = Vec::new();
        let mut add = |list: &[&str]| args.extend(list.iter().map(|s| s.to_string()));
        match seat.agent.as_str() {
            "Claude Code" => {
                add(&["-p", "--verbose", "--include-partial-messages"]);
                add(&["--input-format", "stream-json", "--output-format", "stream-json"]);
                let mode = if self.permission == FULL { "bypassPermissions" } else { &self.permission };
                add(&["--permission-prompt-tool", "stdio", "--permission-mode", mode]);
                if let Some(id) = session {
                    add(&["--resume", id]);
                }
                if let Some(m) = &seat.model {
                    add(&["--model", m]);
                }
                if let Some(e) = &seat.effort {
                    add(&["--effort", e]);
                }
            }
            "Codex" => {
                add(&["exec"]);
                if session.is_some() {
                    add(&["resume"]);
                }
                add(&["--json", "--skip-git-repo-check"]);
                if self.permission == FULL {
                    add(&["--dangerously-bypass-approvals-and-sandbox"]);
                } else {
                    // Codex w tym trybie nie pyta o zgodę: zmienia pliki tylko w projekcie
                    add(&["-c", "sandbox_mode=\"workspace-write\""]);
                }
                if let Some(m) = &seat.model {
                    add(&["--model", m]);
                }
                if let Some(e) = &seat.effort {
                    add(&["-c", &format!("model_reasoning_effort={e}")]);
                }
                if let Some(id) = session {
                    add(&[id]);
                }
                add(&["-"]);
            }
            "Antigravity" => {
                add(&["--print=", "--input-format", "stream-json", "--output-format", "stream-json"]);
                if let Some(id) = session {
                    add(&["--conversation", id]);
                }
                if let Some(m) = &seat.model {
                    add(&["--model", m]);
                }
                // w tym trybie nie ma jak zapytać o zgodę: czego nie wolno, to odrzuca
                match self.permission.as_str() {
                    FULL => add(&["--dangerously-skip-permissions"]),
                    "acceptEdits" => add(&["--mode", "accept-edits"]),
                    "plan" => add(&["--mode", "plan"]),
                    _ => {}
                }
            }
            _ => {
                add(&["run", "--standalone", "--format", "json", "--thinking"]);
                if self.permission == FULL {
                    add(&["--auto"]);
                }
                if let Some(id) = session {
                    add(&["--session", id]);
                }
                if let Some(m) = &seat.model {
                    add(&["--model", m]);
                }
                // Windows ogranicza długość wiersza poleceń
                add(&["--", &clip(text, 24_000)]);
            }
        }
        let mut cmd = hidden(Command::new(&seat.exe));
        cmd.args(args).current_dir(&self.cwd);
        // OpenCode bierze folder projektu ze zmiennej PWD, nie z folderu roboczego
        cmd.env("PWD", &self.cwd);
        // Gdy aplikację odpalono z innej sesji AI, jej zmienne mylą nowe narzędzie.
        for (key, _) in std::env::vars() {
            if key == "CLAUDECODE" || key.starts_with("CLAUDE_CODE_") || key.starts_with("CLAUDE_AGENT_") {
                cmd.env_remove(key);
            }
        }
        cmd
    }

    fn deliver(&mut self, ctx: &egui::Context, index: usize, text: &str) -> std::io::Result<()> {
        let agent = self.seats[index].agent.clone();
        let claude = agent == "Claude Code";
        let message = json!({ "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": text }] } });
        let seat = &mut self.seats[index];
        let shared = seat.state.clone();
        let setup = (seat.model.clone(), seat.effort.clone(), self.permission.clone());
        // Claude czeka na kolejne wiadomości, więc ten sam proces obsługuje całą rozmowę
        if claude
            && let Some(p) = &mut seat.process
            && p.setup == setup
            && matches!(p.child.try_wait(), Ok(None))
            && let Some(stdin) = &p.stdin
        {
            shared.lock().unwrap().generation = p.id;
            write_line(stdin, &message);
            return Ok(());
        }
        seat.stop();
        let generation = {
            let mut s = shared.lock().unwrap();
            s.spawned += 1;
            s.generation = s.spawned;
            s.errors.clear();
            s.generation
        };

        let mut cmd = self.command(&self.seats[index], text);
        let input = if agent == "OpenCode" { Stdio::null() } else { Stdio::piped() };
        let mut child = cmd.stdin(input).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let stdin = child.stdin.take().map(|s| Arc::new(Mutex::new(s)));
        let stdin = match (claude, stdin) {
            (true, Some(pipe)) => {
                write_line(&pipe, &message);
                Some(pipe)
            }
            (false, Some(pipe)) if agent == "Antigravity" => {
                write_line(&pipe, &json!({ "event": "user", "message": { "content": text } }));
                None
            }
            (false, Some(pipe)) => {
                // Codex dostaje polecenie na wejściu i koniec danych
                let _ = pipe.lock().unwrap().write_all(text.as_bytes());
                None
            }
            _ => None,
        };
        let stderr = child.stderr.take();
        let errors = stderr.map(|pipe| {
            let state = shared.clone();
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
        let pipe = stdin.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Some(out) = stdout {
                read_events(out, &shared, generation, &agent, pipe.as_deref(), &ctx);
            }
            if let Some(thread) = errors {
                let _ = thread.join();
            }
            let mut s = shared.lock().unwrap();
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
        self.seats[index].process = Some(Process { child, stdin, id: generation, setup });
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
            continue;
        }
        match (agent, stdin) {
            ("Claude Code", Some(pipe)) => claude_event(&mut s, &v, pipe),
            ("Codex", _) => codex_event(&mut s, &v),
            ("Antigravity", _) => agy_event(&mut s, &v),
            _ => opencode_event(&mut s, &v),
        }
        drop(s);
        // porcji przychodzi dużo naraz: jedna klatka wystarcza na kilka
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

/// Wcześniejsza rozmowa z dysku, żeby po wznowieniu było widać, o czym była.
pub fn history(agent: &str, path: &Path, id: &str) -> Vec<Item> {
    let mut s = State::default();
    if agent == "OpenCode" {
        opencode_history(&mut s, path, id);
    } else if let Ok(file) = std::fs::File::open(path) {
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
    }
    s.end_turn();
    s.items
}

/// OpenCode trzyma rozmowy w swojej bazie, nie w plikach.
fn opencode_history(s: &mut State, database: &Path, id: &str) {
    use rusqlite::{Connection, OpenFlags};
    let Ok(db) = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY) else { return };
    let Ok(mut query) = db.prepare("select type, data from session_message where session_id = ?1 order by seq") else {
        return;
    };
    let Ok(rows) = query.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) else { return };
    for (kind, data) in rows.flatten() {
        let Ok(v) = serde_json::from_str::<Value>(&data) else { continue };
        if kind == "user" {
            said(s, v["text"].as_str().unwrap_or_default());
            continue;
        }
        for part in v["content"].as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("text") if !part["text"].as_str().unwrap_or_default().is_empty() => {
                    s.items.push(Item::Text(part["text"].as_str().unwrap_or_default().into()));
                }
                Some("tool") => {
                    let state = &part["state"];
                    let name = part["name"].as_str().unwrap_or_default();
                    let mut tool = tool_from(part["id"].as_str().unwrap_or_default(), name, &state["input"]);
                    tool.output = clip(&text_of(&state["content"]), 6000);
                    if state["status"] == "error" {
                        tool.outcome = Outcome::Failed;
                    }
                    s.put_tool(tool);
                }
                _ => {}
            }
        }
    }
}

/// Wpisy techniczne (`<...>`) to nie są słowa użytkownika.
fn said(s: &mut State, text: &str) {
    let text = text.split(EXTRA).next().unwrap_or(text).trim();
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
    fn notices_when_a_model_says_done() {
        assert!(says_done("Gotowe.\n\nKONIEC"));
        assert!(says_done("ok\n**KONIEC**\n"));
        assert!(!says_done("To nie KONIEC pracy, poprawiam dalej."));
        assert!(!says_done("Gotowe."));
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
    fn reads_antigravity_events() {
        let s = run(
            &[
                r#"{"event":"init","conversation_id":"c1","init":{}}"#,
                r#"{"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"tool","tool_info":{"name":"run_command","parameters":{"CommandLine":"echo hi"}}}}"#,
                r#"{"event":"step_update","step_update":{"step_index":1,"state":"DONE","step_type":"tool","tool_info":{"name":"run_command","parameters":{"CommandLine":"echo hi"},"output":"hi"}}}"#,
                r#"{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"agent_response","text_delta":"Go"}}"#,
                r#"{"event":"step_update","step_update":{"step_index":2,"state":"ACTIVE","step_type":"agent_response","text_delta":"towe"}}"#,
                r#"{"event":"result","result":{"conversation_id":"c1","status":"SUCCESS","response":"Gotowe"}}"#,
            ],
            agy_event,
        );
        assert_eq!(s.session.as_deref(), Some("c1"));
        assert_eq!(s.items.len(), 2);
        assert!(matches!(&s.items[0], Item::Tool(t) if t.detail == "echo hi" && t.output == "hi"));
        assert!(matches!(&s.items[1], Item::Text(t) if t == "Gotowe"));
        assert!(s.since.is_none());
    }

    #[test]
    fn explains_the_google_safety_filter() {
        let s = run(
            &[r#"{"event":"result","result":{"status":"ERROR","error":"A response attempt was blocked by content safety filters: ..."}}"#],
            agy_event,
        );
        assert!(matches!(&s.items[0], Item::Note(t) if t.contains("Filtr bezpieczeństwa") && !t.contains("http")));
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

    fn wait(talk: &mut Talk, ctx: &egui::Context) -> String {
        let start = Instant::now();
        loop {
            talk.pump(ctx);
            if !talk.busy() || start.elapsed() > Duration::from_secs(400) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        talk.log
            .iter()
            .rev()
            .find_map(|i| match i {
                Item::Text(t) | Item::Note(t) => Some(t.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn deny_all(talk: &mut Talk) {
        let asks: Vec<(String, String)> = talk
            .seats
            .iter()
            .flat_map(|s| s.state.lock().unwrap().asks.iter().map(|a| (a.id.clone(), a.detail.clone())).collect::<Vec<_>>())
            .collect();
        for (id, detail) in asks {
            println!("prośba o zgodę (odmawiam): {detail}");
            talk.answer(&id, false);
        }
    }

    #[test]
    fn reads_tasks_from_the_leader() {
        let tasks = parse_tasks("Plan.\n**ZADANIE 1:** wygląd — style.css\n## Zadanie 2: logika\n w app.js\nZADANIE 7: nikt\nKONIEC", 2);
        assert_eq!(tasks[0].as_deref(), Some("wygląd — style.css"));
        assert_eq!(tasks[1].as_deref(), Some("logika\n w app.js"));
        assert!(says_done("Gotowe.\n\n**KONIEC**"));
        assert!(!says_done("To nie KONIEC pracy, poprawiam."));
    }

    #[test]
    fn gives_each_task_to_the_named_model() {
        let names: Vec<String> = ["Deepseek", "Claude Haiku", "GPT", "Flint"].map(String::from).to_vec();
        let tasks = ["Flint — treści", "GPT — wygląd", "Claude Haiku — logika", "Deepseek (ja) — rdzeń"];
        let out = assign(tasks.map(|t| Some(t.to_string())).to_vec(), &names);
        assert_eq!(out[0].as_deref(), Some("Deepseek (ja) — rdzeń"));
        assert_eq!(out[1].as_deref(), Some("Claude Haiku — logika"));
        assert_eq!(out[2].as_deref(), Some("GPT — wygląd"));
        assert_eq!(out[3].as_deref(), Some("Flint — treści"));
        // bez imion zostają przy numerach
        let out = assign(vec![Some("wygląd".into()), None, Some("testy".into()), None], &names);
        assert_eq!((out[0].as_deref(), out[2].as_deref()), (Some("wygląd"), Some("testy")));
    }

    /// Prawdziwy zespół na tanich modelach (wymaga zalogowanych narzędzi), potem zmiana
    /// narzędzia w tym samym czacie.
    #[test]
    #[ignore]
    fn talks_to_installed_assistants() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("larp-talk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let agents = crate::agents::detect(&ctx);
        let seat = |name: &str, model: Option<&str>| {
            let a = agents.iter().find(|a| a.name == name).unwrap();
            Seat::new(a.name, &a.exe, model.map(String::from), None)
        };
        let claude = || seat("Claude Code", Some("haiku"));
        let open = || seat("OpenCode", Some("opencode/deepseek-v4.1-flash-free"));

        let mut talk = Talk::new(&dir, claude());
        talk.permission = "acceptEdits".into();
        talk.seats.push(open());
        talk.send(&ctx, "Make a tiny web page: index.html with a button and style.css that makes it blue.".into());
        let mut together = 0;
        let start = Instant::now();
        while talk.busy() && start.elapsed() < Duration::from_secs(240) {
            talk.pump(&ctx);
            deny_all(&mut talk);
            together = together.max(talk.seats.iter().filter(|s| s.working()).count());
            std::thread::sleep(Duration::from_millis(100));
        }
        for item in &talk.log {
            match item {
                Item::Speaker { name, .. } => println!("== {name}"),
                Item::Tool(t) => println!("   {} {}", t.title, t.detail),
                Item::Note(t) => println!("   ! {t}"),
                Item::Text(t) => println!("   {}", clip(t, 700)),
                _ => {}
            }
        }
        for seat in &talk.seats {
            let s = seat.state.lock().unwrap();
            if s.since.is_some() {
                println!("jeszcze pracuje {}: {} wpisów, {:?}", seat.name(), s.items.len(), s.errors);
            }
        }
        println!("naraz pracowało: {together}, etap skończony: {}", !talk.busy());
        assert_eq!(together, 2);
        assert!(dir.join("index.html").exists() && dir.join("style.css").exists());

        talk.remove(1);
        for (label, new) in [("Codex", seat("Codex", None)), ("OpenCode", open())] {
            talk.change(0, new);
            talk.send(&ctx, "Which two files did the team create? Reply with the names only.".into());
            let answer = wait(&mut talk, &ctx);
            println!("po zmianie na {label}: {answer:?}");
            assert!(answer.contains("index.html") && answer.contains("style.css"), "{label}: {answer}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
