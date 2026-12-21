//! Zużycie tokenów na projekt i limity, z plików, które narzędzia zapisują na dysku.
//! Czytamy tylko liczby i ścieżki projektów; nic nigdzie nie wysyłamy.

use crate::settings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Clone, Copy, Default)]
pub struct Tokens {
    /// Wysłane i nowo zapisane w pamięci podręcznej.
    pub input: u64,
    pub output: u64,
    /// Odczytane z pamięci podręcznej (dużo tańsze).
    pub cached: u64,
}

impl Tokens {
    pub fn main(&self) -> u64 {
        self.input + self.output
    }

    fn add(&mut self, other: Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.cached += other.cached;
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Limit {
    pub label: String,
    pub used: f32,
    /// Czas uniksowy odnowienia.
    pub resets: u64,
}

#[derive(Default, Clone)]
pub struct Report {
    /// (folder projektu, narzędzie, model) -> tokeny
    pub tokens: BTreeMap<(PathBuf, &'static str, String), Tokens>,
    pub limits: HashMap<&'static str, Vec<Limit>>,
    pub ready: bool,
}

impl Report {
    /// Tokeny narzędzia w folderze i jego podfolderach.
    pub fn for_project(&self, root: &Path, agent: &str) -> Tokens {
        let root = normal(root);
        let mut sum = Tokens::default();
        for ((dir, name, _), t) in &self.tokens {
            if *name == agent && normal(dir).starts_with(&root) {
                sum.add(*t);
            }
        }
        sum
    }

    /// Suma na każdy model ze wszystkich projektów, od największej.
    pub fn by_model(&self) -> Vec<(&'static str, String, Tokens)> {
        let mut map: BTreeMap<(&'static str, String), Tokens> = BTreeMap::new();
        for ((_, agent, model), t) in &self.tokens {
            map.entry((*agent, model.clone())).or_default().add(*t);
        }
        let mut out: Vec<_> = map.into_iter().map(|((a, m), t)| (a, m, t)).collect();
        out.sort_by_key(|row| std::cmp::Reverse(row.2.main()));
        out
    }

    /// Suma na projekt i narzędzie (bez podziału na modele).
    pub fn by_project(&self) -> Vec<((PathBuf, &'static str), Tokens)> {
        let mut map: BTreeMap<(PathBuf, &'static str), Tokens> = BTreeMap::new();
        for ((dir, agent, _), t) in &self.tokens {
            map.entry((dir.clone(), *agent)).or_default().add(*t);
        }
        let mut out: Vec<_> = map.into_iter().collect();
        out.sort_by_key(|row| std::cmp::Reverse(row.1.main()));
        out
    }
}

fn normal(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().to_lowercase().replace('/', "\\"))
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub fn short(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1} tys.", n as f64 / 1e3),
        _ => format!("{:.1} mln", n as f64 / 1e6),
    }
}

pub struct Usage {
    pub report: Arc<Mutex<Arc<Report>>>,
}

impl Usage {
    pub fn start(ctx: &eframe::egui::Context) -> Self {
        let report: Arc<Mutex<Arc<Report>>> = Arc::default();
        let shared = report.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut scanner = Scanner::load();
            let mut saved: Option<std::time::Instant> = None;
            loop {
                let next = scanner.scan();
                *shared.lock().unwrap() = Arc::new(next);
                ctx.request_repaint();
                // zapis na dysk, żeby następny start nie czytał wszystkich logów od nowa
                if scanner.changed && saved.is_none_or(|at| at.elapsed() > Duration::from_secs(120)) {
                    scanner.save();
                    saved = Some(std::time::Instant::now());
                }
                // przy schowanym oknie nikt nie patrzy: liczymy dopiero po powrocie albo co 5 minut
                let start = std::time::Instant::now();
                loop {
                    std::thread::sleep(Duration::from_secs(5));
                    let wait = if crate::past::paused() { 300 } else { 30 };
                    if start.elapsed() >= Duration::from_secs(wait) {
                        break;
                    }
                }
            }
        });
        Self { report }
    }
}

/// Zmień, gdy zmienia się kształt danych w pamięci podręcznej.
const CACHE_VERSION: u32 = 1;

fn cache_file() -> PathBuf {
    home().join(".larp-terminal").join("usage.json")
}

type Stamp = (SystemTime, u64);

/// Wynik z jednego pliku, żeby nie czytać w kółko tych samych logów.
#[derive(Serialize, Deserialize, Default, Clone)]
struct FileData {
    project: PathBuf,
    /// Claude: odpowiedź -> tokeny (ta sama bywa w kilku liniach i plikach).
    replies: HashMap<String, (String, Tokens)>,
    /// Codex: model -> tokeny.
    models: BTreeMap<String, Tokens>,
    limits: Option<(SystemTime, Vec<Limit>)>,
    /// Ile bajtów pliku już przeczytano.
    offset: u64,
    /// Codex: bieżący model i ostatnia suma narastająca.
    model: String,
    before: Tokens,
}

#[derive(Default)]
struct Scanner {
    cache: HashMap<PathBuf, (Stamp, FileData)>,
    /// Czy od ostatniego zapisu coś doszło.
    changed: bool,
}

fn jsonl_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                jsonl_files(&p, depth - 1, out);
            }
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()
}

