//! The Teams page from the store: saved teams with their records, teams
//! played lately, and the offer to save one played without a saved team.

use std::collections::HashMap;

use duelnote_battle::{
    event::{Event, Format, Outcome},
    names::display,
    state::BattleState,
    storage::{BattleSummary, BattleTeam, StoredTeam},
    team::{TeamMember, draft, parse_team, write_team},
};
use duelnote_ui::model::{MemberData, TeamCardData, TeamRef, TeamsData, UnsavedBanner};
use jiff::{Timestamp, tz::TimeZone};

/// Recent covers this many days.
pub const RECENT_DAYS: i64 = 30;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// A stored battle with what the Teams page needs from it.
pub struct Played<'a> {
    pub summary: &'a BattleSummary,
    pub events: &'a [Event],
    pub link: BattleTeam,
}

/// "Today", "Yesterday", "6 Dec" or "6 Dec 2025".
pub(crate) fn day(ms: i64, now: Timestamp, tz: &TimeZone) -> String {
    let at = Timestamp::from_millisecond(ms)
        .unwrap_or(now)
        .to_zoned_datetime(tz.clone());
    let today = now.to_zoned_datetime(tz.clone()).date();
    match (today - at.date()).get_days() {
        0 => "today".into(),
        1 => "yesterday".into(),
        _ if at.year() == today.year() => at.strftime("%-d %b").to_string(),
        _ => at.strftime("%-d %b %Y").to_string(),
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

pub fn members(team: &[TeamMember]) -> Vec<MemberData> {
    team.iter()
        .map(|m| {
            let spread = {
                let any_sp = m.sps.iter().any(|&v| v > 0);
                let sp_text = format!(
                    "{}/{}/{}/{}/{}/{}",
                    m.sps[0], m.sps[1], m.sps[2], m.sps[3], m.sps[4], m.sps[5]
                );
                match (&m.nature, any_sp) {
                    (Some(n), true) => Some(format!("{n} · {sp_text}")),
                    (Some(n), false) => Some(n.clone()),
                    (None, true) => Some(sp_text),
                    (None, false) => None,
                }
            };
            MemberData {
                title: match &m.item {
                    Some(item) => format!("{} @ {item}", m.species),
                    None => m.species.clone(),
                },
                line: {
                    let moves = m.moves.join(", ");
                    match (&m.ability, moves.is_empty()) {
                        (Some(a), false) => format!("{a}. {moves}"),
                        (Some(a), true) => a.clone(),
                        (None, false) => moves,
                        (None, true) => "Nothing seen yet".into(),
                    }
                },
                species: m.species.clone(),
                item: m.item.clone(),
                ability: m.ability.clone(),
                spread,
                moves: m.moves.clone(),
            }
        })
        .collect()
}

/// A default name: the first member's, as "Garchomp team".
pub fn default_name(team: &[TeamMember]) -> String {
    team.first()
        .map(|m| format!("{} team", m.species))
        .unwrap_or_else(|| "New team".into())
}

fn record(battles: &[&Played]) -> (u32, u32) {
    battles
        .iter()
        .fold((0, 0), |(w, l), b| match b.summary.outcome {
            Some(Outcome::Won) => (w + 1, l),
            Some(Outcome::Lost) => (w, l + 1),
            _ => (w, l),
        })
}

fn saved_card(
    t: &StoredTeam,
    battles: &[&Played],
    now: Timestamp,
    tz: &TimeZone,
) -> (TeamCardData, i64) {
    let team = parse_team(&t.paste).unwrap_or_default();
    let (wins, losses) = record(battles);
    let last = battles.iter().map(|b| b.summary.started_at).max();
    let format = if t.doubles { "Doubles" } else { "Singles" };
    let saved = day(t.created_at, now, tz);
    let when = match last {
        Some(ms) => format!("Used {}", day(ms, now, tz)),
        None => "Not played yet".into(),
    };
    let about = match last {
        Some(ms) => format!("{format}. Saved {saved}, last used {}.", day(ms, now, tz)),
        None => format!("{format}. Saved {saved}."),
    };
    let card = TeamCardData {
        team: TeamRef::Saved(t.id),
        name: t.name.clone(),
        doubles: t.doubles,
        members: team.iter().map(|m| Some(m.species.clone())).collect(),
        favourite: t.favourite,
        wins,
        losses,
        when,
        about,
        sets: members(&team),
        paste: t.paste.clone(),
    };
    (card, last.unwrap_or(t.created_at))
}

/// The team a battle showed of your side, padded with unseen slots.
fn unsaved_members(state: &BattleState, doubles: bool) -> (Vec<TeamMember>, Vec<Option<String>>) {
    let team = draft(&state.own);
    let size = state.own.team.len().max(if doubles { 4 } else { 3 }).min(6);
    let mut slots: Vec<Option<String>> = team.iter().map(|m| Some(m.species.clone())).collect();
    slots.resize(size.max(slots.len()), None);
    (team, slots)
}

fn unsaved_card(p: &Played, now: Timestamp, tz: &TimeZone) -> TeamCardData {
    let state = BattleState::from_events(p.events);
    let doubles = p.summary.format == Some(Format::Doubles);
    let (team, slots) = unsaved_members(&state, doubles);
    let (wins, losses) = record(&[p]);
    let opponent = p.summary.opponent.clone();
    let when = capitalised(&day(p.summary.started_at, now, tz));
    TeamCardData {
        team: TeamRef::Unsaved(p.summary.id),
        name: "Not saved".into(),
        doubles,
        members: slots,
        favourite: false,
        wins,
        losses,
        when: match &opponent {
            Some(o) => format!("{when}, against {o}"),
            None => when.clone(),
        },
        about: format!(
            "{}. Played {}, not saved.",
            if doubles { "Doubles" } else { "Singles" },
            day(p.summary.started_at, now, tz)
        ),
        sets: members(&team),
        paste: write_team(&team),
    }
}

pub fn teams_data(
    teams: &[StoredTeam],
    played: &[Played],
    now: Timestamp,
    tz: &TimeZone,
) -> TeamsData {
    let mut by_team: HashMap<i64, Vec<&Played>> = HashMap::new();
    for p in played {
        if let Some(id) = p.link.team_id {
            by_team.entry(id).or_default().push(p);
        }
    }
    let mut saved: Vec<(TeamCardData, i64)> = teams
        .iter()
        .map(|t| {
            saved_card(
                t,
                by_team.get(&t.id).map_or(&[][..], Vec::as_slice),
                now,
                tz,
            )
        })
        .collect();
    saved.sort_by(|a, b| b.0.favourite.cmp(&a.0.favourite).then(b.1.cmp(&a.1)));

    let cutoff = now.as_millisecond() - RECENT_DAYS * DAY_MS;
    let mut recent_played: Vec<&Played> = played
        .iter()
        .filter(|p| p.summary.started_at >= cutoff)
        .collect();
    recent_played.sort_by_key(|p| std::cmp::Reverse(p.summary.started_at));
    let mut recent = Vec::new();
    let mut shown: Vec<i64> = Vec::new();
    for p in &recent_played {
        match p.link.team_id {
            Some(id) => {
                if shown.contains(&id) {
                    continue;
                }
                shown.push(id);
                let lately: Vec<&Played> = recent_played
                    .iter()
                    .copied()
                    .filter(|q| q.link.team_id == Some(id))
                    .collect();
                if let Some(t) = teams.iter().find(|t| t.id == id) {
                    recent.push(saved_card(t, &lately, now, tz).0);
                }
            }
            None => {
                let card = unsaved_card(p, now, tz);
                if card.members.iter().any(Option::is_some) {
                    recent.push(card);
                }
            }
        }
    }

    let banner = recent_played
        .iter()
        .find(|p| p.link.team_id.is_none() && !p.link.dismissed)
        .and_then(|p| {
            let state = BattleState::from_events(p.events);
            let doubles = p.summary.format == Some(Format::Doubles);
            let (team, slots) = unsaved_members(&state, doubles);
            if team.is_empty() {
                return None;
            }
            let against = p
                .summary
                .opponent
                .as_deref()
                .map(|o| format!(" against {o}"))
                .unwrap_or_default();
            Some(UnsavedBanner {
                battle: p.summary.id,
                text: format!(
                    "Duelnote put it together from your battle{against} {}: {} of {} seen, moves and items as they showed.",
                    match day(p.summary.started_at, now, tz).as_str() {
                        d @ ("today" | "yesterday") => d.to_string(),
                        d => format!("on {d}"),
                    },
                    team.len(),
                    slots.len()
                ),
                members: slots,
            })
        });

    TeamsData {
        saved: saved.into_iter().map(|(c, _)| c).collect(),
        recent,
        banner,
    }
}

/// The saved team that best fits a list of species on your side, if any fits.
pub fn best_team_for_species(
    teams: &[StoredTeam],
    species: &[String],
    doubles: Option<bool>,
) -> Option<i64> {
    if species.is_empty() {
        return None;
    }
    // The format is preferred, not required: a team saved without one still matches.
    teams
        .iter()
        .filter_map(|t| {
            let team = parse_team(&t.paste).ok()?;
            let same_format = doubles == Some(t.doubles);
            duelnote_battle::team::fit(&team, species).map(|n| (n, same_format, t.favourite, t.id))
        })
        .max()
        .map(|(.., id)| id)
}

/// The saved team that best fits a battle's own side, if any fits.
pub fn best_team(teams: &[StoredTeam], state: &BattleState) -> Option<i64> {
    let doubles = state.format.map(|f| f == Format::Doubles);
    // Prefer matching all known (non-pending) species seen or previewed on your
    // side; if preview included extra members that don't match, fall back to
    // the ones actually sent out.
    let all_known: Vec<String> = state
        .own
        .team
        .iter()
        .filter(|m| !m.pending && (m.seen || m.previewed))
        .map(|m| display(&m.name))
        .collect();
    if let Some(id) = best_team_for_species(teams, &all_known, doubles) {
        return Some(id);
    }
    let seen: Vec<String> = state
        .own
        .team
        .iter()
        .filter(|m| !m.pending && m.seen)
        .map(|m| display(&m.name))
        .collect();
    best_team_for_species(teams, &seen, doubles)
}

#[cfg(test)]
mod tests {
    use super::{Played, best_team, teams_data};
    use duelnote_battle::{
        event::{Event, EventKind},
        message::parse,
        state::BattleState,
        storage::{BattleTeam, Store},
    };
    use jiff::{Timestamp, tz::TimeZone};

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

    fn battle() -> Vec<Event> {
        vec![
            ev(0, "Rin sent out Incineroar!"),
            ev(0, "Go! Garchomp!"),
            ev(1, "Garchomp used Earthquake!"),
            ev(1, "You defeated Rin!"),
        ]
    }

    #[test]
    fn saved_recent_and_the_unsaved_banner() {
        let now: Timestamp = "2026-12-10T23:00:00Z".parse().unwrap();
        let ms = now.as_millisecond() - 3_600_000;
        let mut store = Store::in_memory().unwrap();
        let rain = store
            .save_team("Rain", true, "Pelipper\n- Hurricane", ms - 86_400_000 * 12)
            .unwrap();
        let sand = store
            .save_team(
                "Sand",
                false,
                "Garchomp\n- Earthquake\n\nTyranitar\n- Rock Slide",
                ms,
            )
            .unwrap();
        store.set_favourite(rain, true).unwrap();
        let first = store.save(ms, "test", &battle()).unwrap();
        let second = store.save(ms + 1000, "test", &battle()).unwrap();
        store.set_battle_team(first, Some(sand)).unwrap();

        let teams = store.teams().unwrap();
        let summaries: Vec<_> = [first, second]
            .iter()
            .map(|&id| store.summary(id).unwrap().unwrap())
            .collect();
        let events = battle();
        let links = store.battle_teams().unwrap();
        let played: Vec<Played> = summaries
            .iter()
            .zip(&links)
            .map(|(s, l)| Played {
                summary: s,
                events: &events,
                link: BattleTeam { ..*l },
            })
            .collect();
        let data = teams_data(&teams, &played, now, &TimeZone::UTC);

        assert_eq!(data.saved[0].name, "Rain", "favourites come first");
        assert_eq!(data.saved[1].wins, 1);
        assert_eq!(data.saved[1].when, "Used today");
        assert_eq!(data.saved[0].when, "Not played yet");
        assert_eq!(data.recent.len(), 2);
        assert_eq!(data.recent[0].name, "Not saved");
        assert_eq!(data.recent[0].members[0].as_deref(), Some("Garchomp"));
        assert_eq!(data.recent[1].name, "Sand");
        let banner = data.banner.unwrap();
        assert_eq!(banner.battle, second);
        assert!(banner.text.contains("against Rin today"), "{}", banner.text);

        let state = BattleState::from_events(&events);
        assert_eq!(best_team(&teams, &state), Some(sand));
    }

    #[test]
    fn bringing_four_of_six_matches_saved_doubles_team() {
        let mut store = Store::in_memory().unwrap();
        let paste = "\
Greninja @ Life Orb
- Surf

Garchomp @ Choice Scarf
- Earthquake

Slowbro @ Slowbronite
- Scald

Incineroar @ Sitrus Berry
- Flare Blitz

Maushold @ Wide Lens
- Population Bomb

Charizard @ Charizardite Y
- Heat Wave
";
        let id = store.save_team("Doubles Main", true, paste, 1).unwrap();
        let teams = store.teams().unwrap();
        let events = [
            ev(0, "Go! Maushold and Incineroar the Festive!"),
            ev(2, "Go! Slowbro!"),
            ev(4, "Go! Garchomp!"),
        ];
        let state = BattleState::from_events(&events);
        assert_eq!(best_team(&teams, &state), Some(id));
    }
}
