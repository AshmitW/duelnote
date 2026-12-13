//! Steps through a stored battle turn by turn, for the replay viewer.

use std::ops::Range;

use crate::{
    event::{Event, EventKind, Side},
    message::Message,
    names::normalize,
    state::BattleState,
};

/// Readings held on fewer than this share of their frames are marked for the
/// user to check. Long two-line messages often sit near 0.5 and are still
/// right, so this stays low.
pub const CHECK_BELOW: f32 = 0.5;
/// Sentinel confidence set when the user explicitly confirms or edits a
/// reading in Review. OCR confidences stay in `0.0..=1.0`, so anything at or
/// above this value is treated as resolved even if its wording is `Unknown`.
pub const CONFIRMED: f32 = 2.0;

/// Which events the user should check: messages the grammar didn't
/// recognise, ones barely held on screen, and an opponent's name that differs
/// from the one read first (names in other scripts are the usual misreads).
pub fn checks(events: &[Event]) -> Vec<bool> {
    let mut trainer: Option<String> = None;
    events
        .iter()
        .map(|e| {
            let EventKind::Message(m) = &e.kind else {
                return false;
            };
            let named = match m {
                Message::SentOut {
                    side: Side::Opponent,
                    trainer: Some(t),
                    ..
                } => Some(t),
                Message::MegaReacting { mon, trainer, .. } if mon.side == Side::Opponent => {
                    Some(trainer)
                }
                Message::Won { opponent } | Message::Lost { opponent } => Some(opponent),
                _ => None,
            };
            let renamed = named.is_some_and(|name| {
                let name = normalize(name);
                match &trainer {
                    Some(first) => *first != name,
                    None => {
                        trainer = Some(name);
                        false
                    }
                }
            });
            if e.confidence >= CONFIRMED {
                return false;
            }
            renamed || matches!(m, Message::Unknown(_)) || e.confidence < CHECK_BELOW
        })
        .collect()
}

/// One step of a replay: a turn's events and the board once they are done.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub turn: u16,
    /// Where this turn's events sit in the battle's log.
    pub events: Range<usize>,
    /// The state before the turn, for "what it looked like when they chose".
    pub before: BattleState,
    pub after: BattleState,
}

/// Splits a battle into steps. Turn 0 holds the preview and the leads.
pub fn steps(events: &[Event]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut state = BattleState::default();
    let mut start = 0;
    let mut before = state.clone();
    let mut turn = 0;
    for (i, e) in events.iter().enumerate() {
        if e.kind == EventKind::TurnStarted && i > start {
            steps.push(Step {
                turn,
                events: start..i,
                before: std::mem::replace(&mut before, state.clone()),
                after: state.clone(),
            });
            start = i;
        }
        turn = e.turn;
        state.apply(e);
    }
    if start < events.len() {
        steps.push(Step {
            turn,
            events: start..events.len(),
            before,
            after: state,
        });
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::parse;

    fn ev(turn: u16, kind: EventKind) -> Event {
        Event {
            turn,
            time_ms: 0,
            side: None,
            kind,
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        }
    }

    #[test]
    fn one_step_per_turn() {
        let events = vec![
            ev(0, EventKind::Message(parse("Go! Latias!"))),
            ev(1, EventKind::TurnStarted),
            ev(1, EventKind::Message(parse("Latias used Calm Mind!"))),
            ev(2, EventKind::TurnStarted),
            ev(2, EventKind::Message(parse("Latias fainted!"))),
        ];
        let s = steps(&events);
        assert_eq!(s.iter().map(|s| s.turn).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(s[1].events, 1..3);
        let latias = |state: &BattleState| state.own.team[0].clone();
        assert!(latias(&s[1].after).moves.contains(&"Calm Mind".to_string()));
        assert!(!latias(&s[2].before).fainted && latias(&s[2].after).fainted);
        assert!(s.iter().map(|s| s.events.len()).sum::<usize>() == events.len());
    }

    #[test]
    fn unsure_unknown_and_renamed_readings_need_checking() {
        let mut unsure = ev(1, EventKind::Message(parse("Latias used Calm Mind!")));
        unsure.confidence = 0.4;
        let events = vec![
            ev(0, EventKind::Message(parse("みなと sent out Tatsugiri!"))),
            ev(1, EventKind::TurnStarted),
            ev(1, EventKind::Message(parse("Latias used Calm Mind!"))),
            unsure,
            ev(1, EventKind::Message(parse("zq"))),
            ev(2, EventKind::Message(parse("You lost to みなui3!"))),
        ];
        assert_eq!(checks(&events), [false, false, false, true, true, true]);
    }

    #[test]
    fn confirmed_unknown_and_renamed_events_clear_checks() {
        let mut unknown = ev(1, EventKind::Message(parse("Some future game message!")));
        let mut renamed = ev(1, EventKind::Message(parse("You defeated SomeoneElse!")));
        let mut events = vec![
            ev(0, EventKind::Message(parse("Noel sent out Tatsugiri!"))),
            unknown.clone(),
            renamed.clone(),
        ];
        assert_eq!(checks(&events), [false, true, true]);

        unknown.confidence = CONFIRMED;
        renamed.confidence = CONFIRMED;
        events[1] = unknown;
        events[2] = renamed;
        assert_eq!(checks(&events), [false, false, false]);
    }
}
