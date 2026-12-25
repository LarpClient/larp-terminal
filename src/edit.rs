//! Operacje na tekście dla edytora: wcięcia, komentarze, przenoszenie linii, szukanie i lista funkcji.
//! Wszystkie pozycje to numery znaków (nie bajtów), bo tak liczy je pole tekstowe.

/// Tekst po operacji i to, co ma być potem zaznaczone.
pub struct Edit {
    pub text: String,
    pub from: usize,
    pub to: usize,
}

/// (linia, kolumna) od zera.
pub fn line_col(text: &str, index: usize) -> (usize, usize) {
    let (mut line, mut col) = (0, 0);
    for c in text.chars().take(index) {
        if c == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Numer znaku dla linii i kolumny; kolumna za końcem linii staje na końcu.
pub fn index_of(text: &str, line: usize, col: usize) -> usize {
    let mut index = 0;
    for (n, part) in text.split('\n').enumerate() {
        let len = part.chars().count();
        if n == line {
            return index + col.min(len);
        }
        index += len + 1;
    }
    index.saturating_sub(1)
}

fn lines(text: &str) -> Vec<String> {
    text.split('\n').map(String::from).collect()
}

/// Pierwsza i ostatnia linia objęta zaznaczeniem. Zaznaczenie kończące się na początku linii jej nie obejmuje.
pub fn span(text: &str, from: usize, to: usize) -> (usize, usize) {
    let first = line_col(text, from).0;
    let (mut last, col) = line_col(text, to);
    if last > first && col == 0 {
        last -= 1;
    }
    (first, last)
}

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Jednostka wcięcia używana w pliku: tabulator albo tyle spacji, ile ma najpłytsze wcięcie.
pub fn indent_unit(text: &str) -> String {
    let mut smallest = 0;
    for line in text.lines() {
        if line.starts_with('\t') {
            return "\t".into();
        }
        let spaces = line.len() - line.trim_start_matches(' ').len();
        // pojedyncze spacje to zwykle gwiazdki w komentarzach, nie wcięcia
        if spaces >= 2 && !line.trim().is_empty() && (smallest == 0 || spaces < smallest) {
            smallest = spaces;
        }
    }
    " ".repeat(if smallest == 0 { 4 } else { smallest.min(8) })
}

/// Enter: nowa linia z wcięciem jak wyżej, głębiej po `{`, `(`, `[` i (w Pythonie) `:`.
pub fn newline(text: &str, from: usize, to: usize, python: bool) -> Edit {
    let chars: Vec<char> = text.chars().collect();
    let before: String = chars[..from].iter().collect();
    let after: String = chars[to.min(chars.len())..].iter().collect();
    let line = before.rsplit('\n').next().unwrap_or_default();
    let base = indent_of(line).to_string();
    let last = line.trim_end().chars().next_back();
    let deeper = matches!(last, Some('{' | '(' | '[')) || (python && last == Some(':'));
    let mut insert = format!("\n{base}");
    if deeper {
        insert.push_str(&indent_unit(text));
    }
    let cursor = from + insert.chars().count();
    // między nawiasami zamykający schodzi do własnej linii
    let closes = matches!(
        (last, after.chars().next()),
        (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']'))
    );
    if closes {
        insert.push('\n');
        insert.push_str(&base);
    }
    Edit { text: format!("{before}{insert}{after}"), from: cursor, to: cursor }
}

/// Tab i Shift+Tab. Bez zaznaczenia wielu linii Tab wstawia wcięcie w miejscu kursora.
pub fn tab(text: &str, from: usize, to: usize, out: bool) -> Edit {
    let unit = indent_unit(text);
    let (first, last) = span(text, from, to);
    if !out && first == last {
        let chars: Vec<char> = text.chars().collect();
        let before: String = chars[..from].iter().collect();
        let after: String = chars[to..].iter().collect();
        let cursor = from + unit.chars().count();
        return Edit { text: format!("{before}{unit}{after}"), from: cursor, to: cursor };
    }
    let (start, end) = (line_col(text, from), line_col(text, to));
    let mut all = lines(text);
    let (mut shift_start, mut shift_end) = (0isize, 0isize);
    for n in first..=last {
        let change = if out {
            let cut = if all[n].starts_with('\t') {
                1
            } else {
                (all[n].len() - all[n].trim_start_matches(' ').len()).min(unit.len().max(1))
            };
            all[n].drain(..cut);
            -(cut as isize)
        } else if all[n].is_empty() {
            0
        } else {
            all[n].insert_str(0, &unit);
            unit.chars().count() as isize
        };
        if n == start.0 {
            shift_start = change;
        }
        if n == end.0 {
            shift_end = change;
        }
    }
    let text = all.join("\n");
    let moved = |(line, col): (usize, usize), by: isize| index_of(&text, line, col.saturating_add_signed(by));
    let (from, to) = (moved(start, shift_start), moved(end, shift_end));
    Edit { from, to, text }
}

/// Znak komentarza do końca linii dla danego rozszerzenia.
pub fn comment_mark(extension: &str) -> Option<&'static str> {
    Some(match extension.to_ascii_lowercase().as_str() {
        "rs" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "java" | "kt" | "kts" | "c" | "h" | "cpp" | "hpp"
        | "cs" | "go" | "swift" | "scss" | "php" | "gradle" => "//",
        "py" | "sh" | "toml" | "yml" | "yaml" | "ps1" | "rb" | "gitignore" | "properties" => "#",
        "lua" | "luau" | "sql" => "--",
        "bat" | "cmd" => "REM",
        _ => return None,
    })
}

