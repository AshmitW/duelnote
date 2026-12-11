//! Set prediction: which build an opponent's battler most likely runs.
//!
//! Start from candidate sets (published sets now; usage data and the user's
//! notes once data packs bring them), then weigh each against what the
//! battle has shown: moves, item, ability, and damage dealt or taken
//! compared with what each candidate's spread would give. Nothing is ruled
//! out outright: published sets are incomplete and readings can be wrong,
//! so evidence against a set lowers its weight instead.

pub mod advisor;
pub mod learnsets;
pub mod panel;
pub mod speed;
pub mod spread;
pub mod usage;

use std::collections::BTreeMap;

use duelnote_battle::event::Format;
use duelnote_calc::{CalcError, CalcField, CalcMon, CalcRequest, Calculator};
use serde::Deserialize;

/// Weight kept by a set that contradicts one piece of evidence.
const MISMATCH: f64 = 0.15;
/// Weight kept by a set whose damage range misses what was seen.
const DAMAGE_MISS: f64 = 0.05;
/// Weight kept by a set built for the other format.
const OTHER_FORMAT: f64 = 0.5;
/// HUD percentages are whole numbers rounded down, so allow this much slack.
const PERCENT_SLACK: f32 = 1.5;

/// Stat keys in the calculator's order: HP, Atk, Def, SpA, SpD, Spe.
pub const STAT_KEYS: [&str; 6] = ["hp", "atk", "def", "spa", "spd", "spe"];

#[derive(Debug, Clone, PartialEq)]
pub struct CandidateSet {
    pub species: String,
    /// Where the set came from, such as its name in the published list.
    pub label: String,
    pub format: Option<Format>,
    pub ability: Option<String>,
    pub item: Option<String>,
    pub nature: Option<String>,
    pub sps: [u16; 6],
    pub moves: Vec<String>,
}

