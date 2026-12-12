//! Every move each species can learn, from the data packs: rules a species
//! out when it uses a move it can't have.

use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub struct Learnsets {
    species: HashMap<String, HashSet<String>>,
}

/// Showdown-style id: lowercase letters and digits only.
fn id(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Learnsets {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let table: HashMap<String, Vec<String>> = serde_json::from_str(text)?;
        Ok(Self {
            species: table
                .into_iter()
                .map(|(k, moves)| (id(&k), moves.iter().map(|m| id(m)).collect()))
                .collect(),
        })
    }

    /// Every listed species, as ids ("latias", "basculegionf").
    pub fn species(&self) -> impl Iterator<Item = &str> {
        self.species.keys().map(String::as_str)
    }

    /// Whether a species can learn a move: `None` when it isn't listed. A
    /// form without its own entry ("tatsugiri-droopy") uses its species'.
    pub fn could_know(&self, species: &str, mv: &str) -> Option<bool> {
        let moves = self.species.get(&id(species)).or_else(|| {
            self.species
                .get(&id(species.split('-').next().unwrap_or(species)))
        })?;
        Some(moves.contains(&id(mv)))
    }

    /// Every move id this species can learn (falls back to base species if a form
    /// has no separate entry).
    pub fn moves_of(&self, species: &str) -> Vec<String> {
        let Some(moves) = self.species.get(&id(species)).or_else(|| {
            self.species
                .get(&id(species.split('-').next().unwrap_or(species)))
        }) else {
            return Vec::new();
        };
        let mut list: Vec<String> = moves.iter().cloned().collect();
        list.sort();
        list
    }
}

#[cfg(test)]
mod tests {
    use super::Learnsets;

    #[test]
    fn reads_learnsets() {
        let l = Learnsets::from_json(
            r#"{"rotomwash":["hydropump","voltswitch"],"tatsugiri":["dracometeor"]}"#,
        )
        .unwrap();
        assert_eq!(l.could_know("Rotom-Wash", "Hydro Pump"), Some(true));
        assert_eq!(l.could_know("rotom-wash", "Earthquake"), Some(false));
        assert_eq!(l.could_know("tatsugiri-droopy", "Draco Meteor"), Some(true));
        assert_eq!(l.could_know("Garchomp", "Earthquake"), None);
        assert_eq!(l.moves_of("Rotom-Wash"), vec!["hydropump", "voltswitch"]);
    }
}
