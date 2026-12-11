//! Turns what the screen reader sees into battle events.
//!
//! The tracker knows nothing about images: the caller passes in plain
//! observations (screen changes, HUD boxes, finished messages, preview icons)
//! and gets back the events they add to the current battle's log.

use std::{collections::HashMap, time::Duration};

use crate::{
    event::{Event, EventKind, Format, Hp, Outcome, Side},
    message::{self, Message},
    names,
    state::BattleState,
};

/// Which part of a battle the screen is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Phase {
    Preview,
    /// The players are picking moves: the battle menu, move menu or
    /// target panel. A switch screen alone is not counted, since it also
    /// shows when a fainted battler is replaced mid-turn.
    Choosing,
    Results,
    Other,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Observation {
    Screen {
        phase: Phase,
        format: Option<Format>,
    },
    /// Team preview, once its icons have been matched.
    Preview {
        format: Format,
        opponents: Vec<Option<String>>,
    },
    /// One HUD box as read.
    Hud {
        side: Side,
        name: String,
        hp: String,
        confidence: f32,
    },
    /// A message that has finished showing.
    Message { text: String, confidence: f32 },
    /// A health box's picture says which species the shown name is.
    Identified {
        side: Side,
        name: String,
        species: String,
    },
}

#[derive(Default)]
pub struct Tracker {
    events: Vec<Event>,
    state: BattleState,
    active: bool,
    format: Option<Format>,
    /// The players were seen choosing since the last message.
    choosing: bool,
    /// The last reading of each HUD box, to tell when it has settled.
    hud: HashMap<(Side, String), String>,
    finished: Vec<Vec<Event>>,
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// The current battle's events so far.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn state(&self) -> &BattleState {
        &self.state
    }

    /// Battles that have ended since the last call, oldest first.
    pub fn take_finished(&mut self) -> Vec<Vec<Event>> {
        std::mem::take(&mut self.finished)
    }

    /// Ends the current battle, at the end of the footage or session.
    pub fn finish(&mut self, time: Duration) -> Vec<Event> {
        if !self.active {
            return Vec::new();
        }
        let event = self.event(time, None, EventKind::Ended { outcome: None }, None, 1.);
        self.close();
        vec![event]
    }

    pub fn observe(&mut self, time: Duration, observation: Observation) -> Vec<Event> {
        let mut out = Vec::new();
        match observation {
            Observation::Screen { phase, format } => {
                if format.is_some() {
                    self.format = format;
                }
                match phase {
                    Phase::Choosing => self.choosing = true,
                    Phase::Results if self.active => {
                        let outcome = self.state.outcome;
                        out.push(self.push(time, None, EventKind::Ended { outcome }, None, 1.));
                        self.close();
                    }
                    _ => {}
                }
            }
            Observation::Preview { format, opponents } => {
                out.extend(self.finish(time));
                self.start(Some(format));
                out.push(self.push(
                    time,
                    None,
                    EventKind::Preview { format, opponents },
                    None,
                    1.,
                ));
            }
            Observation::Hud {
                side,
                name,
                hp,
                confidence,
            } => {
                if let Some(event) = self.hud(time, side, name, hp, confidence) {
                    out.push(event);
                }
            }
            Observation::Identified {
                side,
                name,
                species,
            } => {
                if self.active {
                    out.push(self.push(
                        time,
                        Some(side),
                        EventKind::Identified { mon: name, species },
                        None,
                        1.,
                    ));
                }
            }
            Observation::Message { text, confidence } => {
                let parsed = message::parse(&text);
                // Unrecognised short readings ("N WAW" off the edge of a bar)
                // are scenery, not messages: one would start a turn of its own.
                let letters = text.chars().filter(|c| c.is_alphabetic()).count();
                if matches!(parsed, Message::Unknown(_))
                    && (text.split_whitespace().count() < 3 || letters < 8)
                {
                    return out;
                }
                if !self.active {
                    // Footage that starts mid-battle: begin on the first message.
                    if matches!(parsed, Message::Unknown(_)) {
                        return out;
                    }
                    self.start(self.format);
                }
                if self.choosing {
                    self.choosing = false;
                    self.state.turn += 1;
                    out.push(self.push(time, None, EventKind::TurnStarted, None, 1.));
                }
                let side = side_of(&parsed);
                let ends = matches!(parsed, Message::Won { .. } | Message::Lost { .. });
                out.push(self.push(
                    time,
                    side,
                    EventKind::Message(parsed),
                    Some(text),
                    confidence,
                ));
                if ends {
                    let outcome = self.state.outcome;
                    out.push(self.push(time, None, EventKind::Ended { outcome }, None, 1.));
                    self.close();
                }
            }
        }
        out
    }

    fn hud(
        &mut self,
        time: Duration,
        side: Side,
        name: String,
        text: String,
        confidence: f32,
    ) -> Option<Event> {
        if !self.active {
            return None;
        }
        let key = (side, names::normalize(&name));
        let settled = self.hud.get(&key) == Some(&text);
        self.hud.insert(key, text.clone());
        if !settled {
            return None;
        }
        let known = self.state.mon(side, &name);
        let known_max = known.and_then(|m| match m.hp {
            Some(Hp::Exact { max, .. }) => Some(max),
            _ => None,
        });
        let hp = Hp::parse(&text, known_max)?;
        // A box only ever shows its own side's kind of reading.
        if matches!(
            (side, hp),
            (Side::Own, Hp::Percent(_)) | (Side::Opponent, Hp::Exact { .. })
        ) {
            return None;
        }
        let before = known.and_then(|m| m.hp);
        if before == Some(hp) {
            return None;
        }
        let mut event = self.event(
            time,
            Some(side),
            EventKind::Hp { mon: name, hp },
            Some(text),
            confidence,
        );
        event.hp_before = before;
        event.hp_after = Some(hp);
        self.state.apply(&event);
        self.events.push(event.clone());
        Some(event)
    }

    fn start(&mut self, format: Option<Format>) {
        self.events.clear();
        self.state = BattleState {
            format,
            ..BattleState::default()
        };
        self.hud.clear();
        self.choosing = false;
        self.active = true;
    }

    fn close(&mut self) {
        self.active = false;
        self.finished.push(std::mem::take(&mut self.events));
    }

    fn event(
        &self,
        time: Duration,
        side: Option<Side>,
        kind: EventKind,
        raw: Option<String>,
        confidence: f32,
    ) -> Event {
        Event {
            turn: self.state.turn,
            time_ms: time.as_millis() as u64,
            side,
            kind,
            raw,
            confidence,
            hp_before: None,
            hp_after: None,
        }
    }

    fn push(
        &mut self,
        time: Duration,
        side: Option<Side>,
        kind: EventKind,
        raw: Option<String>,
        confidence: f32,
    ) -> Event {
        let event = self.event(time, side, kind, raw, confidence);
        self.state.apply(&event);
        self.events.push(event.clone());
        event
    }
}

