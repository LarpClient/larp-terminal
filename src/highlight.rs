//! Kolorowanie składni: jedno przejście po tekście, bez wyrażeń regularnych.

use eframe::egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use eframe::egui::{Color32, FontId};

const PLAIN: Color32 = Color32::from_rgb(214, 216, 224);
const COMMENT: Color32 = Color32::from_rgb(112, 122, 140);
const KEYWORD: Color32 = Color32::from_rgb(198, 140, 255);
const STRING: Color32 = Color32::from_rgb(150, 205, 125);
const NUMBER: Color32 = Color32::from_rgb(240, 165, 110);
const TYPE: Color32 = Color32::from_rgb(232, 196, 120);
const CALL: Color32 = Color32::from_rgb(110, 175, 250);

/// Większych plików nie kolorujemy.
const LIMIT: usize = 1_500_000;

#[derive(Default)]
struct Rules {
    line: &'static [&'static str],
    block: &'static [(&'static str, &'static str)],
    quotes: &'static [u8],
    keywords: &'static str,
    /// `'a` w Ruście to czas życia, nie napis.
    lifetimes: bool,
    /// Trzy cudzysłowy otwierają napis na wiele linii.
    triple: bool,
    /// HTML i XML: nazwy znaczników w kolorze słów kluczowych.
    tags: bool,
}

fn rules(language: &str) -> Option<Rules> {
    const C_LINE: &[&str] = &["//"];
    const C_BLOCK: &[(&str, &str)] = &[("/*", "*/")];
    const HASH: &[&str] = &["#"];
    let c = |keywords| Rules { line: C_LINE, block: C_BLOCK, quotes: b"\"'`", keywords, ..Default::default() };
    let hash = |keywords| Rules { line: HASH, quotes: b"\"'", keywords, ..Default::default() };
    Some(match language.to_ascii_lowercase().as_str() {
        "rs" | "rust" => Rules {
            quotes: b"\"'",
            lifetimes: true,
            ..c("as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while")
        },
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "javascript" | "typescript" => c("abstract any as async await boolean break case catch class const continue debugger default delete do else enum export extends false finally for from function get if implements import in instanceof interface let new null number of private protected public readonly return set static string super switch this throw true try type typeof undefined var void while yield"),
        "java" | "kt" | "kts" | "kotlin" | "gradle" | "cs" | "csharp" | "c#" => c("abstract as async await bool boolean break byte case catch char class const continue data default do double else enum extends false final finally float for foreach fun if implements import in int interface internal is long namespace new null object open override package private protected public readonly record return sealed short static string struct super switch this throw throws true try using val var virtual void when while"),
        "c" | "h" | "cpp" | "hpp" | "cc" | "c++" => Rules {
            quotes: b"\"'",
            ..c("auto bool break case catch char class const constexpr continue default define delete do double else enum extern false float for goto if include inline int long namespace new nullptr operator private protected public return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while")
        },
        "go" => c("break case chan const continue default defer else fallthrough false for func go goto if import interface map nil package range return select struct switch true type var"),
        "swift" | "php" => c("as break case catch class continue default defer do echo else enum extension false final for foreach func function guard if import in init let new nil null private protocol public return self static struct switch this throw true try var where while"),
        "css" | "scss" => Rules { block: C_BLOCK, quotes: b"\"'", ..Default::default() },
        "py" | "python" => Rules {
            triple: true,
            ..hash("False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return self try while with yield")
        },
        "sh" | "bash" | "shell" => hash("case do done elif else esac exit export fi for function if in local return then until while"),
        "ps1" | "powershell" => Rules {
            block: &[("<#", "#>")],
            ..hash("break catch continue do else elseif finally for foreach function if in param return switch throw try until while")
        },
        "toml" | "yaml" | "yml" | "properties" | "gitignore" | "ini" | "conf" | "rb" | "ruby" => {
            hash("true false null def end do if else elsif class module require return nil")
        }
        "lua" | "luau" => Rules {
            line: &["--"],
            block: &[("--[[", "]]"), ("[[", "]]")],
            quotes: b"\"'`",
            keywords: "and break continue do else elseif end export false for function if in local nil not or repeat return self then true type until while",
            ..Default::default()
        },
        "sql" => Rules {
            line: &["--"],
            block: C_BLOCK,
            quotes: b"\"'",
            keywords: "select from where insert into values update set delete create table drop alter and or not null order by group limit join left right inner on as SELECT FROM WHERE INSERT INTO VALUES UPDATE SET DELETE CREATE TABLE DROP ALTER AND OR NOT NULL ORDER BY GROUP LIMIT JOIN LEFT RIGHT INNER ON AS",
            ..Default::default()
        },
        "json" | "jsonc" => Rules { line: C_LINE, block: C_BLOCK, quotes: b"\"", keywords: "true false null", ..Default::default() },
        "bat" | "cmd" => Rules { line: &["REM ", "rem ", "::"], quotes: b"\"", keywords: "echo set if else for in do goto call exit not exist", ..Default::default() },
        "html" | "htm" | "xml" | "svg" => Rules { block: &[("<!--", "-->")], quotes: b"\"'", tags: true, ..Default::default() },
        _ => return None,
    })
}

