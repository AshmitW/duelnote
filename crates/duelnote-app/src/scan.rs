//! Scan from game: members read off the game's summary screens, kept until
//! the user saves them as a team.

use std::sync::{Arc, Mutex};

use duelnote_battle::{
    names::display,
    scan::{MovesPage, Page, StatsPage},
    team::{TeamMember, write_team},
};
use duelnote_ui::model::{ScanData, ScanMember};

const STAT_NAMES: [&str; 6] = ["HP", "Atk", "Def", "SpA", "SpD", "Spe"];

#[derive(Debug, Clone, Default)]
pub struct Scanned {
    pub species: String,
    pub moves: Option<MovesPage>,
    pub stats: Option<StatsPage>,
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
    /// Adds what a page showed to its member. Returns the member's index.
    pub fn add(&mut self, species: &str, page: Page) -> usize {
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
        match page {
            Page::Moves(p) => m.moves = Some(p),
            Page::Stats(p) => {
                if m.stats.as_ref() != Some(&p) {
                    m.sps = None;
                }
                m.stats = Some(p);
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
                item: m.moves.as_ref().and_then(|p| p.item.clone()),
                ability: m.moves.as_ref().and_then(|p| p.ability.clone()),
                nature: m.stats.as_ref().and_then(|p| p.nature.clone()),
                sps: m.sps.unwrap_or_default(),
                moves: m
                    .moves
                    .as_ref()
                    .map(|p| p.moves.clone())
                    .unwrap_or_default(),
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
                moves: m.moves.is_some(),
            })
            .collect();
        let latest = self
            .last
            .as_ref()
            .and_then(|s| self.members.iter().find(|m| &m.species == s));
        let detail = latest
            .map(|m| {
                let nature = m.stats.as_ref().and_then(|s| s.nature.clone());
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
            .unwrap_or_else(|| {
                "Show a member's Stats or Moves & More screen in the game.".to_string()
            });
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
    fn pages_build_a_team() {
        let mut scan = ScanState::default();
        scan.add(
            "Pawmot",
            Page::Moves(MovesPage {
                moves: vec!["Double Shock".into(), "Ice Punch".into()],
                ability: Some("Iron Fist".into()),
                item: Some("Life Orb".into()),
            }),
        );
        let at = scan.add(
            "Pawmot",
            Page::Stats(StatsPage {
                nature: Some("Jolly".into()),
                stats: [None; 6],
            }),
        );
        scan.members[at].sps = Some([0, 32, 0, 0, 0, 32]);
        let data = scan.data();
        assert_eq!(data.members.len(), 1);
        assert!(data.members[0].stats && data.members[0].moves);
        assert!(
            data.note
                .starts_with("1 of 6. Jolly, 32 Atk / 32 Spe read for Pawmot"),
            "{}",
            data.note
        );
        let team = duelnote_battle::team::parse_team(&data.paste).unwrap();
        assert_eq!(team[0].item.as_deref(), Some("Life Orb"));
        assert_eq!(team[0].nature.as_deref(), Some("Jolly"));
        assert_eq!(team[0].sps[5], 32);
    }
}