impl Scanner {
    fn load() -> Self {
        let text = std::fs::read_to_string(cache_file()).unwrap_or_default();
        let cache = serde_json::from_str::<(u32, Vec<(PathBuf, Stamp, FileData)>)>(&text)
            .ok()
            .filter(|(version, _)| *version == CACHE_VERSION)
            .map(|(_, list)| list.into_iter().map(|(p, s, d)| (p, (s, d))).collect())
            .unwrap_or_default();
        Self { cache, changed: false }
    }

    fn save(&mut self) {
        // pliki, których już nie ma, nie zostają w pamięci
        self.cache.retain(|path, _| path.is_file());
        let list: Vec<(&PathBuf, &Stamp, &FileData)> = self.cache.iter().map(|(p, (s, d))| (p, s, d)).collect();
        let Ok(text) = serde_json::to_string(&(CACHE_VERSION, list)) else { return };
        let file = cache_file();
        let part = file.with_extension("part");
        let done = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, &file));
        if done.is_ok() {
            self.changed = false;
        }
    }

    fn file(&mut self, path: &Path, parse: fn(&Path, &mut FileData)) -> Option<&FileData> {
        let meta = path.metadata().ok()?;
        let stamp = (meta.modified().ok()?, meta.len());
        if self.cache.get(path).is_none_or(|(s, _)| *s != stamp) {
            let mut data = self.cache.remove(path).map(|(_, d)| d).unwrap_or_default();
            // plik krótszy niż poprzednio: ktoś go napisał od nowa
            if data.offset > meta.len() {
                data = FileData::default();
            }
            parse(path, &mut data);
            self.cache.insert(path.to_path_buf(), (stamp, data));
            self.changed = true;
        }
        self.cache.get(path).map(|(_, d)| d)
    }

    fn scan(&mut self) -> Report {
        let mut report = Report { ready: true, ..Default::default() };

        let mut files = Vec::new();
        jsonl_files(&home().join(".claude/projects"), 3, &mut files);
        for path in &files {
            self.file(path, parse_claude);
        }
        // ta sama odpowiedź bywa w kilku plikach: liczymy ją raz
        let mut seen: HashSet<&str> = HashSet::new();
        for path in &files {
            let Some((_, data)) = self.cache.get(path) else { continue };
            for (id, (model, t)) in &data.replies {
                if t.main() > 0 && seen.insert(id.as_str()) {
                    let key = (data.project.clone(), "Claude Code", model.clone());
                    report.tokens.entry(key).or_default().add(*t);
                }
            }
        }

        let mut files = Vec::new();
        jsonl_files(&home().join(".codex/sessions"), 4, &mut files);
        let mut newest: Option<(SystemTime, Vec<Limit>)> = None;
        for path in files {
            let Some(data) = self.file(&path, parse_codex) else { continue };
            for (model, t) in &data.models {
                let key = (data.project.clone(), "Codex", model.clone());
                report.tokens.entry(key).or_default().add(*t);
            }
            if let Some((at, limits)) = &data.limits
                && newest.as_ref().is_none_or(|(t, _)| at > t) {
                    newest = Some((*at, limits.clone()));
                }
        }
        if let Some((_, limits)) = newest {
            report.limits.insert("Codex", limits);
        }

        opencode(&mut report);
        if let Some(limits) = agy_limits() {
            report.limits.insert("Antigravity", limits);
        }

        if let Some(limits) = claude_limits() {
            report.limits.insert("Claude Code", limits);
        }
        report
    }
}

