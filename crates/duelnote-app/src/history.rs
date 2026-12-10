//! Opponent history: the last time you met a trainer, from stored battles.

use duelnote_battle::{
    event::{Event, EventKind, Format, Outcome, Side},
    message::Message,
    names::{display, normalize},
    state::BattleState,
    storage::BattleSummary,
};
use duelnote_ui::model::LastTimeData;
use jiff::{Timestamp, tz::TimeZone};

use crate::teams::day;

/// How many of their battlers' sets are listed.
const SETS_SHOWN: usize = 3;

/// The first battlers each side sent out.
fn leads(events: &[Event], side: Side) -> Vec<String> {
    events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Message(Message::SentOut { side: s, mons, .. }) if *s == side => {
                Some(mons.iter().map(|m| display(m)).collect())
            }
            _ => None,
        })
        .unwrap_or_default()
}

/// The last battle against `trainer`, and the record against them.
/// `battles` is every stored battle with its events, newest first.
pub fn last_time(
    trainer: &str,
    battles: &[(BattleSummary, Vec<Event>)],
    now: Timestamp,
    tz: &TimeZone,
) -> Option<LastTimeData> {
    let key = normalize(trainer);
    let met: Vec<&(BattleSummary, Vec<Event>)> = battles
        .iter()
        .filter(|(s, _)| s.opponent.as_deref().is_some_and(|o| normalize(o) == key))
        .collect();
    let (last, events) = met.first()?;
    let won = |s: &BattleSummary| s.outcome == Some(Outcome::Won);
    let wins = met.iter().filter(|(s, _)| won(s)).count();
    let losses = met
        .iter()
        .filter(|(s, _)| s.outcome == Some(Outcome::Lost))
        .count();
    let format = match last.format {
        Some(Format::Doubles) => ", doubles",
        Some(Format::Singles) => ", singles",
        None => "",
    };
    let ago = match day(last.started_at, now, tz).as_str() {
        d @ ("today" | "yesterday") => d.to_string(),
        d => format!("on {d}"),
    };
    let mut when = format!("{}{format}", capital(&ago));
    if met.len() > 1 {
        when.push_str(&format!(". Met {} times, {wins}–{losses}", met.len()));
    }
    let result = match last.outcome {
        Some(Outcome::Won) => format!("Win in {} turns", last.turns),
        Some(Outcome::Lost) => format!("Loss in {} turns", last.turns),
        _ => format!("Unfinished after {} turns", last.turns),
    };
    let state = BattleState::from_events(events);
    let their_leads = leads(events, Side::Opponent);
    let brought: Vec<String> = state
        .opponent
        .team
        .iter()
        .filter(|m| m.seen)
        .map(|m| display(&m.name))
        .filter(|n| !their_leads.contains(n))
        .collect();
    let mut rows = Vec::new();
    if !their_leads.is_empty() {
        rows.push(("They led with".to_string(), their_leads.join(", ")));
    }
    if !brought.is_empty() {
        rows.push(("They brought".to_string(), brought.join(", ")));
    }
    let your_leads = leads(events, Side::Own);
    if !your_leads.is_empty() {
        rows.push(("You led with".to_string(), your_leads.join(", ")));
    }
    // The sets they showed: moves used and items seen.
    for m in state
        .opponent
        .team
        .iter()
        .filter(|m| m.seen && (!m.moves.is_empty() || m.item.is_some()))
        .take(SETS_SHOWN)
    {
        let mut seen = m.moves.clone();
        if let Some(item) = &m.item {
            seen.push(item.clone());
        }
        rows.push((display(&m.name), seen.join(", ")));
    }
    Some(LastTimeData {
        opponent: last.opponent.clone().unwrap_or_else(|| trainer.to_string()),
        when,
        won: won(last),
        result,
        rows,
    })
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::last_time;
    use duelnote_battle::{
        event::{Event, EventKind},
        message::parse,
        storage::Store,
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

    #[test]
    fn the_last_battle_against_a_trainer() {
        let now: Timestamp = "2026-12-10T23:00:00Z".parse().unwrap();
        let ms = now.as_millisecond() - 3 * 86_400_000;
        let mut store = Store::in_memory().unwrap();
        let first = [
            ev(0, "Rin sent out Incineroar!"),
            ev(0, "Go! Garchomp!"),
            ev(1, "The opposing Incineroar used Fake Out!"),
            ev(
                1,
                "The opposing Incineroar restored a little HP using its Sitrus Berry!",
            ),
            ev(2, "Rin withdrew Incineroar!"),
            ev(2, "Rin sent out Dragapult!"),
            ev(2, "You lost to Rin!"),
        ];
        store.save(ms - 1000, "test", &first).unwrap();
        let second = [
            ev(0, "Rin sent out Raichu!"),
            ev(0, "Go! Latias!"),
            ev(1, "You defeated Rin!"),
        ];
        store.save(ms, "test", &second).unwrap();
        store
            .save(
                ms,
                "test",
                &[ev(0, "Noel sent out Raichu!"), ev(1, "You defeated Noel!")],
            )
            .unwrap();
        let battles: Vec<_> = store
            .list()
            .unwrap()
            .into_iter()
            .map(|s| {
                let events = store.events(s.id).unwrap();
                (s, events)
            })
            .collect();
        let last = last_time("rin", &battles, now, &TimeZone::UTC).unwrap();
        assert_eq!(last.opponent, "Rin");
        assert!(last.when.contains("Met 2 times, 1–1"), "{}", last.when);
        assert!(last.won && last.result == "Win in 1 turns");
        assert_eq!(last.rows[0], ("They led with".into(), "Raichu".into()));
        assert!(last_time("Kaito", &battles, now, &TimeZone::UTC).is_none());
    }
}