/// Ctrl+/: zakomentowuje zaznaczone linie albo, gdy wszystkie już są, odkomentowuje.
pub fn toggle_comment(text: &str, from: usize, to: usize, mark: &str) -> Edit {
    let (first, last) = span(text, from, to);
    let (start, end) = (line_col(text, from), line_col(text, to));
    let mut all = lines(text);
    let used: Vec<usize> = (first..=last).filter(|&n| !all[n].trim().is_empty()).collect();
    let remove = !used.is_empty() && used.iter().all(|&n| all[n].trim_start().starts_with(mark));
    // wspólne wcięcie, żeby znaczki stały w jednej kolumnie
    let column = used.iter().map(|&n| indent_of(&all[n]).len()).min().unwrap_or(0);
    let mut shifts = (0isize, 0isize);
    for &n in &used {
        let change = if remove {
            let at = indent_of(&all[n]).len();
            let mut length = mark.len();
            if all[n][at + length..].starts_with(' ') {
                length += 1;
            }
            all[n].drain(at..at + length);
            -(length as isize)
        } else {
            all[n].insert_str(column, &format!("{mark} "));
            mark.len() as isize + 1
        };
        if n == start.0 {
            shifts.0 = change;
        }
        if n == end.0 {
            shifts.1 = change;
        }
    }
    let text = all.join("\n");
    let moved = |(line, col): (usize, usize), by: isize| index_of(&text, line, col.saturating_add_signed(by));
    let (from, to) = (moved(start, shifts.0), moved(end, shifts.1));
    Edit { from, to, text }
}

/// Ctrl+D: kopia zaznaczonych linii pod spodem.
pub fn duplicate(text: &str, from: usize, to: usize) -> Edit {
    let (first, last) = span(text, from, to);
    let (start, end) = (line_col(text, from), line_col(text, to));
    let mut all = lines(text);
    let block: Vec<String> = all[first..=last].to_vec();
    let count = block.len();
    all.splice(last + 1..last + 1, block);
    let text = all.join("\n");
    let from = index_of(&text, start.0 + count, start.1);
    let to = index_of(&text, end.0 + count, end.1);
    Edit { text, from, to }
}

