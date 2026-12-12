//! Champions game data from the `dex/champions.json` pack shard: species
//! (including base stats, all abilities and battle-only forms), moves,
//! abilities, items and the 18-type effectiveness chart.

use std::collections::BTreeMap;

use serde::Deserialize;

/// All 25 natures: (name, boosted stat index, lowered stat index).
/// Stat order matches `HP=0, Atk=1, Def=2, SpA=3, SpD=4, Spe=5`.
pub const NATURES: [(&str, Option<usize>, Option<usize>); 25] = [
    ("Adamant", Some(1), Some(3)),
    ("Jolly", Some(5), Some(3)),
    ("Modest", Some(3), Some(1)),
    ("Timid", Some(5), Some(1)),
    ("Impish", Some(2), Some(3)),
    ("Careful", Some(4), Some(3)),
    ("Bold", Some(2), Some(1)),
    ("Calm", Some(4), Some(1)),
    ("Brave", Some(1), Some(5)),
    ("Quiet", Some(3), Some(5)),
    ("Relaxed", Some(2), Some(5)),
    ("Sassy", Some(4), Some(5)),
    ("Naive", Some(5), Some(4)),
    ("Hasty", Some(5), Some(2)),
    ("Mild", Some(3), Some(2)),
    ("Rash", Some(3), Some(4)),
    ("Lonely", Some(1), Some(2)),
    ("Naughty", Some(1), Some(4)),
    ("Gentle", Some(4), Some(2)),
    ("Lax", Some(2), Some(4)),
    ("Hardy", None, None),
    ("Docile", None, None),
    ("Serious", None, None),
    ("Bashful", None, None),
    ("Quirky", None, None),
];

/// Showdown-style lowercase ASCII alphanumeric id ("Garchomp-Mega-Z" -> "garchompmegaz").
pub fn id(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Nature modifiers (boosted stat index, lowered stat index).
pub fn nature_mods(name: &str) -> (Option<usize>, Option<usize>) {
    NATURES
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(name.trim()))
        .map(|&(_, up, dn)| (up, dn))
        .unwrap_or((None, None))
}