impl CandidateSet {
    /// This set as the calculator's input.
    pub fn calc_mon(&self) -> CalcMon {
        CalcMon {
            species: self.species.clone(),
            nature: self.nature.clone(),
            sps: STAT_KEYS
                .iter()
                .zip(self.sps)
                .filter(|(_, v)| *v > 0)
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
            item: self.item.clone(),
            ability: self.ability.clone(),
            ..CalcMon::default()
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SetBookError {
    #[error("the set list is not in the expected form: {0}")]
    Json(#[from] serde_json::Error),
}

/// Candidate sets by species.
#[derive(Debug, Clone, Default)]
pub struct SetBook {
    sets: BTreeMap<String, Vec<CandidateSet>>,
}

#[derive(Deserialize)]
struct RawSet {
    ability: Option<String>,
    item: Option<String>,
    nature: Option<String>,
    #[serde(default)]
    sps: BTreeMap<String, u16>,
    #[serde(default)]
    moves: Vec<String>,
}

impl SetBook {
    /// Reads the calculator's published set list: species, then set name,
    /// then the set. A leading `var NAME =` and trailing `;` are allowed, so
    /// the list can be read as published.
    pub fn from_published(text: &str) -> Result<Self, SetBookError> {
        let body = text.trim();
        let body = body.find('{').map_or(body, |start| &body[start..]);
        let body = body.trim_end().trim_end_matches(';');
        let raw: BTreeMap<String, BTreeMap<String, RawSet>> = serde_json::from_str(body)?;
        let mut sets = BTreeMap::new();
        for (species, named) in raw {
            let list = named
                .into_iter()
                .map(|(label, s)| CandidateSet {
                    format: format_of(&label),
                    species: species.clone(),
                    label,
                    ability: s.ability,
                    item: s.item,
                    nature: s.nature,
                    sps: spread(&s.sps),
                    moves: s.moves,
                })
                .collect();
            sets.insert(key(&species), list);
        }
        Ok(SetBook { sets })
    }

    pub fn species_count(&self) -> usize {
        self.sets.len()
    }

    /// Every species with sets, by its display name.
    pub fn species(&self) -> Vec<String> {
        self.sets
            .values()
            .filter_map(|l| l.first().map(|s| s.species.clone()))
            .collect()
    }

    /// Candidate sets for a species, by its shown or icon name.
    pub fn candidates(&self, species: &str) -> &[CandidateSet] {
        self.sets
            .get(&key(species))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// Published names say which format a set is for.
fn format_of(label: &str) -> Option<Format> {
    let upper = label.to_uppercase();
    if upper.contains("VGC") || upper.contains("DOUBLES") {
        Some(Format::Doubles)
    } else if upper.contains("BSS") || upper.contains("SINGLES") {
        Some(Format::Singles)
    } else {
        None
    }
}

/// The published list uses short stat keys: hp, at, df, sa, sd, sp.
fn spread(sps: &BTreeMap<String, u16>) -> [u16; 6] {
    let mut out = [0; 6];
    for (k, v) in sps {
        let slot = match k.as_str() {
            "hp" => 0,
            "at" | "atk" => 1,
            "df" | "def" => 2,
            "sa" | "spa" => 3,
            "sd" | "spd" => 4,
            "sp" | "spe" => 5,
            _ => continue,
        };
        out[slot] = *v;
    }
    out
}

/// Lookup key: letters and digits only, lowercase. "Ninetales-Alola" and the
/// icon name "ninetales-alola" both become "ninetalesalola".
fn key(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub(crate) fn same(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

/// What the battle has shown about one opposing battler.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Evidence {
    pub format: Option<Format>,
    pub moves: Vec<String>,
    pub item: Option<String>,
    pub ability: Option<String>,
    /// Hits it took: the candidate is the defender.
    pub taken: Vec<Hit>,
    /// Hits it dealt: the candidate is the attacker.
    pub dealt: Vec<Hit>,
}

/// One damaging hit between a known battler (yours, exact) and the
/// opposing one being predicted.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// Your battler: the attacker for a hit taken, the defender for one dealt.
    pub yours: CalcMon,
    pub move_name: String,
    pub crit: bool,
    pub field: CalcField,
    /// Damage seen, as a percent of the defender's maximum HP.
    pub percent: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prediction {
    /// Candidates with their probability, most likely first.
    pub sets: Vec<(CandidateSet, f64)>,
}

impl Prediction {
    /// Overall confidence: the top set's probability.
    pub fn confidence(&self) -> f64 {
        self.sets.first().map_or(0., |s| s.1)
    }

    /// Each item's total probability, most likely first.
    pub fn items(&self) -> Vec<(String, f64)> {
        let mut by_item: Vec<(String, f64)> = Vec::new();
        for (set, p) in &self.sets {
            let Some(item) = &set.item else { continue };
            match by_item.iter_mut().find(|(i, _)| same(i, item)) {
                Some(entry) => entry.1 += p,
                None => by_item.push((item.clone(), *p)),
            }
        }
        by_item.sort_by(|a, b| b.1.total_cmp(&a.1));
        by_item
    }

    /// Moves it probably has, with the chance of each, most likely first.
    pub fn moves(&self) -> Vec<(String, f64)> {
        let mut by_move: Vec<(String, f64)> = Vec::new();
        for (set, p) in &self.sets {
            for mv in &set.moves {
                match by_move.iter_mut().find(|(m, _)| same(m, mv)) {
                    Some(entry) => entry.1 += p,
                    None => by_move.push((mv.clone(), *p)),
                }
            }
        }
        by_move.sort_by(|a, b| b.1.total_cmp(&a.1));
        by_move
    }
}

/// Weighs the candidate sets for one battler against the evidence. Damage
/// evidence runs through the calculator, one batch for all candidates.
pub fn predict(
    candidates: &[CandidateSet],
    evidence: &Evidence,
    calc: Option<&Calculator>,
) -> Result<Prediction, CalcError> {
    let mut weights: Vec<f64> = candidates
        .iter()
        .map(|set| {
            let mut w = 1.;
            if let (Some(want), Some(got)) = (evidence.format, set.format)
                && want != got
            {
                w *= OTHER_FORMAT;
            }
            for mv in &evidence.moves {
                if !set.moves.iter().any(|m| same(m, mv)) {
                    w *= MISMATCH;
                }
            }
            if let (Some(seen), Some(listed)) = (&evidence.item, &set.item)
                && !same(seen, listed)
            {
                w *= MISMATCH;
            }
            if let (Some(seen), Some(listed)) = (&evidence.ability, &set.ability)
                && !same(seen, listed)
            {
                w *= MISMATCH;
            }
            w
        })
        .collect();

    if let Some(calc) = calc
        && (!evidence.taken.is_empty() || !evidence.dealt.is_empty())
    {
        let mut requests = Vec::new();
        for set in candidates {
            let theirs = set.calc_mon();
            for hit in &evidence.taken {
                requests.push(request(hit.yours.clone(), theirs.clone(), hit));
            }
            for hit in &evidence.dealt {
                requests.push(request(theirs.clone(), hit.yours.clone(), hit));
            }
        }
        let results = calc.calculate_many(requests)?;
        let hits: Vec<&Hit> = evidence.taken.iter().chain(&evidence.dealt).collect();
        for (i, w) in weights.iter_mut().enumerate() {
            for (j, hit) in hits.iter().enumerate() {
                let Ok(result) = &results[i * hits.len() + j] else {
                    continue;
                };
                let (low, high) = result.percent();
                if hit.percent < low - PERCENT_SLACK || hit.percent > high + PERCENT_SLACK {
                    *w *= DAMAGE_MISS;
                }
            }
        }
    }

    let total: f64 = weights.iter().sum();
    let mut sets: Vec<(CandidateSet, f64)> = candidates
        .iter()
        .cloned()
        .zip(
            weights
                .into_iter()
                .map(|w| if total > 0. { w / total } else { 0. }),
        )
        .collect();
    sets.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(Prediction { sets })
}

fn request(attacker: CalcMon, defender: CalcMon, hit: &Hit) -> CalcRequest {
    CalcRequest {
        attacker,
        defender,
        move_name: hit.move_name.clone(),
        crit: hit.crit,
        field: hit.field.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUBLISHED: &str = r#"var SETDEX_CHAMPIONS = {
  "Incineroar": {
    "VGC Bulky Support": {"ability":"Intimidate","item":"Sitrus Berry","nature":"Careful","sps":{"hp":32,"sd":32,"df":2},"moves":["Fake Out","Flare Blitz","Parting Shot","Knock Off"]},
    "BSS Attacker": {"ability":"Intimidate","item":"Choice Band","nature":"Adamant","sps":{"at":32,"sp":32,"hp":2},"moves":["Flare Blitz","Knock Off","U-turn","Close Combat"]}
  },
  "Ninetales-Alola": {
    "VGC Support": {"ability":"Snow Warning","item":"Light Clay","nature":"Timid","sps":{"hp":2,"sa":32,"sp":32},"moves":["Aurora Veil","Blizzard","Moonblast","Protect"]}
  }
};"#;

    fn book() -> SetBook {
        SetBook::from_published(PUBLISHED).unwrap()
    }

    #[test]
    fn reads_the_published_list() {
        let book = book();
        assert_eq!(book.species_count(), 2);
        let sets = book.candidates("Incineroar");
        assert_eq!(sets.len(), 2);
        let attacker = sets.iter().find(|s| s.label == "BSS Attacker").unwrap();
        assert_eq!(attacker.sps, [2, 32, 0, 0, 0, 32]);
        assert_eq!(attacker.format, Some(Format::Singles));
        assert_eq!(book.candidates("ninetales-alola").len(), 1);
        assert!(book.candidates("Garchomp").is_empty());
    }

    #[test]
    fn reads_the_real_list() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/calc/damage-calc/src/js/data/sets/champions.js"
        );
        let Ok(text) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator checkout in target/calc");
            return;
        };
        let book = SetBook::from_published(&text).unwrap();
        assert!(book.species_count() > 100, "{}", book.species_count());
        let sets = book.candidates("Incineroar");
        assert!(!sets.is_empty());
        assert!(
            sets.iter()
                .all(|s| duelnote_battle::stats::spread_is_valid(s.sps))
        );
        eprintln!(
            "{} species, {} Incineroar sets",
            book.species_count(),
            sets.len()
        );
    }

    #[test]
    fn revealed_moves_and_items_shift_the_odds() {
        let book = book();
        let sets = book.candidates("Incineroar");
        let even = predict(sets, &Evidence::default(), None).unwrap();
        assert!((even.confidence() - 0.5).abs() < 1e-9);

        let fake_out = Evidence {
            moves: vec!["Fake Out".into()],
            ..Evidence::default()
        };
        let p = predict(sets, &fake_out, None).unwrap();
        assert_eq!(p.sets[0].0.label, "VGC Bulky Support");
        assert!(p.confidence() > 0.8);
        assert_eq!(p.items()[0].0, "Sitrus Berry");

        // Nothing is ruled out: a set that misses one move keeps some weight.
        assert!(p.sets[1].1 > 0.);
        let moves = p.moves();
        assert_eq!(moves[0].0, "Flare Blitz");
        assert!((moves[0].1 - 1.).abs() < 1e-9);
    }

    #[test]
    fn the_battle_format_counts() {
        let book = book();
        let doubles = Evidence {
            format: Some(Format::Doubles),
            ..Evidence::default()
        };
        let p = predict(book.candidates("Incineroar"), &doubles, None).unwrap();
        assert_eq!(p.sets[0].0.format, Some(Format::Doubles));
    }

    #[test]
    fn damage_taken_picks_the_spread() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let book = book();
        let sets = book.candidates("Incineroar");
        let garchomp = CalcMon {
            species: "Garchomp".into(),
            nature: Some("Jolly".into()),
            sps: [("hp", 2), ("atk", 32), ("spe", 32)]
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect(),
            ..CalcMon::default()
        };
        // What each candidate would take from this Dragon Claw.
        let ranges: Vec<(f32, f32)> = sets
            .iter()
            .map(|s| {
                calc.calculate(request(
                    garchomp.clone(),
                    s.calc_mon(),
                    &Hit {
                        yours: garchomp.clone(),
                        move_name: "Dragon Claw".into(),
                        crit: false,
                        field: CalcField::default(),
                        percent: 0.,
                    },
                ))
                .unwrap()
                .percent()
            })
            .collect();
        let frail = sets.iter().position(|s| s.label == "BSS Attacker").unwrap();
        let bulky = 1 - frail;
        // Damage at the top of the frailer spread's range is out of reach
        // for the bulkier one.
        let seen = ranges[frail].1 - 0.5;
        assert!(seen > ranges[bulky].1 + 2. * PERCENT_SLACK, "{ranges:?}");
        let evidence = Evidence {
            taken: vec![Hit {
                yours: garchomp,
                move_name: "Dragon Claw".into(),
                crit: false,
                field: CalcField::default(),
                percent: seen,
            }],
            ..Evidence::default()
        };
        let p = predict(sets, &evidence, Some(&calc)).unwrap();
        assert_eq!(p.sets[0].0.label, "BSS Attacker");
        assert!(p.confidence() > 0.9);
    }
}
