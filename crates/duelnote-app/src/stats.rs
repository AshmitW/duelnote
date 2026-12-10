//! Personal stats from stored battles: records by team, by lead and
//! against their battlers, and which of theirs do the most damage.

use std::collections::HashMap;

use duelnote_battle::{
    event::{Event, EventKind, Format, Hp, Outcome, Side},
    message::Message,
    names::display,
    state::BattleState,
    storage::BattleSummary,
};
use duelnote_ui::model::{DamageRow, RecordRow, StatsData, StatsFilter};

/// Rows shown per list.
const ROWS: usize = 5;

/// A stored battle with what the stats need from it.
pub struct Played<'a> {
    pub summary: &'a BattleSummary,
    pub events: &'a [Event],
    /// The saved team it was played with, by name.
    pub team: Option<&'a str>,
}

fn keep(p: &Played, filter: &StatsFilter, regulation: Option<&str>) -> bool {
    let s = p.summary;
    filter
        .doubles
        .is_none_or(|d| (s.format == Some(Format::Doubles)) == d)
        && filter
            .mode
            .as_deref()
            .is_none_or(|m| s.mode.as_deref() == Some(m))
        // Battles saved before the regulation was recorded count as current.
        && (!filter.current_regulation
            || regulation.is_none_or(|r| s.regulation.as_deref().is_none_or(|b| b == r)))
}

#[derive(Default)]
struct Tally {
    wins: u32,
    losses: u32,
}

impl Tally {
    fn add(&mut self, outcome: Option<Outcome>) {
        match outcome {
            Some(Outcome::Won) => self.wins += 1,
            Some(Outcome::Lost) => self.losses += 1,
            _ => {}
        }
    }
}

/// Most battles first, then the better record.
fn rows(tallies: HashMap<String, Tally>) -> Vec<RecordRow> {
    let mut rows: Vec<RecordRow> = tallies
        .into_iter()
        .map(|(name, t)| RecordRow {
            name,
            wins: t.wins,
            losses: t.losses,
        })
        .filter(|r| r.wins + r.losses > 0)
        .collect();
    rows.sort_by(|a, b| {
        (b.wins + b.losses)
            .cmp(&(a.wins + a.losses))
            .then(b.wins.cmp(&a.wins))
            .then(a.name.cmp(&b.name))
    });
    rows.truncate(ROWS);
    rows
}

/// Your first battlers sent out.
fn your_lead(events: &[Event]) -> Option<String> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::Message(Message::SentOut {
            side: Side::Own,
            mons,
            ..
        }) => Some(
            mons.iter()
                .map(|m| display(m))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        _ => None,
    })
}

fn fraction(hp: Hp) -> f32 {
    hp.fraction().clamp(0., 1.)
}

/// Health your side lost, credited to their battler whose move came just
/// before it in the same turn.
fn damage_by_attacker(events: &[Event]) -> HashMap<String, f32> {
    let mut taken: HashMap<String, f32> = HashMap::new();
    let mut attacker: Option<String> = None;
    for e in events {
        match &e.kind {
            EventKind::TurnStarted => attacker = None,
            EventKind::Message(Message::UsedMove { mon, .. }) => {
                attacker = (mon.side == Side::Opponent).then(|| display(&mon.name));
            }
            EventKind::Hp { .. } if e.side == Some(Side::Own) => {
                if let (Some(who), Some(before), Some(after)) = (&attacker, e.hp_before, e.hp_after)
                {
                    let lost = fraction(before) - fraction(after);
                    if lost > 0. {
                        *taken.entry(who.clone()).or_default() += lost;
                    }
                }
            }
            _ => {}
        }
    }
    taken
}

