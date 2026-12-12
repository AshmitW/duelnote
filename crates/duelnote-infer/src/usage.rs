//! Usage statistics from the data packs: how often each species is used,
//! leads, and which moves and items it carries.

use std::collections::HashMap;

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
struct SpeciesUsage {
    #[serde(default)]
    usage: f64,
    #[serde(default)]
    lead: Option<f64>,
    /// (name, share of its games), most used first.
    #[serde(default)]
    moves: Vec<(String, f64)>,
    #[serde(default)]
    items: Vec<(String, f64)>,
    #[serde(default)]
    spreads: Vec<(String, f64)>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Shard {
    #[serde(default)]
    data: HashMap<String, SpeciesUsage>,
}

/// One format's usage month, keyed by species.
#[derive(Debug, Clone, Default)]
pub struct UsageBook {
    species: HashMap<String, SpeciesUsage>,
}

fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl UsageBook {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let shard: Shard = serde_json::from_str(text)?;
        Ok(Self {
            species: shard.data.into_iter().map(|(k, v)| (key(&k), v)).collect(),
        })
    }

    fn get(&self, species: &str) -> Option<&SpeciesUsage> {
        self.species.get(&key(species))
    }

    /// How often it leads, of the teams it's on, 0 to 1.
    pub fn lead(&self, species: &str) -> Option<f64> {
        self.get(species).and_then(|u| u.lead)
    }

    /// Share of teams it's on, 0 to 1.
    pub fn usage(&self, species: &str) -> Option<f64> {
        self.get(species).map(|u| u.usage)
    }

    /// Whether it could know a move, judged by what players run on it:
    /// `None` when there's too little data to rule a move out.
    pub fn could_know(&self, species: &str, mv: &str) -> Option<bool> {
        let u = self.get(species)?;
        // A short list is only the popular moves; a long one is nearly
        // everything it gets used with.
        if u.moves.len() < 12 {
            return None;
        }
        let mv = key(mv);
        Some(u.moves.iter().any(|m| key(&m.0) == mv))
    }

    /// Its most used moves, most used first.
    pub fn moves(&self, species: &str, top: usize) -> Vec<String> {
        self.get(species)
            .map(|u| u.moves.iter().take(top).map(|m| m.0.clone()).collect())
            .unwrap_or_default()
    }

    /// Popular moves with their usage shares (0..=1), most used first.
    pub fn popular_moves(&self, species: &str, top: usize) -> Vec<(String, f64)> {
        self.get(species)
            .map(|u| u.moves.iter().take(top).cloned().collect())
            .unwrap_or_default()
    }

    /// Popular held items with their usage shares (0..=1), most used first.
    pub fn popular_items(&self, species: &str, top: usize) -> Vec<(String, f64)> {
        self.get(species)
            .map(|u| u.items.iter().take(top).cloned().collect())
            .unwrap_or_default()
    }

    /// Popular spreads ("Jolly:2/32/0/0/0/32", share), most used first.
    pub fn popular_spreads(&self, species: &str, top: usize) -> Vec<(String, f64)> {
        self.get(species)
            .map(|u| u.spreads.iter().take(top).cloned().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::UsageBook;

    #[test]
    fn reads_a_usage_shard() {
        let book = UsageBook::from_json(
            r#"{"battles":10,"data":{"Garchomp":{"usage":0.25,"lead":0.196,"moves":[["earthquake",0.9],["protect",0.5]],"items":[],"abilities":[],"spreads":[],"teammates":[]},"Ditto":{"usage":0.01,"lead":null}}}"#,
        )
        .unwrap();
        assert_eq!(book.lead("garchomp"), Some(0.196));
        assert_eq!(book.lead("Ditto"), None);
        assert_eq!(book.moves("Garchomp", 1), ["earthquake"]);
        assert_eq!(book.usage("Missing"), None);
    }
}
