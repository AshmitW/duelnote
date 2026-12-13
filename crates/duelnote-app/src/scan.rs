//! Scan from game: members read off the game's summary and team-list screens,
//! validated against Champions data and safely merged across frames until the
//! user reviews and saves them in the team builder.

use std::sync::{Arc, Mutex};

use duelnote_battle::{
    names::{display, normalize, similarity},
    scan::Summary,
    team::{TeamMember, write_team},
};
use duelnote_data::dex::Dex;
use duelnote_infer::learnsets::Learnsets;
use duelnote_ui::model::{ScanData, ScanMember};

const STAT_NAMES: [&str; 6] = ["HP", "Atk", "Def", "SpA", "SpD", "Spe"];

#[derive(Debug, Clone, Default)]
pub struct Scanned {
    pub species: String,
    pub moves: Vec<String>,
    pub ability: Option<String>,
    pub item: Option<String>,
    pub nature: Option<String>,
    pub stats: Option<[Option<u16>; 6]>,
    pub sps: Option<[u16; 6]>,
}

#[derive(Debug, Default)]
pub struct ScanState {
    pub active: bool,
    pub members: Vec<Scanned>,
    pub last: Option<String>,
}

pub type Scan = Arc<Mutex<ScanState>>;

/// Validates and canonicalizes a scanned summary against the Champions dex and
/// species learnset so OCR artifacts and UI labels (such as "Held Items") can
/// never pollute a scanned team.
pub fn sanitize_summary(
    species: &str,
    mut page: Summary,
    dex: Option<&Dex>,
    learnsets: Option<&Learnsets>,
) -> Summary {
    let base_name = dex
        .and_then(|d| d.species(species))
        .map(|s| s.base_species.as_deref().unwrap_or(s.name.as_str()))
        .unwrap_or(species);

    if let Some(d) = dex {
        // Validate & canonicalize moves against this species' Champions learnset
        // when available, else against all Champions moves.
        let learnset_ids = learnsets.map(|l| l.moves_of(base_name)).unwrap_or_default();
        let mut clean_moves = Vec::with_capacity(4);
        for raw in page.moves {
            let matched = if !learnset_ids.is_empty() {
                let candidates: Vec<&str> = learnset_ids
                    .iter()
                    .filter_map(|id| d.move_info(id).map(|m| m.name.as_str()))
                    .collect();
                match_candidate(&raw, &candidates, 0.84)
            } else {
                let candidates: Vec<&str> = d.moves.values().map(|m| m.name.as_str()).collect();
                match_candidate(&raw, &candidates, 0.90)
            };
            if let Some(name) = matched
                && !clean_moves
                    .iter()
                    .any(|m: &String| m.eq_ignore_ascii_case(&name))
            {
                clean_moves.push(name);
            }
        }
        clean_moves.truncate(4);
        page.moves = clean_moves;

        // Validate & canonicalize ability against the species' real abilities
        // (including its battle forms).
        if let Some(raw_ab) = page.ability.take() {
            let mut valid_abilities: Vec<&str> = Vec::new();
            if let Some(sp) = d.species(base_name) {
                for a in sp.abilities.values() {
                    valid_abilities.push(a.as_str());
                }
                for form in d.battle_forms(&sp.name) {
                    for a in form.abilities.values() {
                        valid_abilities.push(a.as_str());
                    }
                }
            }
            if !valid_abilities.is_empty() {
                page.ability = match_candidate(&raw_ab, &valid_abilities, 0.78);
            } else {
                let all_abilities: Vec<&str> =
                    d.abilities.values().map(|a| a.name.as_str()).collect();
                page.ability = match_candidate(&raw_ab, &all_abilities, 0.88);
            }
        }

        // Validate & canonicalize held item against Champions items.
        if let Some(raw_item) = page.item.take() {
            let item_names: Vec<&str> = d.items.values().map(|it| it.name.as_str()).collect();
            page.item = match_candidate(&raw_item, &item_names, 0.86);
        }
    }

    // Discard impossible printed SP rows so SPs can be computed cleanly from stats.
    let valid_sps = page.sps.iter().flatten().all(|&v| v <= 32)
        && page.sps.iter().flatten().copied().sum::<u16>() <= 66;
    if !valid_sps {
        page.sps = [None; 6];
    }

    page
}