/// Wywołuje `each` dla nowych linii zawierających któryś z fragmentów.
/// Zwraca miejsce, od którego czytać następnym razem (po ostatniej pełnej linii).
fn lines(path: &Path, mut offset: u64, needles: &[&str], mut each: impl FnMut(Value)) -> u64 {
    let Ok(mut file) = std::fs::File::open(path) else { return offset };
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return offset;
    }
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            // niedokończoną linię przeczytamy, gdy narzędzie dopisze resztę
            Ok(n) if n > 0 && line.ends_with(b"\n") => offset += n as u64,
            _ => return offset,
        }
        let Ok(text) = std::str::from_utf8(&line) else { continue };
        if needles.iter().any(|n| text.contains(n))
            && let Ok(v) = serde_json::from_str(text)
        {
            each(v);
        }
    }
}

fn parse_claude(path: &Path, data: &mut FileData) {
    let offset = data.offset;
    let end = lines(path, offset, &["\"usage\""], |v| {
        let usage = &v["message"]["usage"];
        if !usage.is_object() {
            return;
        }
        let n = |k: &str| usage[k].as_u64().unwrap_or(0);
        if data.project.as_os_str().is_empty() {
            data.project = PathBuf::from(v["cwd"].as_str().unwrap_or_default());
        }
        let id = v["requestId"].as_str().or(v["message"]["id"].as_str()).or(v["uuid"].as_str());
        let model = v["message"]["model"].as_str().unwrap_or("?").to_string();
        data.replies.insert(
            id.unwrap_or_default().to_string(),
            (
                model,
                Tokens {
                    input: n("input_tokens") + n("cache_creation_input_tokens"),
                    output: n("output_tokens"),
                    cached: n("cache_read_input_tokens"),
                },
            ),
        );
    });
    data.offset = end;
}

fn parse_codex(path: &Path, data: &mut FileData) {
    let modified = path.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
    // log podaje sumę narastająco, więc każdemu modelowi liczymy przyrost
    let offset = data.offset;
    let end = lines(path, offset, &["\"session_meta\"", "\"turn_context\"", "\"token_count\""], |v| {
        let p = &v["payload"];
        if v["type"] == "session_meta" {
            data.project = PathBuf::from(p["cwd"].as_str().unwrap_or_default());
            return;
        }
        if v["type"] == "turn_context" {
            if let Some(m) = p["model"].as_str() {
                data.model = m.to_string();
            }
            return;
        }
        let total = &p["info"]["total_token_usage"];
        if total.is_object() {
            let n = |k: &str| total[k].as_u64().unwrap_or(0);
            let cached = n("cached_input_tokens");
            let now = Tokens { input: n("input_tokens").saturating_sub(cached), output: n("output_tokens"), cached };
            let step = Tokens {
                input: now.input.saturating_sub(data.before.input),
                output: now.output.saturating_sub(data.before.output),
                cached: now.cached.saturating_sub(data.before.cached),
            };
            data.before = now;
            if step.main() > 0 {
                data.models.entry(if data.model.is_empty() { "?".into() } else { data.model.clone() }).or_default().add(step);
            }
        }
        let limits: Vec<Limit> = ["primary", "secondary"]
            .iter()
            .filter_map(|key| {
                let l = &p["rate_limits"][*key];
                Some(Limit {
                    label: window_name(l["window_minutes"].as_u64()?),
                    used: l["used_percent"].as_f64()? as f32,
                    resets: l["resets_at"].as_u64().unwrap_or(0),
                })
            })
            .collect();
        if !limits.is_empty() {
            data.limits = Some((modified, limits));
        }
    });
    data.offset = end;
}

