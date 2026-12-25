//! Propozycja od AI do przejrzenia kawałek po kawałku: „Przyjmij” albo „Odrzuć”.

use crate::project::{diff, Kind};

/// Kawałek propozycji: stare linie zamienione na nowe.
pub struct Hunk {
    pub old: Vec<String>,
    pub new: Vec<String>,
    pub decision: Option<bool>,
}

enum Part {
    Same(Vec<String>),
    Change(usize),
}

pub struct Review {
    parts: Vec<Part>,
    pub hunks: Vec<Hunk>,
}

impl Review {
    pub fn new(old: &str, new: &str) -> Self {
        let mut parts: Vec<Part> = Vec::new();
        let mut hunks: Vec<Hunk> = Vec::new();
        for (kind, line) in diff(&format!("{old}\n"), &format!("{new}\n")).lines {
            if kind == Kind::Same {
                match parts.last_mut() {
                    Some(Part::Same(lines)) => lines.push(line),
                    _ => parts.push(Part::Same(vec![line])),
                }
                continue;
            }
            if !matches!(parts.last(), Some(Part::Change(_))) {
                parts.push(Part::Change(hunks.len()));
                hunks.push(Hunk { old: Vec::new(), new: Vec::new(), decision: None });
            }
            if let Some(hunk) = hunks.last_mut() {
                if kind == Kind::Added {
                    hunk.new.push(line);
                } else {
                    hunk.old.push(line);
                }
            }
        }
        Self { parts, hunks }
    }

    pub fn decided(&self) -> bool {
        self.hunks.iter().all(|h| h.decision.is_some())
    }

    pub fn accepted(&self) -> usize {
        self.hunks.iter().filter(|h| h.decision == Some(true)).count()
    }

    /// Tekst po przyjęciu wybranych kawałków; nierozstrzygnięte zostają po staremu.
    pub fn result(&self) -> String {
        let mut out: Vec<&str> = Vec::new();
        for part in &self.parts {
            let lines = match part {
                Part::Same(lines) => lines,
                Part::Change(i) if self.hunks[*i].decision == Some(true) => &self.hunks[*i].new,
                Part::Change(i) => &self.hunks[*i].old,
            };
            out.extend(lines.iter().map(String::as_str));
        }
        out.join("\n")
    }

    /// Niezmienione linie przed kawałkiem, dla kontekstu.
    pub fn before(&self, index: usize) -> &[String] {
        let at = self.parts.iter().position(|p| matches!(p, Part::Change(i) if *i == index)).unwrap_or(0);
        match at.checked_sub(1).map(|i| &self.parts[i]) {
            Some(Part::Same(lines)) => &lines[lines.len().saturating_sub(2)..],
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_only_accepted_hunks() {
        let mut r = Review::new("a\nb\nc\nd\ne", "a\nB\nc\nd\nE\nf");
        assert_eq!(r.hunks.len(), 2);
        assert_eq!(r.result(), "a\nb\nc\nd\ne");
        r.hunks[0].decision = Some(true);
        r.hunks[1].decision = Some(false);
        assert!(r.decided() && r.accepted() == 1);
        assert_eq!(r.result(), "a\nB\nc\nd\ne");
        r.hunks[1].decision = Some(true);
        assert_eq!(r.result(), "a\nB\nc\nd\nE\nf");
        assert_eq!(r.before(1), ["c", "d"]);
    }
}