struct Painter {
    job: LayoutJob,
    font: FontId,
    /// Gdzie w całym tekście zaczyna się właśnie kolorowany kawałek.
    base: usize,
}

impl Painter {
    /// Dokłada kawałek do `end`; sąsiednie tego samego koloru się sklejają.
    fn push(&mut self, end: usize, color: Color32) {
        let end = self.base + end;
        let start = self.job.sections.last().map_or(0, |s| s.byte_range.end.0);
        if end <= start {
            return;
        }
        // odstępy nie mają koloru, więc doklejamy je do poprzedniego kawałka: mniej kawałków, szybszy układ
        let blank = self.job.text.as_bytes()[start..end].iter().all(u8::is_ascii_whitespace);
        if let Some(last) = self.job.sections.last_mut()
            && (blank || last.format.color == color)
        {
            last.byte_range.end = ByteIndex(end);
            return;
        }
        let format = TextFormat { font_id: self.font.clone(), color, ..Default::default() };
        self.job.sections.push(LayoutSection::new(ByteIndex(start)..ByteIndex(end), format));
    }
}

fn line_end(code: &str, from: usize) -> usize {
    code[from..].find('\n').map_or(code.len(), |i| from + i)
}

/// Koniec napisu zaczynającego się w `from`; niedomknięty kończy się z linią.
fn string_end(code: &[u8], from: usize) -> usize {
    let quote = code[from];
    let mut i = from + 1;
    while i < code.len() {
        match code[i] {
            b'\\' => i += 2,
            b'\n' if quote != b'`' => return i,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    code.len()
}

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

fn markdown(code: &str, p: &mut Painter) {
    let mut at = 0;
    let mut fenced = false;
    for line in code.split_inclusive('\n') {
        let end = at + line.len();
        let start = line.trim_start();
        let fence = start.starts_with("```");
        let color = if fence || fenced {
            STRING
        } else if start.starts_with('#') {
            CALL
        } else if start.starts_with('>') {
            COMMENT
        } else {
            PLAIN
        };
        fenced ^= fence;
        p.push(end, color);
        at = end;
    }
}

pub fn highlight(code: &str, language: &str, size: f32) -> LayoutJob {
    let font = FontId::monospace(size);
    let mut p = Painter { job: LayoutJob { text: code.to_owned(), ..Default::default() }, font, base: 0 };
    let rules = if code.len() > LIMIT { None } else { rules(language) };
    if code.len() <= LIMIT && matches!(language.to_ascii_lowercase().as_str(), "md" | "markdown") {
        markdown(code, &mut p);
    } else if let Some(rules) = rules {
        if rules.tags {
            page(code, &rules, &mut p);
        } else {
            lex(code, &rules, &mut p);
        }
    }
    p.base = 0;
    p.push(code.len(), PLAIN);
    p.job
}

/// Strona HTML: wnętrze <script> i <style> kolorujemy jak JavaScript i CSS.
fn page(code: &str, html: &Rules, p: &mut Painter) {
    // zmiana wielkości liter ASCII nie przesuwa bajtów, więc pozycje pasują do oryginału
    let lower = code.to_ascii_lowercase();
    let mut at = 0;
    while at < code.len() {
        let next = [("<script", "</script", "js"), ("<style", "</style", "css")]
            .into_iter()
            .filter_map(|(open, close, language)| Some((at + lower[at..].find(open)?, close, language)))
            .min_by_key(|found| found.0);
        let Some((open, close, language)) = next else { break };
        let inside = lower[open..].find('>').map_or(code.len(), |n| open + n + 1);
        let end = lower[inside..].find(close).map_or(code.len(), |n| inside + n);
        p.base = at;
        lex(&code[at..inside], html, p);
        if let Some(rules) = rules(language) {
            p.base = inside;
            lex(&code[inside..end], &rules, p);
            p.push(end - inside, PLAIN);
        }
        at = end;
    }
    p.base = at;
    lex(&code[at..], html, p);
}

fn lex(code: &str, rules: &Rules, p: &mut Painter) {
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let rest = &bytes[i..];
        if let Some((open, close)) = rules.block.iter().find(|(o, _)| rest.starts_with(o.as_bytes())) {
            let from = i + open.len();
            let end = code[from..].find(close).map_or(code.len(), |n| from + n + close.len());
            p.push(i, PLAIN);
            p.push(end, if open.ends_with("[[") && !open.starts_with("--") { STRING } else { COMMENT });
            i = end;
        } else if rules.line.iter().any(|m| rest.starts_with(m.as_bytes())) {
            let end = line_end(code, i);
            p.push(i, PLAIN);
            p.push(end, COMMENT);
            i = end;
        } else if rules.triple && (rest.starts_with(b"\"\"\"") || rest.starts_with(b"'''")) {
            let close = &code[i..i + 3];
            let end = code[i + 3..].find(close).map_or(code.len(), |n| i + 6 + n);
            p.push(i, PLAIN);
            p.push(end, STRING);
            i = end;
        } else if rules.tags && c == b'<' && rest.get(1).is_some_and(|&n| n.is_ascii_alphabetic() || n == b'/') {
            let mut end = i + 2;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-') {
                end += 1;
            }
            p.push(i, PLAIN);
            p.push(end, KEYWORD);
            i = end;
        } else if rules.quotes.contains(&c) && (!rules.tags || bytes[..i].trim_ascii_end().ends_with(b"=")) {
            // czas życia: apostrof, który nie domyka się po jednym znaku
            let lifetime = rules.lifetimes
                && c == b'\''
                && rest.get(1).is_some_and(|&n| n != b'\\')
                && code[i + 1..].chars().nth(1) != Some('\'');
            if lifetime {
                i += 1;
                continue;
            }
            let end = string_end(bytes, i).min(code.len());
            // klucz w JSON-ie ma inny kolor niż wartość
            let key = rules.keywords == "true false null" && code[end..].trim_start().starts_with(':');
            p.push(i, PLAIN);
            p.push(end, if key { CALL } else { STRING });
            i = end;
        } else if c.is_ascii_digit() {
            let mut end = i + 1;
            while end < bytes.len() && (word_byte(bytes[end]) || bytes[end] == b'.' && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)) {
                end += 1;
            }
            p.push(i, PLAIN);
            p.push(end, NUMBER);
            i = end;
        } else if word_byte(c) {
            let mut end = i + 1;
            while end < bytes.len() && word_byte(bytes[end]) {
                end += 1;
            }
            let word = &code[i..end];
            let color = if rules.keywords.split(' ').any(|k| k == word) {
                KEYWORD
            } else if matches!(bytes.get(end), Some(b'(')) || bytes.get(end) == Some(&b'!') && bytes.get(end + 1) == Some(&b'(') {
                CALL
            } else if c.is_ascii_uppercase() {
                TYPE
            } else {
                PLAIN
            };
            p.push(i, PLAIN);
            p.push(end, color);
            i = end;
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color_of(job: &LayoutJob, part: &str) -> Color32 {
        let at = job.text.find(part).unwrap();
        job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap().format.color
    }

    /// Kawałki muszą pokryć cały tekst po kolei i nie rozcinać polskich liter.
    fn covers(job: &LayoutJob) {
        let mut at = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, at);
            at = s.byte_range.end.0;
            assert!(job.text.is_char_boundary(at));
        }
        assert_eq!(at, job.text.len());
    }

    #[test]
    fn colors_rust() {
        let job = highlight("fn zażółć<'a>(x: &'a str) -> Vec<u8> { // tak\n  print!(\"ą\"); let c = 'ś'; 42 }", "rs", 13.0);
        covers(&job);
        assert_eq!(color_of(&job, "fn"), KEYWORD);
        assert_eq!(color_of(&job, "Vec"), TYPE);
        assert_eq!(color_of(&job, "// tak"), COMMENT);
        assert_eq!(color_of(&job, "print"), CALL);
        assert_eq!(color_of(&job, "\"ą\""), STRING);
        assert_eq!(color_of(&job, "'ś'"), STRING);
        assert_eq!(color_of(&job, "str"), PLAIN);
        assert_eq!(color_of(&job, "42"), NUMBER);
    }

    #[test]
    fn colors_scripts_inside_pages() {
        let job = highlight("<p>it's ą</p><SCRIPT>const a = 1; // x\n</script><style>b{}</style><a href=\"q\">", "html", 13.0);
        covers(&job);
        assert_eq!(color_of(&job, "<p"), KEYWORD);
        assert_eq!(color_of(&job, "s ą"), PLAIN);
        assert_eq!(color_of(&job, "const"), KEYWORD);
        assert_eq!(color_of(&job, "// x"), COMMENT);
        assert_eq!(color_of(&job, "\"q\""), STRING);
    }

    #[test]
    fn survives_broken_and_unknown_input() {
        for (code, language) in [
            ("\"nie domknięty\\", "js"),
            ("/* bez końca ą", "rs"),
            ("x = '''ą", "py"),
            ("--[[ ą ]] local y = [[z]]", "lua"),
            ("'", "rs"),
            ("<script>'niedomknięte", "html"),
            ("<style", "html"),
            ("# Tytuł\n```\nkod\n```", "md"),
            ("cokolwiek ąę", "xyz"),
            ("", "rs"),
        ] {
            covers(&highlight(code, language, 13.0));
        }
    }
}
