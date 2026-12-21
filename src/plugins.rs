//! Pluginy (serwery MCP): jedna lista dla Claude Code, Codexa, OpenCode i Antigravity.
//! Dodajemy je poleceniami samych narzędzi, więc wpisują się tam, gdzie każde z nich je czyta.

use crate::session::{Body, Session};
use crate::term::Terminal;
use crate::{fx, theme, App};
use eframe::egui::{self, Color32, FontId, RichText, Sense, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// Narzędzia, którym umiemy dodawać pluginy.
const TOOLS: [&str; 4] = ["Claude Code", "Codex", "OpenCode", "Antigravity"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Serwer w internecie: wystarczy adres.
    Remote(&'static str),
    /// Pakiet npm uruchamiany lokalnie (potrzebny Node.js).
    Npx(&'static str),
}

struct Plugin {
    name: &'static str,
    title: &'static str,
    by: &'static str,
    hint: &'static str,
    kind: Kind,
    /// Wymaga zalogowania w przeglądarce po dodaniu.
    login: bool,
    /// Kolor kafelka z literą.
    color: (u8, u8, u8),
    /// 0 = popularne, 1 = dla programistów.
    section: u8,
}

const CATALOG: [Plugin; 18] = [
    Plugin { name: "context7", title: "Context7", by: "Upstash", hint: "Aktualna dokumentacja bibliotek i frameworków", kind: Kind::Remote("https://mcp.context7.com/mcp"), login: false, color: (10, 150, 105), section: 0 },
    Plugin { name: "figma", title: "Figma", by: "Figma", hint: "Projekty z Figmy do kodu i z powrotem", kind: Kind::Remote("https://mcp.figma.com/mcp"), login: true, color: (162, 89, 255), section: 0 },
    Plugin { name: "canva", title: "Canva", by: "Canva", hint: "Szukaj, twórz i eksportuj projekty Canvy", kind: Kind::Remote("https://mcp.canva.com/mcp"), login: true, color: (20, 180, 200), section: 0 },
    Plugin { name: "notion", title: "Notion", by: "Notion", hint: "Czytaj i zmieniaj notatki oraz bazy w Notionie", kind: Kind::Remote("https://mcp.notion.com/mcp"), login: true, color: (235, 235, 235), section: 0 },
    Plugin { name: "linear", title: "Linear", by: "Linear", hint: "Zadania i błędy z Lineara", kind: Kind::Remote("https://mcp.linear.app/mcp"), login: true, color: (94, 106, 210), section: 0 },
    Plugin { name: "atlassian", title: "Atlassian", by: "Atlassian", hint: "Jira i Confluence: zadania i dokumenty", kind: Kind::Remote("https://mcp.atlassian.com/v1/mcp"), login: true, color: (38, 132, 255), section: 0 },
    Plugin { name: "playwright", title: "Playwright", by: "Microsoft", hint: "AI steruje przeglądarką i testuje strony", kind: Kind::Npx("@playwright/mcp@latest"), login: false, color: (46, 173, 51), section: 0 },
    Plugin { name: "chrome-devtools", title: "Chrome DevTools", by: "Google", hint: "Podgląd i debugowanie stron w Chrome", kind: Kind::Npx("chrome-devtools-mcp@latest"), login: false, color: (66, 133, 244), section: 0 },
    Plugin { name: "supabase", title: "Supabase", by: "Supabase", hint: "Baza danych, logowanie i funkcje", kind: Kind::Remote("https://mcp.supabase.com/mcp"), login: true, color: (62, 207, 142), section: 1 },
    Plugin { name: "vercel", title: "Vercel", by: "Vercel", hint: "Wdrożenia i logi stron", kind: Kind::Remote("https://mcp.vercel.com"), login: true, color: (245, 245, 245), section: 1 },
    Plugin { name: "netlify", title: "Netlify", by: "Netlify", hint: "Publikowanie i ustawienia stron", kind: Kind::Remote("https://netlify-mcp.netlify.app/mcp"), login: true, color: (50, 200, 190), section: 1 },
    Plugin { name: "cloudflare-docs", title: "Cloudflare Docs", by: "Cloudflare", hint: "Dokumentacja Cloudflare", kind: Kind::Remote("https://docs.mcp.cloudflare.com/mcp"), login: false, color: (243, 128, 32), section: 1 },
    Plugin { name: "stripe", title: "Stripe", by: "Stripe", hint: "Płatności: klienci, produkty i dokumentacja", kind: Kind::Remote("https://mcp.stripe.com"), login: true, color: (99, 91, 255), section: 1 },
    Plugin { name: "sentry", title: "Sentry", by: "Sentry", hint: "Błędy z działających aplikacji", kind: Kind::Remote("https://mcp.sentry.dev/mcp"), login: true, color: (150, 100, 190), section: 1 },
    Plugin { name: "huggingface", title: "Hugging Face", by: "Hugging Face", hint: "Modele, zbiory danych i dokumentacja", kind: Kind::Remote("https://huggingface.co/mcp"), login: false, color: (255, 190, 40), section: 1 },
    Plugin { name: "deepwiki", title: "DeepWiki", by: "Cognition", hint: "Pytaj o dowolne repozytorium z GitHuba", kind: Kind::Remote("https://mcp.deepwiki.com/mcp"), login: false, color: (80, 150, 230), section: 1 },
    Plugin { name: "sequential-thinking", title: "Sequential Thinking", by: "Anthropic", hint: "Myślenie krok po kroku nad trudnymi zadaniami", kind: Kind::Npx("@modelcontextprotocol/server-sequential-thinking"), login: false, color: (217, 119, 87), section: 1 },
    Plugin { name: "memory", title: "Pamięć", by: "Anthropic", hint: "Pamięć AI między rozmowami", kind: Kind::Npx("@modelcontextprotocol/server-memory"), login: false, color: (200, 110, 150), section: 1 },
];

#[derive(Default)]
struct State {
    /// Narzędzie -> nazwy pluginów, które ma teraz.
    installed: HashMap<&'static str, HashSet<String>>,
    /// Trwające operacje (narzędzie, plugin).
    busy: HashSet<(&'static str, String)>,
    note: Option<(bool, String)>,
    loaded: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(STATE.lock().unwrap().get_or_insert_default())
}

fn command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    for (key, _) in std::env::vars() {
        if key == "CLAUDECODE" || key.starts_with("CLAUDE_CODE_") || key.starts_with("CLAUDE_AGENT_") {
            cmd.env_remove(key);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.current_dir(std::env::temp_dir());
    cmd
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

/// Nazwy serwerów MCP z plików ustawień (bez uruchamiania narzędzi, które sprawdzają połączenia).
fn names(tool: &str, exe: &Path) -> HashSet<String> {
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let keys = |v: &serde_json::Value| -> Vec<String> {
        v.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default()
    };
    match tool {
        "Claude Code" => {
            let v: serde_json::Value = serde_json::from_str(&read(home().join(".claude.json"))).unwrap_or_default();
            keys(&v["mcpServers"]).into_iter().collect()
        }
        "Codex" => codex_names(&read(home().join(".codex/config.toml"))),
        "OpenCode" => {
            let v: serde_json::Value = serde_json::from_str(&read(home().join(".config/opencode/opencode.json")))
                .unwrap_or_default();
            // nowsze wersje trzymają serwery pod `mcp.servers`, starsze wprost pod `mcp`
            let mut all = keys(&v["mcp"]["servers"]);
            all.extend(keys(&v["mcp"]).into_iter().filter(|k| k != "servers"));
            all.into_iter().collect()
        }
        _ => {
            let out = command(exe).args(["mcp", "list"]).output().map(|o| o.stdout).unwrap_or_default();
            String::from_utf8_lossy(&out)
                .lines()
                .skip(1)
                .filter_map(|l| l.split_whitespace().next().map(String::from))
                .collect()
        }
    }
}

/// Serwery, które Codex dodaje sobie sam; usunięcie zepsułoby mu narzędzia.
const BUILT_IN: [&str; 3] = ["node_repl", "codex_app", "cua_repl"];

/// Nazwy z sekcji `[mcp_servers.nazwa]`; podsekcje (`.env`, `.tools.x`) to nie osobne serwery.
fn codex_names(config: &str) -> HashSet<String> {
    config
        .lines()
        .filter_map(|l| l.trim().strip_prefix("[mcp_servers.")?.strip_suffix(']'))
        .map(|n| match n.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next().unwrap_or(quoted),
            None => n.split('.').next().unwrap_or(n),
        })
        .filter(|n| !BUILT_IN.contains(n))
        .map(String::from)
        .collect()
}

fn refresh(paths: HashMap<&'static str, PathBuf>) {
    std::thread::spawn(move || {
        let mut installed = HashMap::new();
        for tool in TOOLS {
            if let Some(exe) = paths.get(tool) {
                installed.insert(tool, names(tool, exe));
            }
        }
        with(|s| {
            s.installed = installed;
            s.loaded = true;
        });
    });
}

/// Polecenie dodania pluginu danemu narzędziu.
fn add_args(tool: &str, name: &str, kind: Kind) -> Vec<String> {
    let s = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    // lokalne serwery na Windowsie uruchamiamy przez cmd, bo `npx` jest skryptem .cmd
    let local = |pkg: &str| s(&["cmd", "/c", "npx", "-y", pkg]);
    let mut args = match (tool, kind) {
        ("Claude Code", Kind::Remote(url)) => s(&["mcp", "add", "--scope", "user", "--transport", "http", name, url]),
        ("Claude Code", Kind::Npx(_)) => s(&["mcp", "add", "--scope", "user", name, "--"]),
        ("Codex", Kind::Remote(url)) => s(&["mcp", "add", name, "--url", url]),
        ("Codex", Kind::Npx(_)) => s(&["mcp", "add", name, "--"]),
        ("OpenCode", Kind::Remote(url)) => s(&["mcp", "add", "--global", name, "--url", url]),
        ("OpenCode", Kind::Npx(_)) => s(&["mcp", "add", "--global", name, "--"]),
        (_, Kind::Remote(url)) => s(&["mcp", "add", name, url]),
        (_, Kind::Npx(_)) => s(&["mcp", "add", name, "--"]),
    };
    if let Kind::Npx(pkg) = kind {
        args.extend(local(pkg));
    }
    args
}

fn remove(tool: &str, exe: &Path, name: &str) -> Result<(), String> {
    let run = |args: &[&str]| -> Result<(), String> {
        let out = command(exe).args(args).output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
    };
    match tool {
        "Claude Code" => run(&["mcp", "remove", "--scope", "user", name]),
        "Codex" | "Antigravity" => run(&["mcp", "remove", name]),
        _ => {
            // OpenCode nie ma takiego polecenia: poprawiamy jego plik, o ile jest zwykłym JSON-em
            let path = home().join(".config/opencode/opencode.json");
            let mut json: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?)
                    .map_err(|_| "Plik opencode.json ma komentarze: usuń plugin ręcznie.".to_string())?;
            if let Some(servers) = json["mcp"]["servers"].as_object_mut() {
                servers.remove(name);
            }
            if let Some(mcp) = json["mcp"].as_object_mut() {
                mcp.remove(name);
            }
            std::fs::write(&path, serde_json::to_string_pretty(&json).unwrap_or_default()).map_err(|e| e.to_string())
        }
    }
}

/// Uruchamia polecenie z limitem czasu. Niektóre narzędzia (Codex) po dodaniu serwera czekają jeszcze na
/// logowanie w przeglądarce, więc po czasie sprawdzamy, czy wpis już jest, i kończymy proces.
fn add(tool: &str, exe: &Path, name: &str, args: &[String]) -> Result<(), String> {
    use std::process::Stdio;
    let mut child = command(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if out.status.success() {
                return Ok(());
            }
            let text = format!("{}{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
            return Err(first_line(&text));
        }
        if start.elapsed() > std::time::Duration::from_secs(20) {
            let _ = command(Path::new("taskkill")).args(["/T", "/F", "/PID", &child.id().to_string()]).output();
            let _ = child.kill();
            return if names(tool, exe).contains(name) {
                Ok(())
            } else {
                Err("Minął czas i plugin się nie zapisał.".into())
            };
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("błąd bez opisu").chars().take(140).collect()
}

/// Dodaje albo usuwa w tle i odświeża listę.
fn run(
    ctx: &egui::Context,
    paths: HashMap<&'static str, PathBuf>,
    tool: &'static str,
    exe: PathBuf,
    name: String,
    args: Option<Vec<String>>,
) {
    with(|s| s.busy.insert((tool, name.clone())));
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let result = match &args {
            Some(args) => add(tool, &exe, &name, args),
            None => remove(tool, &exe, &name),
        };
        let verb = if args.is_some() { "dodany do" } else { "usunięty z" };
        with(|s| {
            s.busy.remove(&(tool, name.clone()));
            s.note = Some(match &result {
                Ok(()) => (true, format!("{name}: {verb} {tool}")),
                Err(e) => (false, format!("{name} ({tool}): {e}")),
            });
        });
        refresh(paths);
        ctx.request_repaint();
    });
}

impl App {
    /// Logowanie do pluginu w przeglądarce, w małym terminalu programu.
    fn plugin_login(&mut self, ctx: &egui::Context, tool: &str, name: &str) {
        let Some(exe) = self.agents.iter().find(|a| a.name == tool).map(|a| a.exe.clone()) else { return };
        let (args, typed): (Vec<String>, Option<String>) = match tool {
            "Codex" => (vec!["mcp".into(), "login".into(), name.into()], None),
            "OpenCode" => (vec!["mcp".into(), "auth".into(), name.into()], None),
            // te dwa logują się w swoim menu /mcp
            _ => (Vec::new(), Some("/mcp".into())),
        };
        match Terminal::spawn(ctx, &exe, &args, &self.project.root) {
            Ok(mut t) => {
                t.pending = typed;
                let title = format!("Logowanie: {name} w {tool}");
                self.terminals.push(Session::new(title.clone(), "PowerShell", Some(title), Body::Term(Box::new(t))));
                self.active_term = self.terminals.len() - 1;
                self.home = false;
                self.overview = false;
                self.show_plugins = false;
            }
            Err(e) => self.status = format!("Nie udało się otworzyć: {e}"),
        }
    }

    /// Cała strona pluginów w środkowej części okna.
    pub fn plugins_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let paths = self.tool_paths();
        if with(|s| !s.loaded) {
            with(|s| s.loaded = true);
            refresh(paths.clone());
        }
        let (installed, busy, note) = with(|s| (s.installed.clone(), s.busy.clone(), s.note.clone()));
        let tools: Vec<&'static str> = TOOLS.into_iter().filter(|t| paths.contains_key(t)).collect();
        let view = View { tools, installed, busy };
        let mut todo = Vec::new();
        let mut login = None;

        egui::ScrollArea::vertical().id_salt("plugins-page").auto_shrink([false, false]).show(ui, |ui| {
            let width = (ui.available_width() - 48.0).clamp(320.0, 920.0);
            let side = ((ui.available_width() - width) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.add_space(26.0);
                    let title = FontId::new(30.0, egui::FontFamily::Name("title".into()));
                    ui.label(RichText::new("Pluginy").font(title).color(Color32::WHITE));
                    ui.label(RichText::new("Dodajesz raz i korzystają z nich Twoi asystenci.").color(theme::MUTED));
                    ui.add_space(12.0);
                    self.plugin_bar(ui);
                    if let Some((ok, text)) = &note {
                        ui.label(RichText::new(text).size(12.5).color(if *ok { theme::ADDED } else { theme::REMOVED }));
                    }
                    if view.tools.is_empty() {
                        ui.add_space(20.0);
                        ui.label("Nie widzę żadnego asystenta. Zainstaluj któregoś w „Konta i limity”.");
                        return;
                    }
                    let wanted = self.plugin_search.to_lowercase();
                    let found = |p: &&Plugin| {
                        wanted.is_empty() || format!("{} {} {}", p.title, p.hint, p.by).to_lowercase().contains(&wanted)
                    };
                    let mine: Vec<&Plugin> = CATALOG.iter().filter(|p| view.has_any(p.name)).filter(found).collect();
                    // wtyczki dodane poza programem też pokazujemy
                    let mut others: Vec<&String> = view
                        .installed
                        .values()
                        .flatten()
                        .filter(|n| CATALOG.iter().all(|p| p.name != n.as_str()))
                        .filter(|n| wanted.is_empty() || n.to_lowercase().contains(&wanted))
                        .collect();
                    others.sort();
                    others.dedup();

                    heading(ui, "Twoje pluginy");
                    if mine.is_empty() && others.is_empty() {
                        ui.label(RichText::new("Jeszcze nic nie dodałeś.").color(theme::MUTED));
                    }
                    for plugin in mine {
                        let meta = format!("{} · {}", view.where_is(plugin.name), kind_name(plugin.kind));
                        let tile = Tile { title: plugin.title, color: rgb(plugin.color), hint: None, meta };
                        let button = entry(ui, width, &tile, view.working(plugin.name), true);
                        view.menu(&button, plugin.name, Some(plugin), &mut todo, &mut login);
                    }
                    for name in others {
                        let meta = format!("{} · dodany poza programem", view.where_is(name));
                        let tile = Tile { title: name, color: Color32::from_rgb(90, 90, 100), hint: None, meta };
                        let button = entry(ui, width, &tile, view.working(name), true);
                        view.menu(&button, name, None, &mut todo, &mut login);
                    }

                    if self.plugin_tab == 0 {
                        for (section, label) in [(0, "Popularne"), (1, "Dla programistów")] {
                            let list: Vec<&Plugin> = CATALOG
                                .iter()
                                .filter(|p| p.section == section && !view.has_any(p.name))
                                .filter(found)
                                .collect();
                            if list.is_empty() {
                                continue;
                            }
                            heading(ui, label);
                            // dwie kolumny, a w wąskim oknie jedna
                            let columns = if width > 640.0 { 2 } else { 1 };
                            let cell = (width - 28.0 * (columns - 1) as f32) / columns as f32;
                            for pair in list.chunks(columns) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 28.0;
                                    for plugin in pair {
                                        let meta = format!("{} · {}", kind_name(plugin.kind), plugin.by);
                                        let tile = Tile {
                                            title: plugin.title,
                                            color: rgb(plugin.color),
                                            hint: Some(plugin.hint),
                                            meta,
                                        };
                                        let button = entry(ui, cell, &tile, view.working(plugin.name), false);
                                        view.menu(&button, plugin.name, Some(plugin), &mut todo, &mut login);
                                    }
                                });
                            }
                        }
                        ui.add_space(12.0);
                        let text = "Pluginy lokalne potrzebują zainstalowanego Node.js (nodejs.org).";
                        ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
                    }
                    ui.add_space(30.0);
                });
            });
        });

        self.custom_plugin(&ctx, &view.tools, &mut todo);
        for (tool, name, args) in todo {
            if let Some(exe) = paths.get(tool) {
                run(&ctx, paths.clone(), tool, exe.clone(), name, args);
            }
        }
        if let Some((tool, name)) = login {
            self.plugin_login(&ctx, tool, &name);
        }
    }

    /// Wyszukiwarka, zakładki i przycisk dodawania własnego pluginu.
    fn plugin_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let search = (ui.available_width() - 250.0).max(160.0);
            egui::Frame::new()
                .fill(Color32::from_white_alpha(12))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    let (icon, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    crate::topbar::draw(ui.painter(), crate::topbar::Icon::Search, icon.center(), theme::MUTED);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.plugin_search)
                            .frame(egui::Frame::NONE)
                            .hint_text("Szukaj")
                            .desired_width(search - 40.0),
                    );
                });
            fx::segmented(ui, &mut self.plugin_tab, &[(0, "Wszystkie".into()), (1, "Twoje".into())]);
            if theme::primary(ui, "+ Własny").clicked() {
                self.custom_open = true;
            }
        });
    }

    /// Okienko własnego pluginu: nazwa i adres albo pakiet npm.
    fn custom_plugin(&mut self, ctx: &egui::Context, tools: &[&'static str], todo: &mut Vec<Todo>) {
        if !self.custom_open {
            return;
        }
        let (mut add_it, mut close) = (false, false);
        let modal = egui::Modal::new(egui::Id::NULL.with("custom-plugin")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new("Własny plugin").size(18.0).strong());
            ui.label(RichText::new("Nazwa").size(12.0).color(theme::MUTED));
            ui.add(egui::TextEdit::singleline(&mut self.custom.0).hint_text("np. moj-plugin").desired_width(f32::INFINITY));
            ui.label(RichText::new("Adres serwera albo pakiet npm").size(12.0).color(theme::MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut self.custom.1)
                    .hint_text("https://… albo @firma/mcp")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let ready = !self.custom.0.trim().is_empty() && !self.custom.1.trim().is_empty();
                add_it = ui.add_enabled_ui(ready, |ui| theme::primary(ui, "Dodaj do wszystkich")).inner.clicked();
                close = fx::button(ui, "Anuluj").clicked();
            });
        });
        if add_it {
            let (name, what) = (self.custom.0.trim().to_string(), self.custom.1.trim().to_string());
            let what: &'static str = Box::leak(what.into_boxed_str());
            let kind = if what.starts_with("https://") || what.starts_with("http://") {
                Kind::Remote(what)
            } else {
                Kind::Npx(what)
            };
            for tool in tools {
                todo.push((tool, name.clone(), Some(add_args(tool, &name, kind))));
            }
            self.custom = Default::default();
        }
        if add_it || close || modal.should_close() {
            self.custom_open = false;
        }
    }
}

