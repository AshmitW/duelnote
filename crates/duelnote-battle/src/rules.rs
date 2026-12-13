//! Rule-based game checker: validates every reading against Pokémon's rules,
//! Champions game data and the current battle state before it is applied.
//!
//! A reading that breaks a rule is repaired when an unambiguous match exists
//! (for example a one-letter typo on a move the species learns), or marked
//! unclear so it can be reread from more frames or checked by the user, never
//! used as is to invent phantom battlers, impossible moves or false turns.

use crate::{
    event::Side,
    message::{Message, Mon},
    names,
    state::BattleState,
    team::TeamMember,
};

/// Game data the checker uses alongside the built-in species list and
/// learnset check.
#[derive(Debug, Clone, Default)]
pub struct RuleData {
    /// Your saved team for the current battle (or all saved teams' members when
    /// none is matched yet).
    pub own_team: Vec<TeamMember>,
    /// True once `own_team` is narrowed to the single matched team being played.
    pub own_team_matched: bool,
    /// Canonical move names in the regulation (for fuzzy-repairing OCR typos).
    pub known_moves: Vec<String>,
}

/// Outcome of checking one message reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    /// Reading passed all rules (possibly with canonicalized move/species names).
    Valid(Message),
    /// Reading broke a game rule and must not mutate battle state as-is.
    Unclear(&'static str),
}

/// Moves that can legally call other moves not listed in a Pokémon's 4 slots.
const CALLING_MOVES: [&str; 8] = [
    "metronome",
    "sleeptalk",
    "copycat",
    "assist",
    "mirrormove",
    "mefirst",
    "naturepower",
    "transform",
];

/// Valid battle stat names in Pokémon messages, with canonical display spelling.
const VALID_STATS: [&str; 8] = [
    "Attack",
    "Defense",
    "Sp. Atk",
    "Sp. Def",
    "Speed",
    "accuracy",
    "evasiveness",
    "critical-hit ratio",
];

/// Canonicalizes a stat name from a stat-change message, returning `None` if it
/// isn't a real Pokémon battle stat (e.g. "Fire-type moves").
pub fn canonical_stat(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let norm = names::normalize(trimmed);
    for &stat in &VALID_STATS {
        if names::normalize(stat) == norm {
            return Some(stat);
        }
    }
    VALID_STATS
        .iter()
        .copied()
        .map(|s| (s, names::similarity(trimmed, s)))
        .filter(|&(_, sim)| sim >= 0.8)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s)
}

/// True when the raw line clearly came from health boxes or the battle log
/// summary rows rather than a battle message (e.g. "2/147 100/217 Poisoned").
pub fn looks_like_hud_noise(raw: &str) -> bool {
    let has_hp_ratio = raw.split_whitespace().any(|tok| {
        tok.split_once('/').is_some_and(|(a, b)| {
            !a.is_empty()
                && !b.is_empty()
                && a.chars().all(|c| c.is_ascii_digit())
                && b.chars().all(|c| c.is_ascii_digit())
        })
    });
    if has_hp_ratio {
        return true;
    }
    let lower = raw.to_lowercase();
    lower.contains("'s hp:") || lower.contains("→") || lower.contains("->")
}

/// Words that appear in message fragments misparsed as battler names, never in
/// real species names or normal nicknames.
const FRAGMENT_PHRASES: [&str; 12] = [
    "the power of",
    "power of the",
    "the opposing",
    "fainted ",
    "hp restored",
    "fire-type",
    "water-type",
    "grass-type",
    "electric-type",
    " moves",
    "attack fell",
    "attack rose",
];

/// Whether a parsed battler name is plausible as either a real species, an
/// already-known battler on that side, or a reasonable nickname (never a
/// sentence fragment).
pub fn plausible_battler_name(state: &BattleState, side: Side, name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        // Empty name happens when the main reader drops Korean; allowed if a
        // single battler is active on that side.
        return state.side(side).active.iter().flatten().count() <= 1;
    }
    if state.side(side).find(trimmed).is_some() {
        return true;
    }
    if names::species(trimmed).is_some() {
        return true;
    }
    let lower = trimmed.to_lowercase();
    if FRAGMENT_PHRASES.iter().any(|p| lower.contains(p)) {
        return false;
    }
    // Pokémon nicknames are at most 12 characters in game (allow a little room
    // for OCR spacing), at most 2 words, and cannot contain digits with slashes.
    let chars = trimmed.chars().count();
    let words = trimmed.split_whitespace().count();
    (2..=16).contains(&chars)
        && words <= 2
        && !trimmed.contains('/')
        && trimmed.chars().any(char::is_alphabetic)
}

