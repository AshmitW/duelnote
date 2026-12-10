//! Misread trainer names the user has corrected, applied to later readings.
//! A name in another script is usually misread the same way every time, so
//! one fix covers the rest of the battle and the next ones. Only words that
//! hold the trainer's name are learned: a fixed move name must never rewrite
//! later readings that were right.

use std::collections::HashMap;

/// More changed words than this and the fix replaced the message rather than
/// mending a misread, so nothing is learned from it.
const MAX_CHANGED: usize = 2;

/// The misread name words in a reading and their fixes, in pairs.
pub fn name_pairs(read: &str, fixed: &str) -> Vec<(String, String)> {
    let Some(name) = crate::message::parse(read).trainer().map(str::to_string) else {
        return Vec::new();
    };
    word_pairs(read, fixed)
        .into_iter()
        .filter(|(from, _)| !name.is_empty() && from.contains(&name))
        .collect()
}

/// The words that differ between a reading and its fix, in pairs.
fn word_pairs(read: &str, fixed: &str) -> Vec<(String, String)> {
    let a: Vec<&str> = read.split_whitespace().collect();
    let b: Vec<&str> = fixed.split_whitespace().collect();
    if a.len() != b.len() {
        return Vec::new();
    }
    let pairs: Vec<(String, String)> = a
        .iter()
        .zip(&b)
        .filter(|(x, y)| x != y)
        .map(|(x, y)| (x.to_string(), y.to_string()))
        .collect();
    if pairs.len() > MAX_CHANGED {
        return Vec::new();
    }
    pairs
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WordFixes {
    map: HashMap<String, String>,
}

impl WordFixes {
    pub fn new(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        Self {
            map: pairs.into_iter().collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The text with every learned misread word replaced.
    pub fn apply(&self, text: &str) -> String {
        if self.map.is_empty() {
            return text.to_string();
        }
        text.split(' ')
            .map(|w| self.map.get(w).map_or(w, String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learns_misread_names_only() {
        assert!(name_pairs("Latias used Psychic!", "Latias used Psyshock!").is_empty());
        let pairs = name_pairs(
            "The opposing Tatsugiri's Tatsugirinite is reacting to みなhi's Omni Ring!",
            "The opposing Tatsugiri's Tatsugirinite is reacting to みなと's Omni Ring!",
        );
        assert_eq!(pairs, [("みなhi's".to_string(), "みなと's".to_string())]);
        assert!(word_pairs("Latias used Psychic!", "Garchomp used Earthquake on it!").is_empty());
        assert_eq!(
            name_pairs("You lost to みなui3!", "You lost to みなと!"),
            [("みなui3!".to_string(), "みなと!".to_string())]
        );
        assert!(word_pairs("A used B on C!", "X used Y on Z!").is_empty());

        let fixes = WordFixes::new(pairs);
        assert_eq!(
            fixes.apply("Go! Latias! みなhi's turn"),
            "Go! Latias! みなと's turn"
        );
    }
}
