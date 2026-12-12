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
    rules::{self, CheckResult, RuleData},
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
    /// Your own team read off Team Preview (and Show Summary) before battle.
    OwnPreview {
        members: Vec<crate::team::TeamMember>,
    },
    /// One HUD box as read.
    Hud {
        side: Side,
        name: String,
        hp: String,
        confidence: f32,
        #[serde(default)]
        slot: Option<u8>,
    },
    /// A message that has finished showing.
    Message { text: String, confidence: f32 },
    /// A health box's picture says which species the shown name is.
    Identified {
        side: Side,
        name: String,
        species: String,
    },
    /// Lines read off the game's own battle log during a battle, used to
    /// resolve unclear readings and fill gaps for `turn`.
    BattleLog { turn: u16, lines: Vec<String> },
}

#[derive(Default)]
pub struct Tracker {
    events: Vec<Event>,
    state: BattleState,
    active: bool,
    /// True once at least one battle message, HUD box or turn has been seen
    /// since `start`. Returning to team preview before this stays in the same
    /// battle rather than splitting it.
    battle_started: bool,
    format: Option<Format>,
    /// The players were seen choosing since the last turn began, and when that
    /// choosing phase first appeared. Messages whose timestamp is earlier than
    /// `choosing_since` started during the previous turn and never open a new one.
    choosing: bool,
    choosing_since: Option<Duration>,
    /// The last reading of each HUD box, to tell when it has settled.
    hud: HashMap<(Side, String), String>,
    rules: RuleData,
    finished: Vec<Vec<Event>>,
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_rules(&mut self, rules: RuleData) {
        self.rules = rules;
    }

    pub fn rules(&self) -> &RuleData {
        &self.rules
    }