/// Checks and optionally repairs a parsed message against game rules and data.
pub fn check_message(rules: &RuleData, state: &BattleState, raw: &str) -> CheckResult {
    if looks_like_hud_noise(raw) {
        return CheckResult::Unclear("health box or log header read as a message");
    }
    let mut msg = crate::message::parse(raw);
    match &mut msg {
        Message::SentOut { side, mons, .. } => {
            if mons.is_empty() {
                return CheckResult::Unclear("no battler named in send-out");
            }
            for m in mons.iter_mut() {
                if !plausible_battler_name(state, *side, m) {
                    return CheckResult::Unclear("send-out name is not a valid battler");
                }
            }
        }
        Message::Withdrew { side, mon } => {
            if !plausible_battler_name(state, *side, mon) {
                return CheckResult::Unclear("withdrawn name is not a valid battler");
            }
        }
        Message::StatChange { mon, stats, .. } => {
            let mut clean_stats = Vec::with_capacity(stats.len());
            for s in stats.iter() {
                let Some(canon) = canonical_stat(s) else {
                    return CheckResult::Unclear("not a valid battle stat");
                };
                clean_stats.push(canon.to_string());
            }
            if clean_stats.is_empty() {
                return CheckResult::Unclear("missing stat name");
            }
            *stats = clean_stats;
            let targets = crate::message::split_names(&mon.name);
            if targets.is_empty()
                || !targets
                    .iter()
                    .all(|t| plausible_battler_name(state, mon.side, t))
            {
                return CheckResult::Unclear("stat change target is not a valid battler");
            }
        }
        Message::UsedMove { mon, name } => {
            if !plausible_battler_name(state, mon.side, &mon.name) {
                return CheckResult::Unclear("move user is not a valid battler");
            }
            match check_move(rules, state, mon, name) {
                Ok(fixed) => *name = fixed,
                Err(reason) => return CheckResult::Unclear(reason),
            }
        }
        Message::Fainted { mon }
        | Message::MegaReacting { mon, .. }
        | Message::MegaEvolved { mon, .. }
        | Message::Recoil { mon }
        | Message::Flinched { mon }
        | Message::Protected { mon }
        | Message::LostHp { mon }
        | Message::EnergyDrained { mon }
        | Message::StatusInflicted { mon, .. }
        | Message::TrickRoom { mon }
        | Message::ItemUsed { mon, .. }
        | Message::HpRestored { mon }
        | Message::StatusDamage { mon, .. }
        | Message::WeatherDamage { mon }
        | Message::FlashFire { mon }
        | Message::TypeChanged { mon, .. }
        | Message::IllusionBroke { mon }
        | Message::Commander { mon, .. }
        | Message::SealedMoves { mon }
        | Message::CuredStatus { mon, .. }
        | Message::CannotMove { mon }
        | Message::MoveEffect { mon }
        | Message::HazardDamage { mon } => {
            if !plausible_battler_name(state, mon.side, &mon.name) {
                return CheckResult::Unclear("battler name is not valid");
            }
        }
        Message::MoveFailed { mon: Some(mon), .. } => {
            if !plausible_battler_name(state, mon.side, &mon.name) {
                return CheckResult::Unclear("battler name is not valid");
            }
        }
        Message::Effective {
            target: Some(mon), ..
        }
        | Message::CriticalHit { target: Some(mon) } => {
            if !plausible_battler_name(state, mon.side, &mon.name) {
                return CheckResult::Unclear("target name is not valid");
            }
        }
        Message::Unknown(_) => return CheckResult::Unclear("unrecognised battle message"),
        _ => {}
    }
    CheckResult::Valid(msg)
}