pub fn stats(played: &[Played], filter: &StatsFilter, regulation: Option<&str>) -> StatsData {
    let kept: Vec<&Played> = played
        .iter()
        .filter(|p| keep(p, filter, regulation))
        .collect();
    let mut data = StatsData {
        regulation: regulation.map(|r| format!("Reg {r}")),
        ..StatsData::default()
    };
    let mut by_team: HashMap<String, Tally> = HashMap::new();
    let mut by_lead: HashMap<String, Tally> = HashMap::new();
    let mut against: HashMap<String, Tally> = HashMap::new();
    let mut damage: HashMap<String, (f32, u32)> = HashMap::new();
    let mut turns = 0u32;
    for p in &kept {
        let outcome = p.summary.outcome;
        let mut overall = Tally::default();
        overall.add(outcome);
        data.wins += overall.wins;
        data.losses += overall.losses;
        data.battles += 1;
        turns += u32::from(p.summary.turns);
        by_team
            .entry(p.team.unwrap_or("Not saved").to_string())
            .or_default()
            .add(outcome);
        if let Some(lead) = your_lead(p.events) {
            by_lead.entry(lead).or_default().add(outcome);
        }
        let state = BattleState::from_events(p.events);
        let seen: Vec<String> = state
            .opponent
            .team
            .iter()
            .filter(|m| m.seen)
            .map(|m| display(&m.name))
            .collect();
        for name in &seen {
            against.entry(name.clone()).or_default().add(outcome);
        }
        let taken = damage_by_attacker(p.events);
        for name in &seen {
            let d = damage.entry(name.clone()).or_default();
            d.0 += taken.get(name).copied().unwrap_or(0.);
            d.1 += 1;
        }
    }
    data.average_turns = if data.battles > 0 {
        turns as f32 / data.battles as f32
    } else {
        0.
    };
    // The newest battles come first.
    let results: Vec<Option<Outcome>> = kept
        .iter()
        .map(|p| p.summary.outcome)
        .filter(|o| matches!(o, Some(Outcome::Won | Outcome::Lost)))
        .collect();
    if let Some(first) = results.first() {
        let run = results.iter().take_while(|o| *o == first).count();
        let letter = if *first == Some(Outcome::Won) {
            "W"
        } else {
            "L"
        };
        data.streak = format!("{letter}{run}");
    }
    data.by_team = rows(by_team);
    data.most_played = data
        .by_team
        .first()
        .filter(|r| r.name != "Not saved")
        .map(|r| r.name.clone());
    data.by_lead = rows(by_lead);
    data.against = rows(against);
    let mut most: Vec<DamageRow> = damage
        .into_iter()
        .filter(|(_, (total, n))| *n > 0 && *total > 0.)
        .map(|(name, (total, n))| DamageRow {
            name,
            per_battle: total / n as f32,
            battles: n,
        })
        .collect();
    most.sort_by(|a, b| b.per_battle.total_cmp(&a.per_battle));
    most.truncate(ROWS);
    data.most_damaging = most;
    data
}

#[cfg(test)]
mod tests {
    use super::{Played, stats};
    use duelnote_battle::{
        event::{Event, EventKind, Hp, Side},
        message::parse,
        storage::Store,
    };
    use duelnote_ui::model::StatsFilter;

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

    fn hit(turn: u16, mon: &str, before: u8, after: u8) -> Event {
        Event {
            turn,
            time_ms: 0,
            side: Some(Side::Own),
            kind: EventKind::Hp {
                mon: mon.into(),
                hp: Hp::Percent(after),
            },
            raw: None,
            confidence: 1.,
            hp_before: Some(Hp::Percent(before)),
            hp_after: Some(Hp::Percent(after)),
        }
    }

    #[test]
    fn records_and_damage_from_stored_battles() {
        let mut store = Store::in_memory().unwrap();
        let lost = [
            ev(0, "Rin sent out Dragapult!"),
            ev(0, "Go! Garchomp!"),
            ev(1, "The opposing Dragapult used Dragon Darts!"),
            hit(1, "Garchomp", 100, 20),
            ev(1, "You lost to Rin!"),
        ];
        let won = [
            ev(0, "Noel sent out Dragapult!"),
            ev(0, "Go! Garchomp!"),
            ev(1, "You defeated Noel!"),
        ];
        let a = store.save(1, "test", &lost).unwrap();
        let b = store.save(2, "test", &won).unwrap();
        store
            .set_battle_meta(a, Some("casual"), Some("M-C"))
            .unwrap();
        store
            .set_battle_meta(b, Some("ranked"), Some("M-C"))
            .unwrap();
        let summaries = store.list().unwrap();
        let events: Vec<Vec<Event>> = summaries
            .iter()
            .map(|s| store.events(s.id).unwrap())
            .collect();
        let played: Vec<Played> = summaries
            .iter()
            .zip(&events)
            .map(|(s, e)| Played {
                summary: s,
                events: e,
                team: Some("Sand"),
            })
            .collect();
        let all = stats(&played, &StatsFilter::default(), Some("M-C"));
        assert_eq!((all.wins, all.losses, all.battles), (1, 1, 2));
        assert_eq!(all.streak, "W1", "the newest battle was a win");
        assert_eq!(all.by_team[0].name, "Sand");
        assert_eq!(all.by_lead[0].name, "Garchomp");
        assert_eq!(
            (all.against[0].name.as_str(), all.against[0].wins),
            ("Dragapult", 1)
        );
        let d = &all.most_damaging[0];
        assert_eq!((d.name.as_str(), d.battles), ("Dragapult", 2));
        assert!(
            (d.per_battle - 0.4).abs() < 0.01,
            "80% over two battles: {}",
            d.per_battle
        );

        let casual = StatsFilter {
            mode: Some("casual".into()),
            ..StatsFilter::default()
        };
        assert_eq!(stats(&played, &casual, Some("M-C")).battles, 1);
    }
}
