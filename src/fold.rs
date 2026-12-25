//! Bardzo długie linie (np. obrazek zaszyty w HTML) edytor pokazuje zwinięte,
//! bo rysowanie setek tysięcy znaków w każdej klatce zatrzymywało okno.
//! W pliku na dysku zostają w całości.

/// Linie dłuższe niż tyle znaków zwijamy.
const LONG: usize = 3000;
/// Tyle początku linii zostaje widoczne.
const KEEP: usize = 160;

#[derive(Default)]
pub struct Folds {
    /// (znacznik w edytorze, schowana treść)
    parts: Vec<(String, String)>,
}

impl Folds {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn fold(&mut self, text: &str) -> String {
        // plik sam używający naszych nawiasów zostaje bez zwijania, żeby nic nie pomylić
        if text.contains(['⟪', '⟫']) {
            return text.to_owned();
        }
        let mut out = String::with_capacity(text.len().min(1 << 20));
        for line in text.split_inclusive('\n') {
            let body = line.strip_suffix('\n').unwrap_or(line);
            if body.len() <= LONG || body.chars().count() <= LONG {
                out.push_str(line);
                continue;
            }
            let cut = body.char_indices().nth(KEEP).map_or(body.len(), |c| c.0);
            let hidden = &body[cut..];
            let index = match self.parts.iter().position(|p| p.1 == hidden) {
                Some(i) => i,
                None => {
                    let mark = format!("⟪ jeszcze {} znaków, zwinięte #{} ⟫", hidden.chars().count(), self.parts.len() + 1);
                    self.parts.push((mark, hidden.to_owned()));
                    self.parts.len() - 1
                }
            };
            out.push_str(&body[..cut]);
            out.push_str(&self.parts[index].0);
            if line.ends_with('\n') {
                out.push('\n');
            }
        }
        out
    }

    /// Wstawia schowaną treść z powrotem.
    pub fn unfold(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (mark, hidden) in &self.parts {
            if out.contains(mark.as_str()) {
                out = out.replace(mark.as_str(), hidden);
            }
        }
        out
    }

    /// Czy każdy znacznik jest cały. Uszkodzony znacznik oznaczałby utratę treści przy zapisie.
    pub fn intact(&self, text: &str) -> bool {
        if self.parts.is_empty() {
            return true;
        }
        let brackets = |c: char| text.matches(c).count();
        let whole: usize = self.parts.iter().map(|p| text.matches(p.0.as_str()).count()).sum();
        brackets('⟪') == whole && brackets('⟫') == whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_long_lines_and_restores_them_exactly() {
        let long = "ą".repeat(5000);
        let text = format!("a\nsrc=\"{long}\"\nb\n{long}");
        let mut folds = Folds::default();
        let short = folds.fold(&text);
        assert!(short.len() < 1000);
        assert_eq!(short.lines().count(), 4);
        assert_eq!(folds.unfold(&short), text);
        // ta sama treść w wersji bazowej dostaje ten sam znacznik
        assert_eq!(folds.fold(&text), short);
    }

    #[test]
    fn damaged_marker_is_detected() {
        let mut folds = Folds::default();
        let short = folds.fold(&"x".repeat(4000));
        assert!(folds.intact(&short));
        assert!(folds.intact("usunięte w całości"));
        assert!(!folds.intact(&short.replace("znaków", "znak")));
        assert!(!folds.intact(&short.replace('⟫', "")));
    }
}