/// Validates (and fuzzy-repairs) a move name for `mon` against your saved team
/// and Champions learnsets.
fn check_move(
    rules: &RuleData,
    state: &BattleState,
    mon: &Mon,
    raw_move: &str,
) -> Result<String, &'static str> {
    let mv = raw_move.trim();
    if mv.is_empty() {
        return Err("empty move name");
    }
    if names::normalize(mv) == "struggle" {
        return Ok("Struggle".to_string());
    }
    let resolved_species = state
        .mon(mon.side, &mon.name)
        .filter(|m| !m.pending)
        .map(|m| m.name.as_str())
        .or_else(|| names::species(&mon.name));

    // 1. For your side, check against the matched saved team's moves first.
    if mon.side == Side::Own && rules.own_team_matched {
        let member = rules.own_team.iter().find(|m| {
            resolved_species.is_some_and(|sp| names::same_mon(sp, &m.species))
                || names::same_mon(&mon.name, &m.species)
                || m.nickname
                    .as_deref()
                    .is_some_and(|n| names::same_mon(&mon.name, n))
        });
        if let Some(member) = member
            && !member.moves.is_empty()
        {
            if let Some(matched) = closest_move(mv, &member.moves, 0.78) {
                return Ok(matched);
            }
            let can_call_other = member
                .moves
                .iter()
                .any(|m| CALLING_MOVES.contains(&names::normalize(m).as_str()));
            if member.moves.len() >= 4 && !can_call_other {
                return Err("move is not on your saved team member");
            }
        }
    }

    // 2. Canonicalize against Champions dex move list (preferring moves the
    //    species can actually learn).
    if let Some(sp) = resolved_species {
        if !rules.known_moves.is_empty() {
            // Exact match first.
            let norm = names::normalize(mv);
            if let Some(exact) = rules
                .known_moves
                .iter()
                .find(|k| names::normalize(k) == norm)
            {
                if names::could_know(sp, exact) {
                    return Ok(exact.clone());
                }
                return Err("species cannot learn this move");
            }
            // Fuzzy match restricted to moves the species can learn.
            let learnable: Vec<String> = rules
                .known_moves
                .iter()
                .filter(|k| names::could_know(sp, k))
                .cloned()
                .collect();
            if let Some(repaired) = closest_move(mv, &learnable, 0.76) {
                return Ok(repaired);
            }
            // If no learnable move matched, check whether it's an illegal move
            // or completely garbled text.
            if closest_move(mv, &rules.known_moves, 0.85).is_some() {
                return Err("species cannot learn this move");
            }
            return Err("move name not recognised in regulation data");
        }
        if !names::could_know(sp, mv) {
            return Err("species cannot learn this move");
        }
    } else if !rules.known_moves.is_empty()
        && let Some(repaired) = closest_move(mv, &rules.known_moves, 0.80)
    {
        return Ok(repaired);
    }

    Ok(mv.to_string())
}

fn closest_move(read: &str, candidates: &[String], threshold: f32) -> Option<String> {
    let norm = names::normalize(read);
    if let Some(exact) = candidates.iter().find(|c| names::normalize(c) == norm) {
        return Some(exact.clone());
    }
    candidates
        .iter()
        .map(|c| (c, names::similarity(read, c)))
        .filter(|&(_, s)| s >= threshold)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c.clone())
}

/// Whether a message can legally open a new turn after the choosing screen.
/// End-of-turn messages, move-selection menu warnings, and move sub-messages
/// can never be the first line of a new turn.
pub fn can_open_turn(msg: &Message) -> bool {
    !matches!(
        msg,
        Message::HpRestored { .. }
            | Message::StatusDamage { .. }
            | Message::WeatherDamage { .. }
            | Message::WeatherEnded
            | Message::TerrainEnded
            | Message::TrickRoomEnded
            | Message::TailwindEnded { .. }
            | Message::ScreenEnded { .. }
            | Message::ItemUsed { .. }
            | Message::ChoiceLocked { .. }
            | Message::MenuNotice(_)
            | Message::Effective { .. }
            | Message::CriticalHit { .. }
            | Message::HitTimes { .. }
            | Message::Recoil { .. }
            | Message::LostHp { .. }
            | Message::EnergyDrained { .. }
            | Message::MoveEffect { .. }
            | Message::Hazard { .. }
            | Message::HazardDamage { .. }
            | Message::TypeChanged { .. }
            | Message::IllusionBroke { .. }
            | Message::Commander { .. }
            | Message::FieldCleared
            | Message::Forfeit
    )
}