    /// True once the battle has left team preview and recorded battle activity.
    pub fn battle_started(&self) -> bool {
        self.battle_started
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
        if !self.battle_started {
            // Only team preview was seen (e.g. disconnected before leads):
            // drop the empty preview stub instead of saving a 0-turn battle.
            self.active = false;
            self.events.clear();
            self.state = BattleState::default();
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
                    if self.active && self.state.format.is_none() {
                        self.state.format = format;
                    }
                }
                match phase {
                    Phase::Choosing => {
                        self.choosing = true;
                        self.choosing_since.get_or_insert(time);
                    }
                    Phase::Results if self.active && self.battle_started => {
                        let outcome = self.state.outcome;
                        out.push(self.push(time, None, EventKind::Ended { outcome }, None, 1.));
                        self.close();
                    }
                    Phase::Results if self.active => {
                        self.active = false;
                        self.events.clear();
                        self.state = BattleState::default();
                    }
                    _ => {}
                }
            }
            Observation::Preview { format, opponents } => {
                if self.active && !self.battle_started {
                    // Returned to team preview from stats/summary pages: keep
                    // the same battle and merge any newly-recognised slots.
                    // If the format changed or multiple slots disagree, the old
                    // preview was cancelled before battle started: drop it and
                    // start fresh instead of mixing two opponents' teams.
                    if let Some(EventKind::Preview {
                        format: prev_fmt,
                        opponents: prev_opp,
                    }) = self.events.first_mut().map(|e| &mut e.kind)
                        && same_preview(*prev_fmt, prev_opp, format, &opponents)
                    {
                        *prev_fmt = format;
                        for (i, slot) in opponents.into_iter().enumerate() {
                            if let Some(name) = slot {
                                if i < prev_opp.len() {
                                    prev_opp[i] = Some(name);
                                } else {
                                    prev_opp.push(Some(name));
                                }
                            }
                        }
                        self.state = BattleState::from_events(&self.events);
                        if let Some(ev) = self.events.first().cloned() {
                            out.push(ev);
                        }
                        return out;
                    }
                }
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
                ..
            } => {
                if let Some(event) = self.hud(time, side, name, hp, confidence) {
                    self.battle_started = true;
                    out.push(event);
                }
            }
            Observation::OwnPreview { members } => {
                if !members.is_empty() && self.active {
                    if let Some(ev) = self
                        .events
                        .iter_mut()
                        .find(|e| matches!(e.kind, EventKind::OwnPreview { .. }))
                    {
                        ev.kind = EventKind::OwnPreview { members };
                        let cloned = ev.clone();
                        self.state = BattleState::from_events(&self.events);
                        out.push(cloned);
                    } else {
                        out.push(self.push(
                            time,
                            Some(Side::Own),
                            EventKind::OwnPreview { members },
                            None,
                            1.,
                        ));
                    }
                }
            }
            Observation::Identified {
                side,
                name,
                species,
            } => {
                if self.active {
                    self.battle_started = true;
                    out.push(self.push(
                        time,
                        Some(side),
                        EventKind::Identified { mon: name, species },
                        None,
                        1.,
                    ));
                }
            }
            Observation::BattleLog { turn, lines } => {
                if self.active && self.battle_started && turn <= self.state.turn {
                    out.extend(self.apply_battle_log(time, turn, lines));
                }
            }
            Observation::Message { text, confidence } => {
                let raw_parsed = message::parse(&text);
                let hud_noise = rules::looks_like_hud_noise(&text);
                // Unrecognised short readings ("N WAW" off the edge of a bar)
                // are scenery, not messages: one would start a turn of its own.
                let letters = text.chars().filter(|c| c.is_alphabetic()).count();
                if matches!(raw_parsed, Message::Unknown(_))
                    && !hud_noise
                    && (text.split_whitespace().count() < 3 || letters < 8)
                {
                    return out;
                }
                let (parsed, effective_conf, rule_broken) =
                    match rules::check_message(&self.rules, &self.state, &text) {
                        CheckResult::Valid(m) => (m, confidence, false),
                        CheckResult::Unclear(_) => {
                            // Never drop a reading and never use a rule-breaking
                            // reading as-is: keep it as unclear for checking.
                            let broken = !matches!(raw_parsed, Message::Unknown(_)) || hud_noise;
                            (
                                Message::Unknown(text.clone()),
                                if broken {
                                    confidence.min(0.35)
                                } else {
                                    confidence
                                },
                                broken,
                            )
                        }
                    };
                if !self.active {
                    // Footage that starts mid-battle: begin on the first valid
                    // battle message (ignoring NPC/lobby dialogue and menu popups).
                    if matches!(
                        parsed,
                        Message::Unknown(_) | Message::MenuNotice(_) | Message::ChoiceLocked { .. }
                    ) {
                        return out;
                    }
                    self.start(self.format);
                }
                self.battle_started = true;
                // A message that first appeared before Choosing started belongs
                // to the previous turn; end-of-turn lines, menu notices and
                // rule-broken readings can never open a new turn.
                let after_choosing = self.choosing_since.is_none_or(|t| time >= t);
                let opens_turn = rules::can_open_turn(&parsed) && !rule_broken;
                if self.choosing && after_choosing && opens_turn {
                    self.choosing = false;
                    self.choosing_since = None;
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
                    effective_conf,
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

    /// Resolves unclear lines and fills missing messages in `turn` from the
    /// game's own battle log.
    fn apply_battle_log(&mut self, time: Duration, turn: u16, lines: Vec<String>) -> Vec<Event> {
        let mut added = Vec::new();
        let mut changed = false;
        for line in lines {
            let CheckResult::Valid(msg) = rules::check_message(&self.rules, &self.state, &line)
            else {
                continue;
            };
            if matches!(
                msg,
                Message::Unknown(_) | Message::MenuNotice(_) | Message::ChoiceLocked { .. }
            ) {
                continue;
            }
            // Locate events belonging to `turn`.
            let indices: Vec<usize> = self
                .events
                .iter()
                .enumerate()
                .filter(|(_, e)| e.turn == turn)
                .map(|(i, _)| i)
                .collect();
            // Already recorded? Upgrade confidence if it was marked unclear.
            if let Some(&idx) = indices.iter().find(|&&i| {
                let e = &self.events[i];
                matches!(&e.kind, EventKind::Message(m) if *m == msg)
                    || e.raw
                        .as_deref()
                        .is_some_and(|r| names::similarity(r, &line) >= 0.85)
            }) {
                let e = &mut self.events[idx];
                if e.confidence < crate::replay::CHECK_BELOW
                    || matches!(e.kind, EventKind::Message(Message::Unknown(_)))
                {
                    e.kind = EventKind::Message(msg.clone());
                    e.side = side_of(&msg);
                    e.raw = Some(line);
                    e.confidence = 1.0;
                    changed = true;
                }
                continue;
            }
            // Unclear event in the same turn that matches closely: replace it.
            if let Some(&idx) = indices.iter().find(|&&i| {
                let e = &self.events[i];
                (e.confidence < crate::replay::CHECK_BELOW
                    || matches!(e.kind, EventKind::Message(Message::Unknown(_))))
                    && e.raw
                        .as_deref()
                        .is_some_and(|r| names::similarity(r, &line) >= 0.45)
            }) {
                let e = &mut self.events[idx];
                e.kind = EventKind::Message(msg.clone());
                e.side = side_of(&msg);
                e.raw = Some(line);
                e.confidence = 1.0;
                changed = true;
                continue;
            }
            // Missing message (gap in that turn): insert at the end of `turn`.
            let insert_at = indices.last().map(|&i| i + 1).unwrap_or(self.events.len());
            let event = Event {
                turn,
                time_ms: time.as_millis() as u64,
                side: side_of(&msg),
                kind: EventKind::Message(msg),
                raw: Some(line),
                confidence: 1.0,
                hp_before: None,
                hp_after: None,
            };
            self.events.insert(insert_at, event.clone());
            added.push(event);
            changed = true;
        }
        if changed {
            self.state = BattleState::from_events(&self.events);
        }
        added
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
        let name = rules::resolve_hud_name(&self.state, side, &name)?;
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
        self.choosing_since = None;
        self.battle_started = false;
        self.active = true;
    }

    fn close(&mut self) {
        self.active = false;
        self.battle_started = false;
        self.choosing = false;
        self.choosing_since = None;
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

/// True when a second team-preview reading looks like a return to the same
/// battle's preview (e.g. after checking Show Summary) rather than a new match
/// after backing out or disconnecting before leads.
fn same_preview(
    prev_fmt: Format,
    prev_opp: &[Option<String>],
    next_fmt: Format,
    next_opp: &[Option<String>],
) -> bool {
    if prev_fmt != next_fmt {
        return false;
    }
    let mismatches = prev_opp
        .iter()
        .zip(next_opp)
        .filter(|(a, b)| match (a, b) {
            (Some(x), Some(y)) => !names::same_mon(x, y),
            _ => false,
        })
        .count();
    mismatches <= 1
}

/// The side a message is about, when it names one.
fn side_of(message: &Message) -> Option<Side> {
    match message {
        Message::Won { .. } | Message::Lost { .. } => Some(Side::Own),
        other => other.side(),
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
            slot: None,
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
        assert!(
            t.observe(s(0), msg("Welcome to Casual Battles!"))
                .is_empty()
        );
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

    #[test]
    fn returning_to_preview_does_not_split_the_battle() {
        let mut t = Tracker::new();
        t.observe(
            s(10),
            Observation::Preview {
                format: Format::Doubles,
                opponents: vec![Some("farigiraf".into()), None],
            },
        );
        // Player opened Show Summary and came back to team preview.
        t.observe(
            s(30),
            Observation::Preview {
                format: Format::Doubles,
                opponents: vec![Some("farigiraf".into()), Some("rillaboom".into())],
            },
        );
        assert!(t.take_finished().is_empty(), "must not close battle 1");
        t.observe(s(40), msg("Sim sent out Farigiraf and Rillaboom!"));
        t.observe(s(45), msg("You lost to Sim!"));
        let finished = t.take_finished();
        assert_eq!(finished.len(), 1);
        let state = BattleState::from_events(&finished[0]);
        assert_eq!(state.format, Some(Format::Doubles));
        assert_eq!(state.opponent.team.len(), 2);
    }

    #[test]
    fn late_end_of_turn_and_menu_messages_do_not_create_false_turns() {
        let mut t = Tracker::new();
        t.observe(
            s(0),
            Observation::Preview {
                format: Format::Doubles,
                opponents: vec![Some("farigiraf".into()), Some("rillaboom".into())],
            },
        );
        t.observe(s(10), msg("Sim sent out Farigiraf and Rillaboom!"));
        t.observe(s(12), msg("Go! Maushold and Incineroar the Festive!"));
        t.observe(s(15), screen(Phase::Choosing));
        // Turn 1
        t.observe(s(20), msg("The opposing Rillaboom used Fake Out!"));
        // Choosing for Turn 2 starts at 30s, but end-of-turn HP restore from 28s arrives late.
        t.observe(s(30), screen(Phase::Choosing));
        let late = t.observe(s(28), msg("Maushold had its HP restored."));
        assert!(late.iter().all(|e| e.kind != EventKind::TurnStarted));
        assert_eq!(t.state().turn, 1);
        // Choice Scarf menu notice during Turn 2 choosing must not start Turn 2.
        let lock = t.observe(
            s(32),
            msg("The Choice Scarf only allows the use of Earthquake!"),
        );
        assert!(lock.iter().all(|e| e.kind != EventKind::TurnStarted));
        assert_eq!(t.state().turn, 1);
        // Real Turn 2 opener.
        let turn2 = t.observe(s(35), msg("Sim withdrew Rillaboom!"));
        assert_eq!(turn2[0].kind, EventKind::TurnStarted);
        assert_eq!(t.state().turn, 2);
    }

    #[test]
    fn battle_log_resolves_unclear_lines_and_fills_gaps() {
        let mut t = Tracker::new();
        t.observe(
            s(0),
            Observation::Preview {
                format: Format::Singles,
                opponents: vec![Some("farigiraf".into())],
            },
        );
        t.observe(s(5), msg("Sim sent out Farigiraf!"));
        t.observe(s(6), msg("Go! Slowbro!"));
        t.observe(s(10), screen(Phase::Choosing));
        t.observe(
            s(12),
            Observation::Message {
                text: "Slowbro used Scld!".into(),
                confidence: 0.3,
            },
        );
        // User opens the game's Battle Log for Turn 1.
        t.observe(
            s(20),
            Observation::BattleLog {
                turn: 1,
                lines: vec![
                    "Slowbro used Scald!".into(),
                    "The opposing Farigiraf was burned!".into(),
                ],
            },
        );
        let slowbro = t.state().mon(Side::Own, "Slowbro").unwrap();
        assert!(slowbro.moves.contains(&"Scald".to_string()));
        let farigiraf = t.state().mon(Side::Opponent, "Farigiraf").unwrap();
        assert_eq!(farigiraf.status, Some(crate::message::Status::Burn));
    }

    #[test]
    fn different_preview_after_cancelled_preview_drops_stub_and_starts_fresh() {
        let mut t = Tracker::new();
        // Match 1 preview, then player cancels/disconnects before leads.
        t.observe(
            s(0),
            Observation::Preview {
                format: Format::Doubles,
                opponents: vec![
                    Some("farigiraf".into()),
                    Some("grapploct".into()),
                    Some("kingambit".into()),
                    Some("rillaboom".into()),
                ],
            },
        );
        // Match 2 preview with a different opponent team (slot 3 still unrecognised).
        t.observe(
            s(40),
            Observation::Preview {
                format: Format::Doubles,
                opponents: vec![
                    Some("garchomp".into()),
                    Some("incineroar".into()),
                    Some("charizard".into()),
                    None,
                ],
            },
        );
        // Cancelled match 1 must not be emitted as a finished 0-turn battle.
        assert!(t.take_finished().is_empty());
        // Match 2 must not inherit slot 3 ("rillaboom") from match 1.
        let opp_names: Vec<&str> = t
            .state()
            .opponent
            .team
            .iter()
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(opp_names, vec!["garchomp", "incineroar", "charizard"]);
    }
}