/// (narzędzie, plugin, argumenty dodawania albo `None` = usuń)
type Todo = (&'static str, String, Option<Vec<String>>);

struct View {
    tools: Vec<&'static str>,
    installed: HashMap<&'static str, HashSet<String>>,
    busy: HashSet<(&'static str, String)>,
}

impl View {
    fn has(&self, tool: &str, name: &str) -> bool {
        self.installed.get(tool).is_some_and(|n| n.contains(name))
    }

    fn has_any(&self, name: &str) -> bool {
        self.tools.iter().any(|t| self.has(t, name))
    }

    fn working(&self, name: &str) -> bool {
        self.busy.iter().any(|(_, n)| n == name)
    }

    fn where_is(&self, name: &str) -> String {
        let list: Vec<&str> = self.tools.iter().copied().filter(|t| self.has(t, name)).collect();
        if list.len() == self.tools.len() && list.len() > 1 {
            "Wszyscy asystenci".into()
        } else {
            list.join(", ")
        }
    }

    /// Menu pod „+” albo „…”: dla którego asystenta dodać, usunąć, zalogować.
    fn menu(
        &self,
        button: &egui::Response,
        name: &str,
        plugin: Option<&Plugin>,
        todo: &mut Vec<Todo>,
        login: &mut Option<(&'static str, String)>,
    ) {
        egui::Popup::menu(button).show(|ui| {
            ui.set_width(250.0);
            let missing: Vec<&'static str> = self.tools.iter().copied().filter(|t| !self.has(t, name)).collect();
            if let Some(p) = plugin
                && missing.len() > 1
                && ui.button(RichText::new("Dodaj do wszystkich").strong()).clicked()
            {
                for tool in &missing {
                    todo.push((tool, name.to_string(), Some(add_args(tool, name, p.kind))));
                }
                ui.close();
            }
            for tool in self.tools.iter().copied() {
                if self.busy.contains(&(tool, name.to_string())) {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(12.0));
                        ui.label(tool);
                    });
                } else if self.has(tool, name) {
                    if plugin.is_some_and(|p| p.login) && ui.button(format!("Zaloguj w {tool}")).clicked() {
                        *login = Some((tool, name.to_string()));
                        ui.close();
                    }
                    if ui.button(format!("✔ {tool}   ·   usuń")).clicked() {
                        todo.push((tool, name.to_string(), None));
                        ui.close();
                    }
                } else if let Some(p) = plugin
                    && ui.button(format!("Dodaj do {tool}")).clicked()
                {
                    todo.push((tool, name.to_string(), Some(add_args(tool, name, p.kind))));
                    ui.close();
                }
            }
        });
    }
}

