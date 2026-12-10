//! Steps through a stored battle turn by turn, for the replay viewer.

use std::ops::Range;

use crate::{
    event::{Event, EventKind},
    state::BattleState,
};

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
}
