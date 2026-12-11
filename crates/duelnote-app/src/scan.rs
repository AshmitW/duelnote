//! Scan from game: members read off the game's summary screens, kept until
//! the user saves them as a team.

use std::sync::{Arc, Mutex};

use duelnote_battle::{
    names::display,
    scan::Summary,
    team::{TeamMember, write_team},
};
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

impl ScanState {
    /// Adds what a summary showed to its member. Returns the member's index.
    pub fn add(&mut self, species: &str, page: Summary) -> usize {
        let at = match self.members.iter().position(|m| m.species == species) {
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
            m.moves = page.moves.clone();
        }
        m.ability = page.ability.clone().or(m.ability.take());
        m.item = page.item.clone().or(m.item.take());
        m.nature = page.nature.clone().or(m.nature.take());
        if page.has_stats() {
            if m.stats != Some(page.stats) {
                m.sps = None;
            }
            m.stats = Some(page.stats);
            // Printed stat points need no working out.
            if page.sps.iter().all(Option::is_some) {
                m.sps = Some(page.sps.map(|v| v.unwrap_or(0)));
            }
        }
        self.last = Some(species.to_string());
        at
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
                ..Summary::default()
            },
        );
        let data = scan.data();
        assert!(data.members[0].stats && data.members[0].moves);
        assert!(
            data.note
                .starts_with("1 of 6. Jolly, 2 HP / 32 Atk / 32 Spe read for Pawmot"),
            "{}",
            data.note
        );
        let team = duelnote_battle::team::parse_team(&data.paste).unwrap();
        assert_eq!(team[0].ability.as_deref(), Some("Iron Fist"));
        assert_eq!(team[0].sps, [2, 32, 0, 0, 0, 32]);
        assert_eq!(team[0].moves, ["Double Shock", "Ice Punch"]);
    }
}