fn match_candidate(raw: &str, candidates: &[&str], min_similarity: f32) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let target = normalize(trimmed);
    if target.is_empty() {
        return None;
    }
    if let Some(&exact) = candidates.iter().find(|c| normalize(c) == target) {
        return Some(exact.to_string());
    }
    candidates
        .iter()
        .filter_map(|&c| {
            let score = similarity(trimmed, c);
            (score >= min_similarity).then_some((c, score))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c.to_string())
}

impl ScanState {
    fn index_of(&self, species: &str) -> Option<usize> {
        let target = normalize(species);
        self.members
            .iter()
            .position(|m| normalize(&m.species) == target)
    }

    /// Adds what a summary showed to its member without letting partial or
    /// transitional frames overwrite richer validated readings.
    pub fn add(&mut self, species: &str, page: Summary) -> usize {
        let at = match self.index_of(species) {
            Some(at) => at,
            None => {
                self.members.push(Scanned {
                    species: species.to_string(),
                    ..Scanned::default()
                });
                self.members.len() - 1
            }
        };
        let m = &mut self.members[at];
        if page.has_moves() {
            if page.moves.len() >= m.moves.len() || page.moves.len() == 4 {
                m.moves = page.moves.clone();
            } else {
                for mv in &page.moves {
                    if m.moves.len() >= 4 {
                        break;
                    }
                    if !m.moves.iter().any(|old| old.eq_ignore_ascii_case(mv)) {
                        m.moves.push(mv.clone());
                    }
                }
            }
        }
        let has_stats = page.has_stats();
        if let Some(ab) = page.ability {
            m.ability = Some(ab);
        }
        if let Some(it) = page.item {
            m.item = Some(it);
        }
        if let Some(nat) = page.nature {
            m.nature = Some(nat);
        }
        if has_stats {
            let old_count = m
                .stats
                .map(|s| s.iter().filter(|v| v.is_some()).count())
                .unwrap_or(0);
            let new_count = page.stats.iter().filter(|v| v.is_some()).count();
            let all_sps = page.sps.iter().all(Option::is_some);
            let new_sps = all_sps.then(|| page.sps.map(|v| v.unwrap_or(0)));
            let valid_new_sps =
                new_sps.filter(|s| s.iter().all(|&v| v <= 32) && s.iter().sum::<u16>() <= 66);

            if new_count >= old_count {
                if m.stats != Some(page.stats) && valid_new_sps.is_none() {
                    m.sps = None;
                }
                m.stats = Some(page.stats);
            }
            if let Some(sps) = valid_new_sps {
                m.sps = Some(sps);
            }
        }
        self.last = Some(m.species.clone());
        at
    }

    /// Ensures a Box left-rail member is present in the scan list even before
    /// its held item or summary page is read.
    pub fn ensure_member(&mut self, species: &str) {
        if self.index_of(species).is_none() && self.members.len() < 6 {
            self.members.push(Scanned {
                species: species.to_string(),
                ..Scanned::default()
            });
        }
    }

    /// Records a held item read from a team-list row (Team Preview, Show
    /// Summary left rail, or Box team list).
    pub fn set_item(&mut self, species: &str, item: String, create_if_missing: bool) {
        if let Some(at) = self.index_of(species) {
            self.members[at].item = Some(item);
        } else if create_if_missing && self.members.len() < 6 {
            self.members.push(Scanned {
                species: species.to_string(),
                item: Some(item),
                ..Scanned::default()
            });
        }
    }

    /// Records a member seen on your side of Team Preview, keeping any richer
    /// item/moves/stats already scanned from Show Summary.
    pub fn set_preview_member(&mut self, species: &str, item: Option<String>) {
        if let Some(at) = self.index_of(species) {
            if let Some(it) = item {
                self.members[at].item = Some(it);
            }
        } else if self.members.len() < 6 {
            self.members.push(Scanned {
                species: species.to_string(),
                item,
                ..Scanned::default()
            });
        }
    }