struct Tile<'a> {
    title: &'a str,
    color: Color32,
    hint: Option<&'a str>,
    meta: String,
}

fn rgb(c: (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Remote(_) => "Serwer w sieci",
        Kind::Npx(_) => "Lokalny serwer",
    }
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(22.0);
    ui.label(RichText::new(text).size(15.0).strong().color(Color32::WHITE));
    ui.add_space(4.0);
}

/// Jeden wiersz: kafelek z literą, nazwa, opis, dopisek, linia pod spodem i przycisk po prawej.
fn entry(ui: &mut egui::Ui, width: f32, tile: &Tile, working: bool, installed: bool) -> egui::Response {
    let height = if tile.hint.is_some() { 72.0 } else { 54.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let id = ui.scope_id().with((tile.title, installed, "entry"));
    let button_rect = egui::Rect::from_center_size(rect.right_center() - Vec2::new(18.0, 0.0), Vec2::splat(30.0));
    let button = ui.interact(button_rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();

    let icon = egui::Rect::from_min_size(rect.left_top() + Vec2::new(0.0, 10.0), Vec2::splat(30.0));
    painter.rect_filled(icon, 8.0, tile.color);
    let dark = u32::from(tile.color.r()) * 3 + u32::from(tile.color.g()) * 6 + u32::from(tile.color.b()) > 1500;
    let letter = tile.title.chars().next().unwrap_or('?').to_uppercase().to_string();
    painter.text(
        icon.center(),
        egui::Align2::CENTER_CENTER,
        letter,
        FontId::proportional(16.0),
        if dark { Color32::from_rgb(25, 25, 28) } else { Color32::WHITE },
    );

    let left = rect.left() + 44.0;
    let room = rect.width() - 44.0 - 46.0;
    let line = |text: &str, size: f32, color: Color32, y: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let galley = painter.layout_job(job);
        painter.galley(egui::Pos2::new(left, rect.top() + y), galley, color);
    };
    line(tile.title, 14.5, Color32::WHITE, 6.0);
    match tile.hint {
        Some(hint) => {
            line(hint, 12.5, theme::MUTED, 27.0);
            line(&tile.meta, 12.0, Color32::from_gray(130), 46.0);
        }
        None => line(&tile.meta, 12.0, Color32::from_gray(135), 28.0),
    }
    painter.hline(left..=rect.right(), rect.bottom() - 1.0, egui::Stroke::new(1.0, Color32::from_white_alpha(18)));

    let c = button_rect.center();
    if button.hovered() {
        painter.rect_filled(button_rect, 8.0, Color32::from_white_alpha(22));
    }
    if working {
        ui.put(button_rect.shrink(7.0), egui::Spinner::new().size(14.0));
    } else if installed {
        for dx in [-6.0, 0.0, 6.0] {
            painter.circle_filled(c + Vec2::new(dx, 0.0), 1.6, theme::MUTED);
        }
    } else {
        let ink = egui::Stroke::new(1.6, theme::TEXT);
        painter.line_segment([c + Vec2::new(-6.0, 0.0), c + Vec2::new(6.0, 0.0)], ink);
        painter.line_segment([c + Vec2::new(0.0, -6.0), c + Vec2::new(0.0, 6.0)], ink);
    }
    button
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_codex_servers_without_subsections() {
        let config = "[mcp_servers.figma]\n[mcp_servers.figma.env]\n[mcp_servers.node_repl]\n[mcp_servers.\"a.b\"]\n[other]";
        let mut names: Vec<String> = codex_names(config).into_iter().collect();
        names.sort();
        assert_eq!(names, ["a.b", "figma"]);
    }

    #[test]
    fn builds_the_right_commands() {
        let a = add_args("Codex", "x", Kind::Npx("pkg"));
        assert_eq!(a, ["mcp", "add", "x", "--", "cmd", "/c", "npx", "-y", "pkg"]);
        let a = add_args("Claude Code", "x", Kind::Remote("https://a/b"));
        assert_eq!(a, ["mcp", "add", "--scope", "user", "--transport", "http", "x", "https://a/b"]);
        assert_eq!(add_args("Antigravity", "x", Kind::Remote("https://a/b")), ["mcp", "add", "x", "https://a/b"]);
    }

    /// Prawdziwe dodanie i usunięcie wpisu `larp-test` w każdym zainstalowanym narzędziu.
    #[test]
    #[ignore]
    fn adds_and_removes_in_every_tool() {
        let ctx = egui::Context::default();
        for a in crate::agents::detect(&ctx).into_iter().filter(|a| TOOLS.contains(&a.name)) {
            let args = add_args(a.name, "larp-test", Kind::Remote("https://mcp.context7.com/mcp"));
            let started = std::time::Instant::now();
            add(a.name, &a.exe, "larp-test", &args).unwrap();
            println!("{}: dodawanie trwalo {:.1} s", a.name, started.elapsed().as_secs_f32());
            let added = names(a.name, &a.exe).contains("larp-test");
            let removed = remove(a.name, &a.exe, "larp-test");
            let gone = !names(a.name, &a.exe).contains("larp-test");
            println!("{}: dodany={added} usuniety={} znikl={gone}", a.name, removed.is_ok());
            assert!(added && removed.is_ok() && gone, "{}", a.name);
        }
    }
}