/// Validates and resolves a name read off a HUD health box against the battle
/// state, preventing mid-slide clipped fragments ("bro", "homp", "not") from
/// inventing phantom battlers.
pub fn resolve_hud_name(state: &BattleState, side: Side, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let s = state.side(side);
    // 1. Direct match via existing team / nickname / species lookup.
    if let Some(idx) = s.find(trimmed) {
        return Some(s.team[idx].name.clone());
    }
    // 2. Clipped sliding-box suffix match against active battlers on this side
    //    ("bro" -> "Slowbro", "not" -> "Pawmot", "homp" -> "Garchomp").
    let norm = names::normalize(trimmed);
    let norm_len = norm.chars().count();
    if norm_len >= 3 {
        let active_mons: Vec<&str> = s
            .active
            .iter()
            .flatten()
            .filter_map(|&i| s.team.get(i))
            .map(|m| m.name.as_str())
            .collect();
        let mut suffix_hits = active_mons.iter().copied().filter(|&known| {
            let kn = names::normalize(known);
            let kn_chars: Vec<char> = kn.chars().collect();
            if kn_chars.len() <= norm_len {
                return false;
            }
            if kn.ends_with(&norm) || kn.contains(&norm) {
                return true;
            }
            // Allow 1-character OCR typo on a clipped suffix (e.g. "not" for "mot" in "Pawmot").
            let tail: String = kn_chars[kn_chars.len() - norm_len..].iter().collect();
            names::similarity(&norm, &tail) >= 0.65
        });
        if let (Some(only), None) = (suffix_hits.next(), suffix_hits.next()) {
            return Some(only.to_string());
        }
    }
    // 3. Real species name (e.g. joined mid-battle or Korean name skipped in SentOut).
    if let Some(sp) = names::species(trimmed) {
        return Some(sp.to_string());
    }
    // 4. Reject lowercase short fragments ("bro", "wbro", "homp", "not") and
    //    reject inventing extra unknown battlers when all active slots are full.
    let starts_lower = trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase());
    if starts_lower && norm_len < 6 {
        return None;
    }
    let slots = usize::from(
        state
            .format
            .unwrap_or(crate::event::Format::Singles)
            .active_slots(),
    );
    let active_filled = s.active.iter().take(slots).flatten().count();
    if active_filled >= slots {
        return None;
    }
    plausible_battler_name(state, side, trimmed).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        event::{Event, EventKind, Format},
        message::parse,
    };

    fn ev(turn: u16, text: &str) -> Event {
        Event {
            turn,
            time_ms: 0,
            side: None,
            kind: EventKind::Message(parse(text)),
            raw: Some(text.into()),
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        }
    }

    #[test]
    fn hud_noise_is_rejected_as_unclear() {
        let state = BattleState::default();
        let rules = RuleData::default();
        assert!(matches!(
            check_message(&rules, &state, "2/147 100/217 Poisoned Roisoned"),
            CheckResult::Unclear(_)
        ));
        assert!(matches!(
            check_message(&rules, &state, "Rillaboom's HP: 91% → 97%"),
            CheckResult::Unclear(_)
        ));
    }

    #[test]
    fn clipped_hud_names_resolve_to_active_battler_and_never_invent_phantoms() {
        let mut state = BattleState::from_events(&[
            Event {
                kind: EventKind::Preview {
                    format: Format::Doubles,
                    opponents: vec![Some("farigiraf".into()), Some("rillaboom".into())],
                },
                ..ev(0, "")
            },
            ev(0, "Go! Slowbro and Garchomp!"),
        ]);
        assert_eq!(
            resolve_hud_name(&state, Side::Own, "bro").as_deref(),
            Some("Slowbro")
        );
        assert_eq!(
            resolve_hud_name(&state, Side::Own, "wbro").as_deref(),
            Some("Slowbro")
        );
        assert_eq!(
            resolve_hud_name(&state, Side::Own, "homp").as_deref(),
            Some("Garchomp")
        );
        // Random garbage fragment when both slots are filled is rejected.
        assert_eq!(resolve_hud_name(&state, Side::Own, "xyz"), None);

        // "not" for "Pawmot" (1-letter typo on clipped suffix "mot").
        state.apply(&ev(1, "Come back, Slowbro!"));
        state.apply(&ev(1, "Go! Pawmot!"));
        assert_eq!(
            resolve_hud_name(&state, Side::Own, "not").as_deref(),
            Some("Pawmot")
        );
    }

    #[test]
    fn saved_team_move_validation_repairs_typos_and_rejects_impossible_moves() {
        let state = BattleState::from_events(&[ev(0, "Go! Slowbro!")]);
        let rules = RuleData {
            own_team: vec![TeamMember {
                species: "Slowbro".into(),
                moves: vec![
                    "Scald".into(),
                    "Calm Mind".into(),
                    "Slack Off".into(),
                    "Psychic".into(),
                ],
                ..Default::default()
            }],
            own_team_matched: true,
            known_moves: vec![
                "Scald".into(),
                "Calm Mind".into(),
                "Slack Off".into(),
                "Psychic".into(),
                "Grassy Terrain".into(),
            ],
        };
        // One-letter OCR typo repaired to the saved team's move.
        assert_eq!(
            check_message(&rules, &state, "Slowbro used Scaid!"),
            CheckResult::Valid(Message::UsedMove {
                mon: Mon {
                    side: Side::Own,
                    name: "Slowbro".into(),
                },
                name: "Scald".into(),
            })
        );
        // Move not on the saved team is rejected as unclear.
        assert!(matches!(
            check_message(&rules, &state, "Slowbro used Grassy Terrain!"),
            CheckResult::Unclear(_)
        ));
    }

    #[test]
    fn end_of_turn_and_menu_messages_cannot_open_a_turn() {
        assert!(!can_open_turn(&parse("Maushold had its HP restored.")));
        assert!(!can_open_turn(&parse(
            "The opposing Grapploct was hurt by its burn!"
        )));
        assert!(!can_open_turn(&parse(
            "The grass disappeared from the battlefield."
        )));
        assert!(!can_open_turn(&parse(
            "The Choice Scarf only allows the use of Earthquake!"
        )));
        assert!(can_open_turn(&parse(
            "The opposing Rillaboom used Fake Out!"
        )));
        assert!(can_open_turn(&parse("Sim withdrew Rillaboom!")));
    }
}