    /// Removes one scanned member by species name.
    pub fn remove(&mut self, species: &str) {
        if let Some(at) = self.index_of(species) {
            let removed = self.members.remove(at);
            if self
                .last
                .as_deref()
                .is_some_and(|l| normalize(l) == normalize(&removed.species))
            {
                self.last = self.members.last().map(|m| m.species.clone());
            }
        }
    }

    /// Resets scanned members between battles.
    pub fn clear(&mut self) {
        self.members.clear();
        self.last = None;
    }

    pub fn team(&self) -> Vec<TeamMember> {
        self.members
            .iter()
            .map(|m| TeamMember {
                species: m.species.clone(),
                nickname: None,
                gender: None,
                item: m.item.clone(),
                ability: m.ability.clone(),
                nature: m.nature.clone(),
                sps: m.sps.unwrap_or_default(),
                moves: m.moves.clone(),
            })
            .collect()
    }

    pub fn data(&self) -> ScanData {
        let members = self
            .members
            .iter()
            .map(|m| ScanMember {
                species: display(&m.species),
                stats: m.stats.is_some(),
                moves: !m.moves.is_empty(),
                ability: m.ability.clone(),
                item: m.item.clone(),
            })
            .collect();
        let latest = self
            .last
            .as_ref()
            .and_then(|s| self.members.iter().find(|m| &m.species == s));
        let detail = latest
            .map(|m| {
                let nature = m.nature.clone();
                let spread: Vec<String> = m
                    .sps
                    .unwrap_or_default()
                    .iter()
                    .zip(STAT_NAMES)
                    .filter(|(v, _)| **v > 0)
                    .map(|(v, n)| format!("{v} {n}"))
                    .collect();
                let mut read: Vec<String> = Vec::new();
                if let Some(n) = nature {
                    read.push(n);
                }
                if !spread.is_empty() {
                    read.push(spread.join(" / "));
                }
                if let Some(it) = &m.item {
                    read.push(format!("@ {it}"));
                }
                if read.is_empty() {
                    format!("{} found", display(&m.species))
                } else {
                    format!("{} read for {}", read.join(", "), display(&m.species))
                }
            })
            .unwrap_or_else(|| "Waiting for a member's summary in the game.".to_string());
        ScanData {
            active: self.active,
            note: if self.members.is_empty() {
                detail
            } else {
                format!("{} of 6. {detail}", self.members.len().min(6))
            },
            paste: if self.members.is_empty() {
                String::new()
            } else {
                write_team(&self.team())
            },
            members,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_build_a_team() {
        let mut scan = ScanState::default();
        scan.add(
            "Pawmot",
            Summary {
                moves: vec!["Double Shock".into(), "Ice Punch".into()],
                ability: Some("Iron Fist".into()),
                item: Some("Focus Sash".into()),
                nature: Some("Jolly".into()),
                stats: [
                    Some(147),
                    Some(167),
                    Some(90),
                    Some(81),
                    Some(80),
                    Some(172),
                ],
                sps: [Some(2), Some(32), Some(0), Some(0), Some(0), Some(32)],
            },
        );
        let data = scan.data();
        assert!(data.members[0].stats && data.members[0].moves);
        assert_eq!(data.members[0].item.as_deref(), Some("Focus Sash"));
        assert!(
            data.note
                .starts_with("1 of 6. Jolly, 2 HP / 32 Atk / 32 Spe, @ Focus Sash read for Pawmot"),
            "{}",
            data.note
        );
        let team = duelnote_battle::team::parse_team(&data.paste).unwrap();
        assert_eq!(team[0].ability.as_deref(), Some("Iron Fist"));
        assert_eq!(team[0].item.as_deref(), Some("Focus Sash"));
        assert_eq!(team[0].sps, [2, 32, 0, 0, 0, 32]);
        assert_eq!(team[0].moves, ["Double Shock", "Ice Punch"]);
    }

    #[test]
    fn partial_transition_frame_never_clobbers_scanned_moves_or_item() {
        let mut scan = ScanState::default();
        scan.add(
            "Charizard",
            Summary {
                moves: vec![
                    "Heat Wave".into(),
                    "Solar Beam".into(),
                    "Air Slash".into(),
                    "Protect".into(),
                ],
                ability: Some("Blaze".into()),
                item: Some("Charizardite Y".into()),
                ..Summary::default()
            },
        );
        // A blurry transition frame only picks up one move and drops item/ability.
        scan.add(
            "Charizard",
            Summary {
                moves: vec!["Heat Wave".into()],
                ..Summary::default()
            },
        );
        let team = scan.team();
        assert_eq!(
            team[0].moves,
            ["Heat Wave", "Solar Beam", "Air Slash", "Protect"]
        );
        assert_eq!(team[0].ability.as_deref(), Some("Blaze"));
        assert_eq!(team[0].item.as_deref(), Some("Charizardite Y"));
    }

    #[test]
    fn sanitize_rejects_ui_labels_and_illegal_moves_and_fixes_ocr_typos() {
        let dex_json = r#"{
            "schema": 1,
            "species": {
                "charizard": {
                    "name": "Charizard",
                    "num": 6,
                    "types": ["Fire", "Flying"],
                    "baseStats": [78, 84, 78, 109, 85, 100],
                    "abilities": {"0": "Blaze", "H": "Solar Power"}
                }
            },
            "moves": {
                "heatwave": { "name": "Heat Wave", "type": "Fire", "category": "Special", "basePower": 95, "accuracy": 90, "pp": 10, "shortDesc": "" },
                "protect": { "name": "Protect", "type": "Normal", "category": "Status", "basePower": 0, "accuracy": null, "pp": 10, "shortDesc": "" },
                "spore": { "name": "Spore", "type": "Grass", "category": "Status", "basePower": 0, "accuracy": 100, "pp": 15, "shortDesc": "" }
            },
            "abilities": {
                "blaze": { "name": "Blaze", "shortDesc": "" }
            },
            "items": {
                "charizarditey": { "name": "Charizardite Y", "shortDesc": "" }
            },
            "typechart": { "types": [], "damageTaken": {} }
        }"#;
        let dex = Dex::from_json(dex_json).unwrap();
        let learnsets = Learnsets::from_json(r#"{"charizard": ["heatwave", "protect"]}"#).unwrap();

        let dirty = Summary {
            moves: vec![
                "Held Items".into(),
                "Heat Wve".into(),
                "Spore".into(),
                "Protect".into(),
            ],
            ability: Some("Blaz".into()),
            item: Some("Charizardite Y".into()),
            ..Summary::default()
        };
        let clean = sanitize_summary("Charizard", dirty, Some(&dex), Some(&learnsets));
        assert_eq!(clean.moves, ["Heat Wave", "Protect"]);
        assert_eq!(clean.ability.as_deref(), Some("Blaze"));
        assert_eq!(clean.item.as_deref(), Some("Charizardite Y"));
    }

    #[test]
    fn set_item_populates_team_list_items() {
        let mut scan = ScanState::default();
        scan.set_item("Charizard", "Charizardite Y".into(), true);
        scan.set_item("Slowbro", "Slowbronite".into(), true);
        assert_eq!(scan.members.len(), 2);
        assert_eq!(scan.members[0].item.as_deref(), Some("Charizardite Y"));
        assert_eq!(scan.members[1].item.as_deref(), Some("Slowbronite"));
    }

    #[test]
    fn remove_and_clear_update_scanned_members() {
        let mut scan = ScanState::default();
        scan.set_item("Slowbro", "Slowbronite".into(), true);
        scan.set_item("Garchomp", "Choice Scarf".into(), true);
        scan.last = Some("Garchomp".into());
        scan.remove("Garchomp");
        assert_eq!(scan.members.len(), 1);
        assert_eq!(scan.members[0].species, "Slowbro");
        assert_eq!(scan.last.as_deref(), Some("Slowbro"));
        scan.clear();
        assert!(scan.members.is_empty());
        assert_eq!(scan.last, None);
    }
}