/// Alt+strzałka: przenosi zaznaczone linie o jedną w górę albo w dół.
pub fn move_lines(text: &str, from: usize, to: usize, up: bool) -> Option<Edit> {
    let (first, last) = span(text, from, to);
    let (start, end) = (line_col(text, from), line_col(text, to));
    let mut all = lines(text);
    if (up && first == 0) || (!up && last + 1 >= all.len()) {
        return None;
    }
    if up {
        all[first - 1..=last].rotate_left(1);
    } else {
        all[first..=last + 1].rotate_right(1);
    }
    let text = all.join("\n");
    let step = |line: usize| if up { line - 1 } else { line + 1 };
    let from = index_of(&text, step(start.0), start.1);
    let to = index_of(&text, step(end.0), end.1);
    Some(Edit { text, from, to })
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Wszystkie trafienia jako zakresy znaków, bez nakładania. Wielkość liter nie ma znaczenia.
pub fn find_all(text: &str, query: &str) -> Vec<(usize, usize)> {
    let needle: Vec<char> = query.chars().map(lower).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let hay: Vec<char> = text.chars().map(lower).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay.len() && out.len() < 5000 {
        if hay[i..i + needle.len()] == needle[..] {
            out.push((i, i + needle.len()));
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Podmienia podane zakresy (posortowane, bez nakładania).
pub fn replace(text: &str, ranges: &[(usize, usize)], with: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for &(from, to) in ranges {
        out.extend(&chars[done..from]);
        out.push_str(with);
        done = to;
    }
    out.extend(&chars[done..]);
    out
}

/// Dopasowanie "po literkach" do szybkiego otwierania; wyższy wynik to lepsze trafienie.
pub fn fuzzy(query: &str, candidate: &str) -> Option<i32> {
    let hay: Vec<char> = candidate.chars().collect();
    let name_start = hay.iter().rposition(|c| matches!(c, '/' | '\\')).map_or(0, |i| i + 1);
    let needle: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).map(lower).collect();
    if needle.is_empty() {
        return Some(0);
    }
    // najpierw próbujemy trafić w samą nazwę pliku, dopiero potem w całą ścieżkę
    let run = |from: usize| {
        let mut score = 0;
        let mut at = from;
        let mut previous = None;
        for &c in &needle {
            let i = at + hay[at..].iter().position(|&h| lower(h) == c)?;
            let word_start = i == 0
                || matches!(hay[i - 1], '/' | '\\' | '_' | '-' | '.' | ' ')
                || (hay[i].is_uppercase() && hay[i - 1].is_lowercase());
            score += 1;
            if previous == Some(i.wrapping_sub(1)) {
                score += 6;
            }
            if word_start {
                score += 4;
            }
            if i == name_start {
                score += 8;
            }
            previous = Some(i);
            at = i + 1;
        }
        Some(score)
    };
    let length = (hay.len() as i32) / 8;
    match run(name_start) {
        Some(score) => Some(score + 40 - length),
        None => run(0).map(|score| score - length),
    }
}

/// Jedna pozycja spisu treści pliku.
#[derive(Debug, PartialEq)]
pub struct Symbol {
    /// Linia od zera.
    pub line: usize,
    pub depth: usize,
    pub name: String,
    /// „f” funkcja, „T” typ, „#” nagłówek albo sekcja.
    pub kind: char,
}

fn word(text: &str) -> String {
    text.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect()
}

/// Spis funkcji, typów i nagłówków. Rozpoznaje po początku linii, więc działa bez parsera.
pub fn symbols(text: &str, extension: &str) -> Vec<Symbol> {
    let ext = extension.to_ascii_lowercase();
    let mut out = Vec::new();
    let code = matches!(
        ext.as_str(),
        "rs" | "py" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "java" | "kt" | "kts" | "go" | "swift"
            | "cs" | "php" | "lua" | "luau" | "rb" | "sh" | "gradle" | "c" | "cpp" | "h" | "hpp"
    );
    if !code && !matches!(ext.as_str(), "md" | "css" | "scss" | "html" | "htm") {
        return out;
    }
    let mut fenced = false;
    for (n, line) in text.lines().enumerate() {
        let clean = line.trim_start();
        let depth = indent_of(line).chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>() / 4;
        let mut add = |kind: char, name: String, depth: usize| {
            if !name.is_empty() && out.len() < 600 {
                out.push(Symbol { line: n, depth: depth.min(4), name, kind });
            }
        };
        if ext == "md" {
            fenced ^= clean.starts_with("```");
            let level = clean.len() - clean.trim_start_matches('#').len();
            if !fenced && level > 0 && clean[level..].starts_with(' ') {
                add('#', clean[level..].trim().to_string(), level - 1);
            }
            continue;
        }
        if matches!(ext.as_str(), "css" | "scss") {
            if let Some(selector) = clean.trim_end().strip_suffix('{') {
                add('#', selector.trim().to_string(), depth);
            }
            continue;
        }
        if matches!(ext.as_str(), "html" | "htm") {
            if let Some(rest) = clean.split_once("id=\"").and_then(|(_, r)| r.split_once('"')) {
                add('#', rest.0.to_string(), depth);
            }
            continue;
        }
        // słowa przed właściwą deklaracją nie mają znaczenia
        let mut rest = clean;
        while let Some(next) = [
            "pub(crate) ", "pub(super) ", "pub ", "export ", "default ", "async ", "unsafe ", "static ", "public ",
            "private ", "protected ", "internal ", "final ", "abstract ", "override ", "open ", "local ", "suspend ",
        ]
        .iter()
        .find_map(|p| rest.strip_prefix(p))
        {
            rest = next;
        }
        let keywords: [(&str, char); 14] = [
            ("fn ", 'f'), ("def ", 'f'), ("function ", 'f'), ("fun ", 'f'), ("func ", 'f'), ("class ", 'T'),
            ("struct ", 'T'), ("enum ", 'T'), ("trait ", 'T'), ("interface ", 'T'), ("impl ", 'T'), ("impl<", 'T'),
            ("mod ", 'T'), ("record ", 'T'),
        ];
        if let Some((key, kind)) = keywords.iter().find(|(k, _)| rest.starts_with(k)) {
            let tail = &rest[key.len()..];
            let name = if key.starts_with("impl") {
                tail.trim_end_matches(['{', ' ']).to_string()
            } else {
                // `function Foo.bar:baz` w Lua ma kropki w nazwie
                tail.trim_start()
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | ':'))
                    .collect::<String>()
                    .trim_end_matches(':')
                    .to_string()
            };
            add(*kind, name, depth);
            continue;
        }
        // `const nazwa = (…) =>` w JavaScripcie
        if matches!(ext.as_str(), "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs")
            && let Some(tail) = rest.strip_prefix("const ").or_else(|| rest.strip_prefix("let "))
            && (tail.contains("=>") || tail.contains("= function"))
        {
            add('f', word(tail), depth);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_characters_not_bytes() {
        let text = "zażółć\ngęś";
        assert_eq!(line_col(text, 8), (1, 1));
        assert_eq!(index_of(text, 1, 1), 8);
        assert_eq!(index_of(text, 0, 99), 6);
    }

    #[test]
    fn enter_keeps_and_deepens_indent() {
        let e = newline("    if x {}", 10, 10, false);
        assert_eq!(e.text, "    if x {\n        \n    }");
        assert_eq!(e.from, 19);
        let e = newline("  a", 3, 3, false);
        assert_eq!((e.text.as_str(), e.from), ("  a\n  ", 6));
        assert_eq!(newline("def f():", 8, 8, true).text, "def f():\n    ");
    }

    #[test]
    fn comments_toggle_both_ways() {
        let text = "  a\n    b\nc";
        let on = toggle_comment(text, 0, 8, "//");
        assert_eq!(on.text, "  // a\n  //   b\nc");
        assert_eq!(toggle_comment(&on.text, on.from, on.to, "//").text, text);
    }

    #[test]
    fn lines_duplicate_and_move() {
        assert_eq!(duplicate("a\nb", 0, 0).text, "a\na\nb");
        assert_eq!(move_lines("a\nb\nc", 2, 2, true).unwrap().text, "b\na\nc");
        assert_eq!(move_lines("a\nb\nc", 2, 2, false).unwrap().text, "a\nc\nb");
        assert!(move_lines("a\nb", 0, 0, true).is_none());
    }

    #[test]
    fn tab_indents_selection_and_back() {
        let text = "a\n  b\nc";
        let deeper = tab(text, 0, 5, false);
        assert_eq!(deeper.text, "  a\n    b\nc");
        assert_eq!(tab(&deeper.text, deeper.from, deeper.to, true).text, text);
        assert_eq!(tab("x", 1, 1, false).text, "x    ");
    }

    #[test]
    fn finds_and_replaces_ignoring_case() {
        let found = find_all("Ala ma ALĘ i ala", "ala");
        assert_eq!(found, vec![(0, 3), (13, 16)]);
        assert_eq!(replace("Ala ma ALĘ i ala", &found, "Ola"), "Ola ma ALĘ i Ola");
    }

    #[test]
    fn fuzzy_prefers_file_name() {
        let by_name = fuzzy("main", "src/main.rs").unwrap();
        let by_path = fuzzy("main", "my/api/index.rs");
        assert!(by_path.is_none_or(|p| p < by_name));
        assert!(fuzzy("tv", "src/talk_view.rs").is_some());
        assert!(fuzzy("xyz", "src/main.rs").is_none());
    }

    #[test]
    fn lists_functions_and_headings() {
        let rust = symbols("pub struct A;\nimpl A {\n    pub(crate) async fn go(&self) {}\n}", "rs");
        let names: Vec<&str> = rust.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["A", "A", "go"]);
        assert_eq!(rust[2].depth, 1);
        let js = symbols("export const draw = () => {}\nfunction stop() {}", "js");
        assert_eq!(js.len(), 2);
        let md = symbols("# Tytuł\n```\n# nie\n```\n## Drugi", "md");
        assert_eq!(md.len(), 2);
        assert!(symbols("fn x", "txt").is_empty());
    }
}
