//! The user's team, imported from a Showdown-format paste.
//!
//! Spreads are Stat Points. Pastes may label them "SPs:" or, from tools that
//! reuse the old field, "EVs:"; both are read as SP and checked against the
//! game's limits.

use serde::{Deserialize, Serialize};

use crate::stats::{SP_MAX_PER_STAT, SP_TOTAL, spread_is_valid};

/// Stat order used everywhere: HP, Atk, Def, SpA, SpD, Spe.
pub const STATS: [&str; 6] = ["HP", "Atk", "Def", "SpA", "SpD", "Spe"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gender {
    Male,
    Female,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TeamMember {
    pub species: String,
    pub nickname: Option<String>,
    pub gender: Option<Gender>,
    pub item: Option<String>,
    pub ability: Option<String>,
    pub nature: Option<String>,
    pub sps: [u16; 6],
    pub moves: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PasteError {
    #[error("line {line}: {reason}")]
    Line { line: usize, reason: String },
    #[error("{species}: {reason}")]
    Member { species: String, reason: String },
    #[error("the paste has no team members")]
    Empty,
    #[error("a team has at most 6 members, the paste has {0}")]
    TooMany(usize),
}

/// Reads a team paste. Blank lines separate members.
pub fn parse_team(paste: &str) -> Result<Vec<TeamMember>, PasteError> {
    let mut team = Vec::new();
    let mut current: Option<TeamMember> = None;
    for (i, raw) in paste.lines().enumerate() {
        let line = raw.trim();
        let number = i + 1;
        if line.is_empty() {
            if let Some(member) = current.take() {
                team.push(finish(member)?);
            }
            continue;
        }
        let Some(member) = current.as_mut() else {
            current = Some(first_line(line));
            continue;
        };
        let bad = |reason: &str| PasteError::Line {
            line: number,
            reason: reason.into(),
        };
        if let Some(moves) = line.strip_prefix('-') {
            let name = moves.trim();
            if member.moves.len() == 4 {
                return Err(bad("more than 4 moves"));
            }
            member.moves.push(name.to_string());
        } else if let Some(ability) = line.strip_prefix("Ability:") {
            member.ability = Some(ability.trim().to_string());
        } else if let Some(spread) = line
            .strip_prefix("SPs:")
            .or_else(|| line.strip_prefix("EVs:"))
        {
            member.sps = parse_spread(spread).map_err(|r| bad(&r))?;
        } else if let Some(nature) = line.strip_suffix(" Nature") {
            member.nature = Some(nature.trim().to_string());
        } else if [
            "Level:",
            "IVs:",
            "Tera Type:",
            "Shiny:",
            "Happiness:",
            "Gigantamax:",
        ]
        .iter()
        .any(|p| line.starts_with(p))
        {
            // Not used in this game: levels are fixed at 50 and there are no IVs.
        } else {
            return Err(bad(&format!("not a team line: {line}")));
        }
    }
    if let Some(member) = current {
        team.push(finish(member)?);
    }
    match team.len() {
        0 => Err(PasteError::Empty),
        n if n > 6 => Err(PasteError::TooMany(n)),
        _ => Ok(team),
    }
}

/// "Nick (Species) (M) @ Item", where every part but the species is optional.
fn first_line(line: &str) -> TeamMember {
    let (name, item) = match line.split_once(" @ ") {
        Some((name, item)) => (name.trim(), Some(item.trim().to_string())),
        None => (line, None),
    };
    let mut name = name.to_string();
    let mut gender = None;
    for (tag, g) in [("(M)", Gender::Male), ("(F)", Gender::Female)] {
        if let Some(rest) = name.strip_suffix(tag) {
            gender = Some(g);
            name = rest.trim().to_string();
        }
    }
    let (species, nickname) = match (name.rfind(" ("), name.ends_with(')')) {
        (Some(open), true) => (
            name[open + 2..name.len() - 1].to_string(),
            Some(name[..open].trim().to_string()),
        ),
        _ => (name, None),
    };
    TeamMember {
        species,
        nickname,
        gender,
        item,
        ..TeamMember::default()
    }
}

/// "2 HP / 32 Atk / 32 Spe"; stats not named are 0.
fn parse_spread(text: &str) -> Result<[u16; 6], String> {
    let mut sps = [0; 6];
    for part in text.split('/') {
        let mut words = part.split_whitespace();
        let (Some(value), Some(stat), None) = (words.next(), words.next(), words.next()) else {
            return Err(format!("unreadable spread part: {}", part.trim()));
        };
        let value: u16 = value
            .parse()
            .map_err(|_| format!("not a number: {value}"))?;
        let slot = STATS
            .iter()
            .position(|s| s.eq_ignore_ascii_case(stat))
            .ok_or_else(|| format!("unknown stat: {stat}"))?;
        sps[slot] = value;
    }
    Ok(sps)
}

fn finish(member: TeamMember) -> Result<TeamMember, PasteError> {
    if !spread_is_valid(member.sps) {
        return Err(PasteError::Member {
            species: member.species,
            reason: format!(
                "at most {SP_MAX_PER_STAT} SP in a stat and {SP_TOTAL} in all, this has {}",
                member.sps.iter().sum::<u16>()
            ),
        });
    }
    if member.moves.is_empty() {
        return Err(PasteError::Member {
            species: member.species,
            reason: "no moves".into(),
        });
    }
    Ok(member)
}

/// Writes a team back out in the same format, with SPs.
pub fn write_team(team: &[TeamMember]) -> String {
    let mut out = String::new();
    for m in team {
        let name = match &m.nickname {
            Some(nick) => format!("{nick} ({})", m.species),
            None => m.species.clone(),
        };
        let gender = match m.gender {
            Some(Gender::Male) => " (M)",
            Some(Gender::Female) => " (F)",
            None => "",
        };
        out.push_str(&name);
        out.push_str(gender);
        if let Some(item) = &m.item {
            out.push_str(&format!(" @ {item}"));
        }
        out.push('\n');
        if let Some(ability) = &m.ability {
            out.push_str(&format!("Ability: {ability}\n"));
        }
        let spread: Vec<String> = m
            .sps
            .iter()
            .zip(STATS)
            .filter(|(sp, _)| **sp > 0)
            .map(|(sp, stat)| format!("{sp} {stat}"))
            .collect();
        if !spread.is_empty() {
            out.push_str(&format!("SPs: {}\n", spread.join(" / ")));
        }
        if let Some(nature) = &m.nature {
            out.push_str(&format!("{nature} Nature\n"));
        }
        for mv in &m.moves {
            out.push_str(&format!("- {mv}\n"));
        }
        out.push('\n');
    }
    out
}

/// How well a saved team fits the species seen on your side so far: the
/// number seen that are in it, or `None` when any seen one is missing.
/// Matches by species name or saved nickname.
pub fn fit(team: &[TeamMember], seen: &[String]) -> Option<usize> {
    seen.iter()
        .all(|s| {
            team.iter().any(|m| {
                crate::names::same_mon(s, &m.species)
                    || m.nickname
                        .as_deref()
                        .is_some_and(|n| crate::names::same_mon(s, n))
            })
        })
        .then_some(seen.len())
}

/// A team made from what a battle (and team preview) showed of your side:
/// species, items, abilities, spreads and moves seen.
pub fn draft(side: &crate::state::SideState) -> Vec<TeamMember> {
    side.team
        .iter()
        .filter(|m| m.seen || m.previewed)
        .map(|m| TeamMember {
            species: crate::names::display(&m.name),
            item: m.item.clone(),
            ability: m.ability.clone(),
            nature: m.nature.clone(),
            sps: m.sps,
            moves: m.moves.clone(),
            ..TeamMember::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn teams_fit_what_was_seen() {
        let team = parse_team("Garchomp\n- Earthquake\n\nPelipper\n- Hurricane").unwrap();
        assert_eq!(fit(&team, &["Garchomp".into()]), Some(1));
        assert_eq!(fit(&team, &[]), Some(0));
        assert_eq!(fit(&team, &["Garchomp".into(), "Incineroar".into()]), None);
    }

    use super::*;

    const PASTE: &str = "\
Chompy (Garchomp) (F) @ Choice Scarf
Ability: Rough Skin
Level: 50
SPs: 2 HP / 32 Atk / 32 Spe
Jolly Nature
- Earthquake
- Dragon Claw
- Rock Slide
- Poison Jab

Pawmot @ Life Orb
Ability: Iron Fist
EVs: 32 Atk / 2 Def / 32 Spe
Adamant Nature
- Fake Out
- Close Combat
";

    #[test]
    fn reads_a_paste() {
        let team = parse_team(PASTE).unwrap();
        assert_eq!(team.len(), 2);
        let g = &team[0];
        assert_eq!(g.species, "Garchomp");
        assert_eq!(g.nickname.as_deref(), Some("Chompy"));
        assert_eq!(g.gender, Some(Gender::Female));
        assert_eq!(g.item.as_deref(), Some("Choice Scarf"));
        assert_eq!(g.sps, [2, 32, 0, 0, 0, 32]);
        assert_eq!(g.nature.as_deref(), Some("Jolly"));
        assert_eq!(g.moves.len(), 4);
        assert_eq!(team[1].sps, [0, 32, 2, 0, 0, 32]);
        assert_eq!(team[1].nickname, None);
    }

    #[test]
    fn writes_what_it_reads() {
        let team = parse_team(PASTE).unwrap();
        assert_eq!(parse_team(&write_team(&team)).unwrap(), team);
    }

    #[test]
    fn rejects_bad_teams() {
        let too_many_sp = "Garchomp\nSPs: 32 HP / 32 Atk / 32 Spe\n- Earthquake\n";
        assert!(matches!(
            parse_team(too_many_sp),
            Err(PasteError::Member { .. })
        ));
        let five_moves = "Garchomp\n- A\n- B\n- C\n- D\n- E\n";
        assert!(matches!(
            parse_team(five_moves),
            Err(PasteError::Line { line: 6, .. })
        ));
        assert_eq!(parse_team("\n\n"), Err(PasteError::Empty));
        let junk = "Garchomp\nthis is not a team line\n- A\n";
        assert!(matches!(
            parse_team(junk),
            Err(PasteError::Line { line: 2, .. })
        ));
    }
}