/// The side a message is about, when it names one.
fn side_of(message: &Message) -> Option<Side> {
    use Message::*;
    match message {
        SentOut { side, .. }
        | Withdrew { side, .. }
        | Tailwind { side }
        | TailwindEnded { side }
        | Screen { side, .. }
        | ScreenEnded { side, .. } => Some(*side),
        UsedMove { mon, .. }
        | Fainted { mon }
        | StatChange { mon, .. }
        | MegaReacting { mon, .. }
        | MegaEvolved { mon, .. }
        | Recoil { mon }
        | Flinched { mon }
        | Protected { mon }
        | LostHp { mon }
        | EnergyDrained { mon }
        | StatusInflicted { mon, .. }
        | TrickRoom { mon }
        | ItemUsed { mon, .. } => Some(mon.side),
        Effective { target, .. } | CriticalHit { target } => target.as_ref().map(|m| m.side),
        Won { .. } | Lost { .. } => Some(Side::Own),
        HitTimes { .. }
        | WeatherStarted(_)
        | TerrainStarted(_)
        | WeatherEnded
        | TerrainEnded
        | TrickRoomEnded
        | AutoChosen
        | Unknown(_) => None,
    }
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Outcome::Won => "won",
            Outcome::Lost => "lost",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn msg(text: &str) -> Observation {
        Observation::Message {
            text: text.into(),
            confidence: 1.,
        }
    }

    fn hud(side: Side, name: &str, hp: &str) -> Observation {
        Observation::Hud {
            side,
            name: name.into(),
            hp: hp.into(),
            confidence: 1.,
        }
    }

    fn screen(phase: Phase) -> Observation {
        Observation::Screen {
            phase,
            format: None,
        }
    }

    #[test]
    fn a_stray_reading_while_choosing_does_not_start_a_turn() {
        let mut t = Tracker::new();
        t.observe(
            s(0),
            Observation::Preview {
                format: Format::Singles,
                opponents: vec![Some("aggron".into())],
            },
        );
        t.observe(s(1), msg("Teo sent out Aggron!"));
        t.observe(s(2), screen(Phase::Choosing));
        assert!(t.observe(s(3), msg("N WAW")).is_empty());
        t.observe(s(4), screen(Phase::Choosing));
        let e = t.observe(s(5), msg("The opposing Aggron used Iron Head!"));
        assert_eq!(e[0].kind, EventKind::TurnStarted);
        assert_eq!(e[0].turn, 1);
    }

    #[test]
    fn turns_hp_and_the_end() {
        let mut t = Tracker::new();
        t.observe(
            s(0),
            Observation::Preview {
                format: Format::Singles,
                opponents: vec![Some("aggron".into())],
            },
        );
        t.observe(s(1), msg("Teo sent out Aggron!"));
        t.observe(s(2), msg("Go! Latias!"));
        // One reading is not enough; two the same are.
        assert!(
            t.observe(s(3), hud(Side::Own, "Latias", "187/187"))
                .is_empty()
        );
        let e = t.observe(s(3), hud(Side::Own, "Latias", "187/187"));
        assert_eq!(
            e[0].hp_after,
            Some(Hp::Exact {
                current: 187,
                max: 187
            })
        );
        // The same HP again adds nothing.
        assert!(
            t.observe(s(4), hud(Side::Own, "Latias", "187/187"))
                .is_empty()
        );
        t.observe(s(5), screen(Phase::Choosing));
        let e = t.observe(s(6), msg("Latias used Calm Mind!"));
        assert_eq!(e[0].kind, EventKind::TurnStarted);
        assert_eq!((e[1].turn, e[1].side), (1, Some(Side::Own)));
        // A misread slash, rescued by the known maximum.
        t.observe(s(7), hud(Side::Own, "Latias", "1387187"));
        let e = t.observe(s(7), hud(Side::Own, "Latias", "1387187"));
        assert_eq!(
            e[0].hp_before,
            Some(Hp::Exact {
                current: 187,
                max: 187
            })
        );
        assert_eq!(
            e[0].hp_after,
            Some(Hp::Exact {
                current: 138,
                max: 187
            })
        );
        t.observe(s(8), screen(Phase::Choosing));
        let e = t.observe(s(9), msg("You defeated Teo!"));
        assert_eq!(
            e.last().unwrap().kind,
            EventKind::Ended {
                outcome: Some(Outcome::Won)
            }
        );
        let battles = t.take_finished();
        assert_eq!(battles.len(), 1);
        assert_eq!(
            battles[0]
                .iter()
                .filter(|e| e.kind == EventKind::TurnStarted)
                .count(),
            2
        );
        assert!(t.events().is_empty());
    }

    #[test]
    fn footage_from_mid_battle() {
        let mut t = Tracker::new();
        assert!(t.observe(s(0), msg("Tidying up complete!")).is_empty());
        t.observe(
            s(1),
            Observation::Screen {
                phase: Phase::Choosing,
                format: Some(Format::Doubles),
            },
        );
        let e = t.observe(s(2), msg("The opposing Raichu used Fake Out!"));
        assert_eq!(e.len(), 1, "no turn counted before the battle was joined");
        assert_eq!(t.state().format, Some(Format::Doubles));
        let end = t.finish(s(3));
        assert_eq!(end[0].kind, EventKind::Ended { outcome: None });
    }
}