/// Exact Champions Level 50 stats for `base` stats, `sps` (0..=32 each, 66 total)
/// and an optional nature name.
pub fn champions_stats(base: [u16; 6], sps: [u16; 6], nature: Option<&str>) -> [u16; 6] {
    let (up, dn) = nature.map(nature_mods).unwrap_or((None, None));
    let mut out = [0u16; 6];
    out[0] = base[0].saturating_add(sps[0]).saturating_add(75);
    for i in 1..6 {
        let raw = u32::from(base[i]) + u32::from(sps[i]) + 20;
        let scaled = if up == Some(i) {
            (raw * 110) / 100
        } else if dn == Some(i) {
            (raw * 90) / 100
        } else {
            raw
        };
        out[i] = scaled as u16;
    }
    out
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct BaseStats {
    pub hp: u16,
    pub atk: u16,
    pub def: u16,
    pub spa: u16,
    pub spd: u16,
    pub spe: u16,
}

impl BaseStats {
    pub fn as_array(self) -> [u16; 6] {
        [self.hp, self.atk, self.def, self.spa, self.spd, self.spe]
    }

    pub fn bst(self) -> u16 {
        self.hp + self.atk + self.def + self.spa + self.spd + self.spe
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DexSpecies {
    pub name: String,
    pub num: u16,
    pub types: Vec<String>,
    pub base_stats: BaseStats,
    #[serde(default)]
    pub abilities: BTreeMap<String, String>,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default)]
    pub heightm: Option<f32>,
    #[serde(default)]
    pub weightkg: Option<f32>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub egg_groups: Vec<String>,
    #[serde(default)]
    pub prevo: Option<String>,
    #[serde(default)]
    pub evos: Vec<String>,
    #[serde(default)]
    pub base_species: Option<String>,
    #[serde(default)]
    pub forme: Option<String>,
    #[serde(default)]
    pub other_formes: Vec<String>,
    #[serde(default)]
    pub required_item: Option<String>,
    #[serde(default)]
    pub battle_only: bool,
}

impl DexSpecies {
    /// Abilities in display order: regular ("0", "1") first, then Hidden ("H"),
    /// each paired with whether it is the Hidden Ability.
    pub fn ordered_abilities(&self) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        for key in ["0", "1", "S"] {
            if let Some(ab) = self.abilities.get(key) {
                out.push((ab.clone(), false));
            }
        }
        if let Some(ab) = self.abilities.get("H") {
            out.push((ab.clone(), true));
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DexMove {
    pub name: String,
    #[serde(rename = "type")]
    pub move_type: String,
    pub category: String,
    #[serde(default)]
    pub base_power: u16,
    #[serde(default)]
    pub accuracy: Option<u8>,
    #[serde(default)]
    pub pp: Option<u8>,
    #[serde(default)]
    pub priority: i8,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub short_desc: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DexAbility {
    pub name: String,
    #[serde(default)]
    pub short_desc: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DexItem {
    pub name: String,
    #[serde(default)]
    pub short_desc: String,
    #[serde(default)]
    pub mega_stone: BTreeMap<String, String>,
    #[serde(default)]
    pub item_user: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DexTypeChart {
    pub types: Vec<String>,
    /// `damage_taken[defender][attacker] = 0.0 | 0.5 | 1.0 | 2.0`.
    pub damage_taken: BTreeMap<String, BTreeMap<String, f32>>,
}

impl DexTypeChart {
    pub fn effectiveness(&self, attacker: &str, defender: &str) -> f32 {
        self.damage_taken
            .get(defender)
            .and_then(|row| row.get(attacker))
            .copied()
            .unwrap_or(1.0)
    }

    /// Defensive multipliers for a species with `types` and optional `ability`.
    /// Returns `(attacking_type, multiplier, ability_note)` for every type in chart order.
    pub fn defense(
        &self,
        types: &[String],
        ability: Option<&str>,
    ) -> Vec<(String, f32, Option<String>)> {
        let ab = ability.map(id).unwrap_or_default();
        self.types
            .iter()
            .map(|atk| {
                let mut mult = 1.0f32;
                for def in types {
                    mult *= self.effectiveness(atk, def);
                }
                let mut note = None;
                let atk_l = atk.to_ascii_lowercase();
                let mut apply_imm = |label: &str| {
                    if mult > 0.0 {
                        mult = 0.0;
                        note = Some(label.to_string());
                    }
                };
                match ab.as_str() {
                    "levitate" if atk_l == "ground" => apply_imm("Levitate"),
                    "eartheater" if atk_l == "ground" => apply_imm("Earth Eater"),
                    "flashfire" if atk_l == "fire" => apply_imm("Flash Fire"),
                    "wellbakedbody" if atk_l == "fire" => apply_imm("Well-Baked Body"),
                    "waterabsorb" if atk_l == "water" => apply_imm("Water Absorb"),
                    "stormdrain" if atk_l == "water" => apply_imm("Storm Drain"),
                    "dryskin" if atk_l == "water" => apply_imm("Dry Skin"),
                    "dryskin" if atk_l == "fire" => {
                        mult *= 1.25;
                        note = Some("Dry Skin".into());
                    }
                    "voltabsorb" if atk_l == "electric" => apply_imm("Volt Absorb"),
                    "lightningrod" if atk_l == "electric" => apply_imm("Lightning Rod"),
                    "motordrive" if atk_l == "electric" => apply_imm("Motor Drive"),
                    "sapsipper" if atk_l == "grass" => apply_imm("Sap Sipper"),
                    "thickfat" if atk_l == "fire" || atk_l == "ice" => {
                        mult *= 0.5;
                        note = Some("Thick Fat".into());
                    }
                    "purifyingsalt" if atk_l == "ghost" => {
                        mult *= 0.5;
                        note = Some("Purifying Salt".into());
                    }
                    "heatproof" if atk_l == "fire" => {
                        mult *= 0.5;
                        note = Some("Heatproof".into());
                    }
                    "waterbubble" if atk_l == "fire" => {
                        mult *= 0.5;
                        note = Some("Water Bubble".into());
                    }
                    _ => {}
                }
                (atk.clone(), mult, note)
            })
            .collect()
    }

    /// Offensive move coverage: `(hits_super_effective, resisted_or_immune_by_all)`.
    pub fn coverage(&self, move_types: &[String]) -> (Vec<String>, Vec<String>) {
        if move_types.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let mut hits_2x = Vec::new();
        let mut walled = Vec::new();
        for def in &self.types {
            let best = move_types
                .iter()
                .map(|atk| self.effectiveness(atk, def))
                .fold(0.0f32, f32::max);
            if best >= 2.0 {
                hits_2x.push(def.clone());
            } else if best < 1.0 {
                walled.push(def.clone());
            }
        }
        (hits_2x, walled)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Dex {
    #[serde(default)]
    pub species: BTreeMap<String, DexSpecies>,
    #[serde(default)]
    pub moves: BTreeMap<String, DexMove>,
    #[serde(default)]
    pub abilities: BTreeMap<String, DexAbility>,
    #[serde(default)]
    pub items: BTreeMap<String, DexItem>,
    #[serde(default)]
    pub typechart: DexTypeChart,
}

impl Dex {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn species(&self, name: &str) -> Option<&DexSpecies> {
        self.species.get(&id(name))
    }

    pub fn move_info(&self, name: &str) -> Option<&DexMove> {
        self.moves.get(&id(name))
    }

    pub fn ability(&self, name: &str) -> Option<&DexAbility> {
        self.abilities.get(&id(name))
    }

    pub fn item(&self, name: &str) -> Option<&DexItem> {
        self.items.get(&id(name))
    }

    /// Battle-only forms of a base species (Megas, Hero Form, Blade Form, etc.).
    pub fn battle_forms(&self, base_name: &str) -> Vec<&DexSpecies> {
        let Some(base) = self.species(base_name) else {
            return Vec::new();
        };
        base.other_formes
            .iter()
            .filter_map(|f| self.species(f))
            .filter(|f| f.battle_only)
            .collect()
    }

    /// Mega Stones usable by `species_name`.
    pub fn mega_stones_for(&self, species_name: &str) -> Vec<&DexItem> {
        let target = id(species_name);
        self.items
            .values()
            .filter(|it| it.mega_stone.keys().any(|k| id(k) == target))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn champions_stat_formula_matches_showdown() {
        // Garchomp Jolly 2/32/0/0/0/32
        let base = [108, 130, 95, 80, 85, 102];
        let sps = [2, 32, 0, 0, 0, 32];
        assert_eq!(
            champions_stats(base, sps, Some("Jolly")),
            [185, 182, 115, 90, 105, 169]
        );
        // Mega Garchomp Z Jolly 2/32/0/0/0/32
        let mega_z = [108, 130, 85, 141, 85, 151];
        assert_eq!(
            champions_stats(mega_z, sps, Some("Jolly")),
            [185, 182, 105, 144, 105, 223]
        );
        // Palafin Zero & Hero Adamant 2/32/0/0/0/32
        assert_eq!(
            champions_stats([100, 70, 72, 53, 62, 100], sps, Some("Adamant")),
            [177, 134, 92, 65, 82, 152]
        );
        assert_eq!(
            champions_stats([100, 160, 97, 106, 87, 100], sps, Some("Adamant")),
            [177, 233, 117, 113, 107, 152]
        );
    }

    #[test]
    fn reads_real_champions_dex_if_present() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../duelnote-data/out/dex/champions.json"
        );
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let dex = Dex::from_json(&text).unwrap();
        let g = dex.species("Garchomp").unwrap();
        assert_eq!(
            g.ordered_abilities(),
            vec![("Sand Veil".into(), false), ("Rough Skin".into(), true)]
        );
        let forms = dex.battle_forms("Garchomp");
        assert_eq!(forms.len(), 2);
        let mega_z = dex.species("Garchomp-Mega-Z").unwrap();
        assert!(mega_z.battle_only);
        assert_eq!(mega_z.types, vec!["Dragon"]);
        let def = dex.typechart.defense(&mega_z.types, Some("Levitate"));
        let ground = def.iter().find(|(t, _, _)| t == "Ground").unwrap();
        assert_eq!(ground.1, 0.0);
        assert_eq!(ground.2.as_deref(), Some("Levitate"));

        let palafin_forms = dex.battle_forms("Palafin");
        assert_eq!(palafin_forms.len(), 1);
        assert_eq!(palafin_forms[0].name, "Palafin-Hero");

        let (hits, walled) =
            dex.typechart
                .coverage(&["Ground".into(), "Dragon".into(), "Rock".into()]);
        assert_eq!(hits.len(), 9);
        assert!(walled.is_empty());
    }
}