fn window_name(minutes: u64) -> String {
    match minutes {
        0..=1439 => format!("{} godz.", minutes / 60),
        10080 => "Tydzień".into(),
        43200 => "Miesiąc".into(),
        _ => format!("{} dni", minutes / 1440),
    }
}

fn opencode(report: &mut Report) {
    let db = home().join(".local/share/opencode/opencode.db");
    let Ok(conn) = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return;
    };
    let Ok(mut query) = conn.prepare(
        "select directory, sum(tokens_input + tokens_cache_write), sum(tokens_output + tokens_reasoning), \
         sum(tokens_cache_read), coalesce(model, '') from session_v2 group by directory, model",
    ) else {
        return;
    };
    let rows = query.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?))
    });
    for (dir, input, output, cached, model) in rows.into_iter().flatten().flatten() {
        let model = serde_json::from_str::<Value>(&model)
            .ok()
            .and_then(|m| m["id"].as_str().map(String::from))
            .unwrap_or_else(|| "?".into());
        let t = Tokens { input: input as u64, output: output as u64, cached: cached as u64 };
        if t.main() > 0 {
            report.tokens.entry((PathBuf::from(dir), "OpenCode", model)).or_default().add(t);
        }
    }
}

/// Czas w zapisie `2026-12-26T10:13:00Z` jako uniksowy.
fn unix_time(text: &str) -> Option<u64> {
    let mut parts = text.split(['-', 'T', ':', 'Z', '.']).map(str::parse::<i64>);
    let mut next = || parts.next()?.ok();
    let (year, month, day, hour, minute, second) = (next()?, next()?, next()?, next()?, next()?, next()?);
    // dni od 1970-01-01 (algorytm Howarda Hinnanta)
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

/// Linijki `agy usage`: grupa modeli, okno, ile zostało, kiedy się odnowi (rozdzielone tabulatorami).
fn parse_agy_usage(text: &str) -> Vec<Limit> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split('\t').map(str::trim);
            let (group, window, left, resets) = (fields.next()?, fields.next()?, fields.next()?, fields.next());
            let left: f32 = left.strip_suffix('%')?.parse().ok()?;
            let window = if window.starts_with("Weekly") {
                "tydzień"
            } else if window.starts_with("Daily") {
                "dzień"
            } else {
                window.trim_end_matches(" Limit Remaining")
            };
            Some(Limit {
                label: format!("{} · {window}", group.trim_end_matches(" Models")),
                used: 100.0 - left,
                resets: resets.and_then(unix_time).unwrap_or(0),
            })
        })
        .collect()
}

/// Pytamy `agy usage` najwyżej co 5 minut: nie zużywa limitu, ale program jest duży.
fn agy_limits() -> Option<Vec<Limit>> {
    static LAST: std::sync::Mutex<Option<(std::time::Instant, Vec<Limit>)>> = std::sync::Mutex::new(None);
    if cfg!(test) {
        return None;
    }
    let mut last = LAST.lock().unwrap();
    if last.as_ref().is_none_or(|(at, _)| at.elapsed() > std::time::Duration::from_secs(300)) {
        let mut cmd = std::process::Command::new(crate::agents::find_agy()?);
        cmd.arg("usage");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let limits = cmd.output().ok().map(|o| parse_agy_usage(&String::from_utf8_lossy(&o.stdout)));
        *last = Some((std::time::Instant::now(), limits.unwrap_or_default()));
    }
    last.as_ref().map(|(_, l)| l.clone()).filter(|l| !l.is_empty())
}

fn claude_limits() -> Option<Vec<Limit>> {
    let text = std::fs::read_to_string(settings::file("limits")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let out: Vec<Limit> = [("five_hour", "5 godz."), ("seven_day", "Tydzień")]
        .iter()
        .filter_map(|(key, label)| {
            Some(Limit {
                label: (*label).into(),
                used: v[*key]["used_percentage"].as_f64()? as f32,
                resets: v[*key]["resets_at"].as_u64().unwrap_or(0),
            })
        })
        .collect();
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_antigravity_usage() {
        let limits = parse_agy_usage("Gemini Models\tWeekly Limit Remaining\t25%\t2026-12-26T10:13:00Z\nbzdura");
        assert_eq!(limits.len(), 1);
        assert!(limits[0].used == 75.0 && limits[0].label == "Gemini · tydzień");
        assert_eq!(unix_time("1970-01-02T00:00:01Z"), Some(86_401));
        assert_eq!(unix_time("2026-01-01T00:00:00Z"), Some(1_767_225_600));
    }

    /// Dopisane linie liczą się raz, a niedokończona czeka na resztę.
    #[test]
    fn reads_only_appended_lines() {
        let path = std::env::temp_dir().join(format!("larp-usage-{}.jsonl", std::process::id()));
        let line = |id: u32| format!("{{\"requestId\":\"{id}\",\"message\":{{\"model\":\"m\",\"usage\":{{\"output_tokens\":5}}}}}}");
        std::fs::write(&path, format!("{}\n{}", line(1), line(2))).unwrap();
        let mut data = FileData::default();
        parse_claude(&path, &mut data);
        assert_eq!(data.replies.len(), 1);
        std::fs::write(&path, format!("{}\n{}\n{}\n", line(1), line(2), line(3))).unwrap();
        parse_claude(&path, &mut data);
        assert_eq!(data.replies.len(), 3);
        std::fs::remove_file(&path).unwrap();
    }

    /// Na prawdziwych logach: po zapisie na dysk te same liczby, a czyta się ułamek tego co za pierwszym razem.
    #[test]
    #[ignore]
    fn cache_gives_the_same_numbers_faster() {
        let total = |r: &Report| r.tokens.values().fold(0u64, |sum, t| sum + t.main() + t.cached);
        let _ = std::fs::remove_file(cache_file());
        let start = std::time::Instant::now();
        let mut first = Scanner::load();
        let before = total(&first.scan());
        println!("bez pamieci: {:.1} s", start.elapsed().as_secs_f32());
        first.save();
        let start = std::time::Instant::now();
        let after = total(&Scanner::load().scan());
        println!("z pamiecia: {:.2} s", start.elapsed().as_secs_f32());
        // logi mogły w międzyczasie urosnąć, ale nie zmaleć
        assert!(after >= before && after - before < before / 100, "{before} {after}");
    }

    /// Prawdziwe logi z tego komputera: skan nie może się wywrócić.
    #[test]
    fn scans_local_logs() {
        let report = Scanner::default().scan();
        let mut per_agent: BTreeMap<&str, u64> = BTreeMap::new();
        for (agent, model, t) in report.by_model() {
            println!("model {model}: {}", short(t.main()));
            *per_agent.entry(agent).or_default() += t.main();
        }
        for (agent, total) in per_agent {
            println!("{agent}: {}", short(total));
        }
        for (agent, limits) in &report.limits {
            for l in limits {
                println!("limit {agent} {}: {}%", l.label, l.used);
            }
        }
    }
}
