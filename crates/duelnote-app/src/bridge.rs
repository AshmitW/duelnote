//! Turns the core's results into the UI's plain data.

use std::path::PathBuf;

use duelnote_battle::{
    event::{Event, EventKind, Format, Hp, Outcome, Side},
    export::{html_replay, showdown_log, summary as export_summary},
    message::{Message, Status, Terrain, Weather},
    names::{self, display as display_name},
    replay::{checks, steps},
    state::{BattleState, MonState, SideState, lasts},
    storage::BattleSummary,
    team::TeamMember,
};
use duelnote_calc::Calculator;
use duelnote_infer::{
    Evidence, SetBook,
    panel::{Panel, evidence, panel},
    predict,
};
use duelnote_pipeline::PreviewSlot;
use duelnote_ui::model::{
    AskData, BattleResult, BattlerData, BenchData, BetterMove, CalcMoment, HealthData,
    HistoryEntry, KnownData, LineSide, LiveData, LiveLine, LivePanel, LiveSpeedData, LiveTurn,
    OptionData, PracticeTurn, PreviewData, PreviewSlotData, RevealedMoveData, ReviewData,
    ReviewLine, ReviewTurn, SideData, SnapshotRow, SpeedRow, TagTone, TargetData, ThreatData,
};
use jiff::{Timestamp, tz::TimeZone};

pub fn live_panel(panel: &Panel) -> LivePanel {
    LivePanel {
        name: display_name(&panel.name),
        options: panel
            .options
            .iter()
            .map(|o| OptionData {
                name: o.name.clone(),
                targets: o
                    .targets
                    .iter()
                    .map(|t| TargetData {
                        target: display_name(&t.target),
                        low: t.low,
                        high: t.high,
                        health: t.health,
                        knocks_out: t.ko_chance >= 1.,
                        if_mega: t.if_mega,
                    })
                    .collect(),
                verdict: o.verdict.clone(),
                idle: o.idle,
                best: o.best,
            })
            .collect(),
        threats: panel
            .threats
            .iter()
            .map(|t| ThreatData {
                name: t.name.clone(),
                attacker: display_name(&t.attacker),
                seen: t.seen,
                chance: t.chance,
                low: t.low,
                high: t.high,
            })
            .collect(),
    }
}

/// One stored battle as a history row. `now` and `tz` decide "Today".
pub fn history_entry(
    summary: &BattleSummary,
    events: &[Event],
    now: Timestamp,
    tz: &TimeZone,
) -> HistoryEntry {
    let state = BattleState::from_events(events);
    let started = Timestamp::from_millisecond(summary.started_at)
        .unwrap_or(now)
        .to_zoned_datetime(tz.clone());
    let today = now.to_zoned_datetime(tz.clone()).date();
    let age_days = (today - started.date()).get_days().max(0) as u32;
    let day = match age_days {
        0 => "Today".to_string(),
        1 => "Yesterday".to_string(),
        _ if started.year() == today.year() => started.strftime("%a %-d %b").to_string(),
        _ => started.strftime("%-d %b %Y").to_string(),
    };
    let you = state.own.trainer.clone().unwrap_or_else(|| "You".into());
    HistoryEntry {
        id: summary.id,
        result: result(summary.outcome),
        doubles: summary.format == Some(Format::Doubles),
        turns: summary.turns,
        time: started.strftime("%H:%M").to_string(),
        day,
        age_days,
        yours: brought(&state.own),
        opponent: summary
            .opponent
            .clone()
            .unwrap_or_else(|| "Unknown opponent".into()),
        theirs: brought(&state.opponent),
        note: None,
        to_check: checks(events).iter().filter(|c| **c).count() as u32,
        showdown_log: showdown_log(events, &you),
        summary: export_summary(events),
        html_replay: html_replay(events, &you),
        file_name: file_name(
            &started.strftime("%Y-%m-%d").to_string(),
            summary.opponent.as_deref(),
        ),
    }
}

/// A stored battle for the review screen. `crop` finds the picture kept for
/// an event, by its index in the log.
pub fn review_data(
    summary: &BattleSummary,
    events: &[Event],
    crop: impl Fn(usize) -> Option<PathBuf>,
    can_undo: bool,
    moments: &[Option<CalcMoment>],
    better: &[Option<BetterMove>],
) -> ReviewData {
    let steps = steps(events);
    let checks = checks(events);
    let end = BattleState::from_events(events);
    let curve = |side: Side| -> Vec<f32> {
        // Battlers not seen yet count as full, so the curve only falls.
        // On your side, leave out unbrought preview-only members once leads appear.
        let own_brought = side == Side::Own && end.own.team.iter().any(|m| m.seen);
        let size = end
            .side(side)
            .team
            .iter()
            .filter(|m| !own_brought || m.seen)
            .count()
            .max(1);
        steps
            .iter()
            .map(|s| {
                let team: Vec<&MonState> = s
                    .after
                    .side(side)
                    .team
                    .iter()
                    .filter(|m| !own_brought || m.seen)
                    .collect();
                let unseen = size.saturating_sub(team.len()) as f32;
                (team.into_iter().map(health).sum::<f32>() + unseen) / size as f32
            })
            .collect()
    };
    let turns = steps
        .iter()
        .enumerate()
        .map(|(n, s)| ReviewTurn {
            calc: moments.get(n).cloned().flatten(),
            better: better.get(n).cloned().flatten(),
            turn: s.turn,
            lines: s
                .events
                .clone()
                .filter_map(|i| {
                    let e = &events[i];
                    let EventKind::Message(m) = &e.kind else {
                        return None;
                    };
                    Some(ReviewLine {
                        index: i,
                        side: line_side(e.side.or_else(|| m.side())),
                        actor: line_actor(m, &s.after),
                        text: e.raw.clone().unwrap_or_else(|| format!("{m:?}")),
                        check: checks[i],
                        crop: crop(i),
                    })
                })
                .collect(),
            yours: own_rows(&s.after.own),
            theirs: rows(&s.after.opponent),
        })
        .collect();
    ReviewData {
        id: summary.id,
        result: result(summary.outcome),
        doubles: summary.format == Some(Format::Doubles),
        opponent: summary
            .opponent
            .clone()
            .unwrap_or_else(|| "Unknown opponent".into()),
        your_curve: curve(Side::Own),
        their_curve: curve(Side::Opponent),
        turns,
        can_undo,
    }
}

/// The battle so far, for the live screen. `book` adds likely items and
/// moves for the battler they have out.
#[cfg(test)]
pub fn live_data(
    events: &[Event],
    panels: Vec<Option<LivePanel>>,
    book: Option<&SetBook>,
) -> LiveData {
    live_data_with(events, panels, book, None)
}

/// Like `live_data`, plus your matched team so extender-aware field pills know
/// whether your own weather/terrain/screen setter holds an extender item.
pub fn live_data_with(
    events: &[Event],
    panels: Vec<Option<LivePanel>>,
    book: Option<&SetBook>,
    own_team: Option<&[TeamMember]>,
) -> LiveData {
    let steps = steps(events);
    let checks = checks(events);
    let now = BattleState::from_events(events);
    let before = steps.last().map(|s| &s.before);
    let side_data = |side: Side| {
        let s = now.side(side);
        let old = before.map(|b| b.side(side));
        let active: Vec<BattlerData> = s
            .active
            .iter()
            .flatten()
            .map(|&i| battler(&s.team[i], old, s, side == Side::Opponent))
            .collect();
        let on_field: Vec<usize> = s.active.iter().flatten().copied().collect();
        let bench = s
            .team
            .iter()
            .enumerate()
            .filter(|(i, m)| !on_field.contains(i) && (side == Side::Opponent || m.seen))
            .map(|(_, m)| BenchData {
                name: Some(display_name(m.mega.as_deref().unwrap_or(&m.name))),
                percent: (!m.fainted).then(|| (health(m) * 100.).round() as u8),
                fainted: m.fainted,
            })
            .collect();
        SideData {
            trainer: s.trainer.clone(),
            active,
            bench,
        }
    };
    let log = steps
        .iter()
        .map(|s| LiveTurn {
            turn: s.turn,
            lines: s
                .events
                .clone()
                .filter_map(|i| {
                    let e = &events[i];
                    let EventKind::Message(m) = &e.kind else {
                        return None;
                    };
                    Some(LiveLine {
                        side: line_side(e.side.or_else(|| m.side())),
                        actor: line_actor(m, &s.after),
                        text: e.raw.clone().unwrap_or_else(|| format!("{m:?}")),
                        check: checks[i],
                    })
                })
                .collect(),
        })
        .filter(|t| !t.lines.is_empty())
        .collect();
    let your_moves_by_slot: Vec<Vec<String>> = now
        .own
        .active
        .iter()
        .flatten()
        .map(|&i| now.own.team[i].moves.clone())
        .collect();
    let known_all = known_all(&now, book);
    LiveData {
        doubles: now.format == Some(Format::Doubles),
        turn: now.turn,
        you: side_data(Side::Own),
        them: side_data(Side::Opponent),
        field: field_tags(&now, own_team, book),
        log,
        known: known_all.first().cloned(),
        known_all,
        panel: panels.first().cloned().flatten(),
        panels,
        chosen: 0,
        speed_cue: None,
        speed_order: Vec::new(),
        your_moves: your_moves_by_slot.first().cloned().unwrap_or_default(),
        your_moves_by_slot,
        result: now.ended.then(|| result(now.outcome)),
        ambiguous_teams: Vec::new(),
    }
}

pub fn live_speed_rows(entries: &[duelnote_infer::speed::LiveSpeedEntry]) -> Vec<LiveSpeedData> {
    entries
        .iter()
        .map(|e| LiveSpeedData {
            yours: e.yours,
            name: e.name.clone(),
            low: e.low,
            high: e.high,
            tags: e.tags.clone(),
            maybe_scarf: e.maybe_scarf,
        })
        .collect()
}

fn line_side(side: Option<Side>) -> LineSide {
    match side {
        Some(Side::Own) => LineSide::You,
        Some(Side::Opponent) => LineSide::Them,
        None => LineSide::Neither,
    }
}

/// The species acting on a log line, resolving nicknames and Mega forms from
/// the battle state. Returns `None` for pending nicknames whose species isn't
/// known yet.
fn line_actor(m: &Message, state: &BattleState) -> Option<String> {
    let (side, raw) = m.actor()?;
    let team = &state.side(side).team;
    if let Some(mon) = team.iter().find(|t| {
        t.nickname
            .as_deref()
            .is_some_and(|n| names::same_mon(raw, n))
            || names::same_mon(raw, &t.name)
            || t.mega.as_deref().is_some_and(|mg| names::same_mon(raw, mg))
    }) {
        if mon.pending {
            return None;
        }
        return Some(display_name(mon.mega.as_deref().unwrap_or(&mon.name)));
    }
    Some(display_name(raw))
}

fn battler(
    m: &MonState,
    before: Option<&SideState>,
    side: &SideState,
    theirs: bool,
) -> BattlerData {
    let figure = match (m.fainted, m.hp) {
        (true, Some(Hp::Exact { max, .. })) => HealthData::Exact { current: 0, max },
        (true, _) => HealthData::Percent(0),
        (_, Some(Hp::Exact { current, max })) => HealthData::Exact { current, max },
        (_, Some(Hp::Percent(p))) => HealthData::Percent(p),
        (_, None) => HealthData::Unknown,
    };
    let previous = before
        .and_then(|b| b.team.iter().find(|o| o.name == m.name))
        .map(health)
        .filter(|&p| p > health(m));
    let mut tags = Vec::new();
    if let Some(item) = &m.item {
        tags.push((item.clone(), TagTone::Fact));
    }
    if let Some(ty) = &m.override_type {
        tags.push((format!("{ty} type"), TagTone::Fact));
    }
    if let Some(status) = m.status {
        tags.push((status_label(status).into(), TagTone::Down));
    }
    for (stat, &stage) in &m.stages {
        if stage != 0 {
            let tone = if stage < 0 {
                TagTone::Down
            } else {
                TagTone::Fact
            };
            let sign = if stage < 0 { "−" } else { "+" };
            tags.push((format!("{stat} {sign}{}", stage.unsigned_abs()), tone));
        }
    }
    let (shown, ask) = if m.pending {
        // Their preview species not seen yet, those that could know every
        // move it has used first.
        let mut open: Vec<&MonState> = side
            .team
            .iter()
            .filter(|o| o.previewed && !o.seen && o.nickname.is_none())
            .collect();
        open.sort_by_key(|o| {
            !m.moves
                .iter()
                .all(|mv| duelnote_battle::names::could_know(&o.name, mv))
        });
        let choices = open
            .iter()
            .map(|o| (o.name.clone(), display_name(&o.name)))
            .collect();
        (
            Some("Nickname, species not known yet".to_string()),
            Some(AskData {
                theirs,
                shown: m.name.clone(),
                choices,
            }),
        )
    } else {
        (m.nickname.as_ref().map(|n| format!("Shown as {n}")), None)
    };
    let revealed_moves: Vec<RevealedMoveData> = if !m.move_turns.is_empty() {
        m.move_turns
            .iter()
            .take(4)
            .map(|(name, turn)| RevealedMoveData {
                name: name.clone(),
                turn: *turn,
            })
            .collect()
    } else {
        m.moves
            .iter()
            .take(4)
            .map(|name| RevealedMoveData {
                name: name.clone(),
                turn: 0,
            })
            .collect()
    };
    BattlerData {
        name: display_name(m.mega.as_deref().unwrap_or(&m.name)),
        health: figure,
        previous,
        tags,
        shown,
        ask,
        revealed_moves,
    }
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Poison => "Poisoned",
        Status::BadPoison => "Badly poisoned",
        Status::Burn => "Burned",
        Status::Paralysis => "Paralysed",
        Status::Sleep => "Asleep",
        Status::Freeze => "Frozen",
        Status::Confusion => "Confused",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExtenderState {
    Normal,
    Extended,
    MaybeExtended,
}

fn extender_state(
    state: &BattleState,
    setter: Option<&(Side, String)>,
    extender_item: &str,
    own_team: Option<&[TeamMember]>,
    book: Option<&SetBook>,
) -> ExtenderState {
    let norm_ext = names::normalize(extender_item);
    let has_ext = |item: Option<&str>| item.is_some_and(|i| names::normalize(i) == norm_ext);
    let Some((side, name)) = setter else {
        return ExtenderState::Normal;
    };
    match side {
        Side::Own => {
            let state_item = state.mon(Side::Own, name).and_then(|m| m.item.as_deref());
            let team_item = own_team.and_then(|t| {
                t.iter()
                    .find(|m| names::same_mon(&m.species, name))
                    .and_then(|m| m.item.as_deref())
            });
            if has_ext(state_item) || has_ext(team_item) {
                ExtenderState::Extended
            } else {
                ExtenderState::Normal
            }
        }
        Side::Opponent => {
            let mon = state.mon(Side::Opponent, name);
            if let Some(revealed) = mon.and_then(|m| m.item.as_deref()) {
                return if names::normalize(revealed) == norm_ext {
                    ExtenderState::Extended
                } else {
                    ExtenderState::Normal
                };
            }
            if mon.is_some_and(|m| m.mega.is_some()) {
                return ExtenderState::Normal;
            }
            let plausible = match book {
                Some(b) => {
                    let sets = b.candidates(name);
                    sets.is_empty()
                        || sets.iter().any(|s| {
                            s.item
                                .as_deref()
                                .is_some_and(|i| names::normalize(i) == norm_ext)
                        })
                }
                None => true,
            };
            if plausible {
                ExtenderState::MaybeExtended
            } else {
                ExtenderState::Normal
            }
        }
    }
}

fn field_tags(
    state: &BattleState,
    own_team: Option<&[TeamMember]>,
    book: Option<&SetBook>,
) -> Vec<String> {
    let with_turns = |name: &str, since: u16, lasts: (u16, u16), ext: ExtenderState| {
        let used = state.turn.saturating_sub(since.max(1));
        if lasts.0 == lasts.1 || used >= lasts.0 {
            let left = state.turns_left(since, lasts);
            return format!(
                "{name}, {left} {}",
                if left == 1 { "turn" } else { "turns" }
            );
        }
        match ext {
            ExtenderState::Normal => {
                let left = lasts.0.saturating_sub(used);
                format!(
                    "{name}, {left} {}",
                    if left == 1 { "turn" } else { "turns" }
                )
            }
            ExtenderState::Extended => {
                let left = lasts.1.saturating_sub(used);
                format!(
                    "{name}, {left} {}",
                    if left == 1 { "turn" } else { "turns" }
                )
            }
            ExtenderState::MaybeExtended => {
                let lo = lasts.0.saturating_sub(used);
                let hi = lasts.1.saturating_sub(used);
                format!("{name}, {lo} (or {hi}) turns")
            }
        }
    };
    let mut tags = Vec::new();
    if let Some(w) = state.field.weather {
        let (name, ext_item) = match w {
            Weather::Rain => ("Rain", "Damp Rock"),
            Weather::Sun => ("Harsh sunlight", "Heat Rock"),
            Weather::Sand => ("Sandstorm", "Smooth Rock"),
            Weather::Snow => ("Snow", "Icy Rock"),
        };
        let ext = extender_state(
            state,
            state.field.weather_setter.as_ref(),
            ext_item,
            own_team,
            book,
        );
        tags.push(with_turns(
            name,
            state.field.weather_since,
            lasts::WEATHER,
            ext,
        ));
    }
    if let Some(t) = state.field.terrain {
        let name = match t {
            Terrain::Electric => "Electric Terrain",
            Terrain::Grassy => "Grassy Terrain",
            Terrain::Misty => "Misty Terrain",
            Terrain::Psychic => "Psychic Terrain",
        };
        let ext = extender_state(
            state,
            state.field.terrain_setter.as_ref(),
            "Terrain Extender",
            own_team,
            book,
        );
        tags.push(with_turns(
            name,
            state.field.terrain_since,
            lasts::TERRAIN,
            ext,
        ));
    }
    if state.field.trick_room {
        tags.push(with_turns(
            "Trick Room",
            state.field.trick_room_since,
            lasts::TRICK_ROOM,
            ExtenderState::Normal,
        ));
    }
    for (side_enum, side, whose) in [
        (Side::Own, &state.own, "Your"),
        (Side::Opponent, &state.opponent, "Their"),
    ] {
        if side.tailwind {
            tags.push(with_turns(
                &format!("{whose} Tailwind"),
                side.tailwind_since,
                lasts::TAILWIND,
                ExtenderState::Normal,
            ));
        }
        for (screen, since) in &side.screens {
            let screen_ext = match side_enum {
                Side::Own => {
                    let has_clay = own_team.is_some_and(|t| {
                        t.iter().any(|m| {
                            m.item
                                .as_deref()
                                .is_some_and(|i| names::normalize(i) == "lightclay")
                        })
                    });
                    if has_clay {
                        ExtenderState::Extended
                    } else {
                        ExtenderState::Normal
                    }
                }
                Side::Opponent => {
                    let active_clay =
                        side.active
                            .iter()
                            .flatten()
                            .map(|&i| &side.team[i])
                            .any(|m| {
                                m.item
                                    .as_deref()
                                    .is_some_and(|i| names::normalize(i) == "lightclay")
                            });
                    if active_clay {
                        ExtenderState::Extended
                    } else {
                        ExtenderState::MaybeExtended
                    }
                }
            };
            tags.push(with_turns(
                &format!("{whose} {}", screen.name()),
                *since,
                lasts::SCREEN,
                screen_ext,
            ));
        }
    }
    tags
}

/// How many likely items or moves to list for their battler.
const KNOWN_LIKELY: usize = 3;

fn known_for_mon(state: &BattleState, m: &MonState, book: Option<&SetBook>) -> Option<KnownData> {
    let mut lines: Vec<(String, Option<u8>)> =
        m.moves.iter().map(|mv| (mv.clone(), None)).collect();
    if let Some(item) = &m.item {
        lines.push((item.clone(), None));
    }
    let prediction =
        book.and_then(|b| predict(b.candidates(&m.name), &evidence(state, m), None).ok());
    if let Some(p) = prediction {
        let pct = |x: f64| (x * 100.).round().clamp(1., 99.) as u8;
        if m.item.is_none() {
            lines.extend(
                p.items()
                    .into_iter()
                    .take(KNOWN_LIKELY)
                    .map(|(name, chance)| (name, Some(pct(chance)))),
            );
        }
        lines.extend(
            p.moves()
                .into_iter()
                .filter(|(mv, _)| !m.moves.iter().any(|s| s.eq_ignore_ascii_case(mv)))
                .take(KNOWN_LIKELY)
                .map(|(name, chance)| (name, Some(pct(chance)))),
        );
    }
    (!lines.is_empty()).then(|| KnownData {
        name: display_name(m.mega.as_deref().unwrap_or(&m.name)),
        lines,
    })
}

fn known_all(state: &BattleState, book: Option<&SetBook>) -> Vec<KnownData> {
    let them = &state.opponent;
    them.active
        .iter()
        .flatten()
        .map(|&i| &them.team[i])
        .filter(|m| !m.fainted)
        .filter_map(|m| known_for_mon(state, m, book))
        .collect()
}

/// Each turn where you used a move, as it stood before the turn, with the
/// options you had then.
pub fn practice_turns(
    events: &[Event],
    team: &[TeamMember],
    book: &SetBook,
    calc: &Calculator,
) -> Vec<PracticeTurn> {
    steps(events)
        .iter()
        .filter_map(|step| {
            let (mon, used) = step.events.clone().find_map(|i| match &events[i].kind {
                EventKind::Message(Message::UsedMove { mon, name }) if mon.side == Side::Own => {
                    Some((mon.name.clone(), name.clone()))
                }
                _ => None,
            })?;
            let own = &step.before.own;
            let slot = own
                .active
                .iter()
                .position(|a| a.is_some_and(|i| names::same_mon(&mon, &own.team[i].name)))?;
            let p = panel(&step.before, team, book, calc, slot).ok()?;
            if p.options.is_empty() {
                return None;
            }
            let options = live_panel(&p).options;
            let used = options
                .iter()
                .find(|o| names::similarity(&o.name, &used) >= 0.85)
                .map_or(used, |o| o.name.clone());
            Some(PracticeTurn {
                turn: step.before.turn.max(1),
                choosing: display_name(&mon),
                yours: rows(&step.before.own),
                theirs: rows(&step.before.opponent),
                options,
                used,
            })
        })
        .collect()
}

/// A knock-out at least this likely counts as one a move "would have" made.
const LIKELY_KO: f32 = 0.5;
/// The move used counts as missing it below this chance.
const UNLIKELY_KO: f32 = 0.25;

/// For each replay step, a move of yours that would have done better than
/// the one used: one likely to knock out a target the used move wouldn't, or
/// Protect on a turn your battler fainted.
pub fn better_moves(
    events: &[Event],
    team: &[TeamMember],
    book: &SetBook,
    calc: &Calculator,
) -> Vec<Option<BetterMove>> {
    steps(events)
        .iter()
        .map(|step| {
            let used = step.events.clone().find_map(|i| match &events[i].kind {
                EventKind::Message(Message::UsedMove { mon, name }) if mon.side == Side::Own => {
                    Some((mon.name.clone(), name.clone()))
                }
                _ => None,
            })?;
            let own = &step.before.own;
            let slot = own
                .active
                .iter()
                .position(|a| a.is_some_and(|i| names::same_mon(&used.0, &own.team[i].name)))?;
            let p = panel(&step.before, team, book, calc, slot).ok()?;
            let chosen = p
                .options
                .iter()
                .find(|o| names::similarity(&o.name, &used.1) >= 0.85)?;
            let best_ko = |o: &duelnote_infer::panel::MoveOption| {
                o.targets
                    .iter()
                    .max_by(|a, b| a.ko_chance.total_cmp(&b.ko_chance))
                    .cloned()
            };
            let chosen_ko = best_ko(chosen).map_or(0., |t| t.ko_chance);
            let alternative = p
                .options
                .iter()
                .filter(|o| o.name != chosen.name)
                .filter_map(|o| best_ko(o).map(|t| (o, t)))
                .max_by(|a, b| a.1.ko_chance.total_cmp(&b.1.ko_chance));
            if let Some((o, t)) = alternative
                && t.ko_chance >= LIKELY_KO
                && chosen_ko < UNLIKELY_KO
            {
                return Some(BetterMove {
                    used: chosen.name.clone(),
                    better: o.name.clone(),
                    why: format!(
                        "{} would have knocked out {} {:.0}% of the time.",
                        o.name,
                        display_name(&t.target),
                        t.ko_chance * 100.
                    ),
                });
            }
            // Fainted on a turn it could have protected itself.
            let fainted = step.events.clone().any(|i| {
                matches!(&events[i].kind, EventKind::Message(Message::Fainted { mon })
                    if mon.side == Side::Own && names::same_mon(&mon.name, &used.0))
            });
            let protect = p.options.iter().find(|o| {
                ["Protect", "Detect"]
                    .iter()
                    .any(|m| names::similarity(&o.name, m) >= 0.85)
            })?;
            (fainted && protect.name != chosen.name).then(|| BetterMove {
                used: chosen.name.clone(),
                better: protect.name.clone(),
                why: format!(
                    "{} fainted this turn; {} would have kept it in.",
                    display_name(&used.0),
                    protect.name
                ),
            })
        })
        .collect()
}

/// For each replay step, the calc for the first move you used in it,
/// against the target it hit, with the sets their battler most likely has.
pub fn calc_moments(
    events: &[Event],
    team: &[TeamMember],
    book: &SetBook,
    calc: &Calculator,
) -> Vec<Option<CalcMoment>> {
    steps(events)
        .iter()
        .map(|step| {
            let (used_idx, mon_name, move_name) = step.events.clone().find_map(|i| {
                let EventKind::Message(Message::UsedMove { mon, name }) = &events[i].kind else {
                    return None;
                };
                if mon.side != Side::Own {
                    return None;
                }
                Some((i, mon.name.clone(), name.clone()))
            })?;
            // Replay earlier events in this same turn (switches, Mega Evolutions,
            // screens, weather) up to right before your move landed.
            let mut at_move = step.before.clone();
            for ev in &events[step.events.start..used_idx] {
                at_move.apply(ev);
            }
            let own = &at_move.own;
            let slot = own
                .active
                .iter()
                .position(|a| a.is_some_and(|i| names::same_mon(&mon_name, &own.team[i].name)))?;
            let p = panel(&at_move, team, book, calc, slot).ok()?;
            let option = p
                .options
                .iter()
                .find(|o| names::similarity(&o.name, &move_name) >= 0.85)?;
            let fainted = |target: &str| {
                step.events.clone().any(|i| {
                    matches!(&events[i].kind, EventKind::Message(Message::Fainted { mon })
                        if mon.side == Side::Opponent && names::same_mon(&mon.name, target))
                })
            };
            let t = option.targets.iter().max_by(|a, b| {
                (fainted(&a.target), a.high)
                    .partial_cmp(&(fainted(&b.target), b.high))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })?;
            if t.high <= 0. {
                return None;
            }
            let knocked_out = fainted(&t.target);
            let chance = (t.ko_chance * 100.).round();
            let took = {
                let hp = |s: &BattleState| {
                    s.opponent
                        .team
                        .iter()
                        .find(|m| names::same_mon(&m.name, &t.target))
                        .map(health)
                };
                hp(&at_move).zip(hp(&step.after)).map(|(a, b)| a - b)
            };
            let target_label = at_move
                .opponent
                .team
                .iter()
                .find(|m| names::same_mon(&m.name, &t.target))
                .and_then(|m| m.mega.as_deref())
                .map(display_name)
                .unwrap_or_else(|| display_name(&t.target));
            let verdict = match (knocked_out, t.ko_chance > 0.) {
                (true, true) if chance >= 100. => "Knocked it out, as the calc said".to_string(),
                (true, true) => format!("Knocked it out, as expected {chance:.0}% of the time"),
                (true, false) => "Knocked it out, more than the calc expected".to_string(),
                (false, true) => format!("Didn't knock it out; the calc gave it {chance:.0}%"),
                (false, false) => match took {
                    Some(d) if d > 0. => format!(
                        "Took {:.0}%, the calc said {}–{}%",
                        d * 100.,
                        (t.low * 100.).floor() as i32,
                        (t.high * 100.).floor() as i32,
                    ),
                    _ => "Didn't knock it out".to_string(),
                },
            };
            Some(CalcMoment {
                what: format!("{} into {}", option.name, target_label),
                low: t.low,
                high: t.high,
                verdict,
                knocked_out,
            })
        })
        .collect()
}

/// Team preview for the live screen. `team` is the saved team you most
/// likely brought, with a note saying which.
pub fn preview_data(
    doubles: bool,
    slots: &[PreviewSlot],
    team: Option<(&str, &[TeamMember])>,
    book: Option<&SetBook>,
) -> PreviewData {
    let usual = |name: &str| -> String {
        let Some(p) =
            book.and_then(|b| predict(b.candidates(name), &Evidence::default(), None).ok())
        else {
            return "No sample sets yet".into();
        };
        let item = p.items().into_iter().next().map(|i| i.0);
        let mv = p.moves().into_iter().next().map(|m| m.0);
        match (item, mv) {
            (Some(i), Some(m)) => format!("Usually {i}, {m}"),
            (Some(x), None) | (None, Some(x)) => format!("Usually {x}"),
            (None, None) => "No sample sets yet".into(),
        }
    };
    let theirs = slots
        .iter()
        .enumerate()
        .map(|(slot, s)| {
            let known = s.picked.clone().or_else(|| {
                s.sure
                    .then(|| s.ranked.first().map(|m| m.name.clone()))
                    .flatten()
            });
            match known {
                Some(name) => {
                    let shown = display_name(&name);
                    PreviewSlotData {
                        slot,
                        tag: None,
                        line: if s.picked.is_some() {
                            "Picked by you".into()
                        } else {
                            usual(&shown)
                        },
                        name: Some(shown),
                        choices: Vec::new(),
                    }
                }
                None if s.ranked.is_empty() => PreviewSlotData {
                    slot,
                    tag: None,
                    name: None,
                    line: "Download species pictures to recognise it".into(),
                    choices: Vec::new(),
                },
                None => {
                    let mut choices: Vec<(String, String)> = Vec::new();
                    for m in &s.ranked {
                        let base = duelnote_vision::base_species(&m.name);
                        if !choices
                            .iter()
                            .any(|(v, _)| duelnote_vision::base_species(v) == base)
                        {
                            choices.push((m.name.clone(), display_name(&m.name)));
                        }
                    }
                    PreviewSlotData {
                        slot,
                        tag: None,
                        name: None,
                        line: "Not sure from the picture".into(),
                        choices,
                    }
                }
            }
        })
        .collect();
    PreviewData {
        doubles,
        yours: team
            .map(|(_, t)| crate::teams::members(t))
            .unwrap_or_default(),
        your_note: team.map(|(n, _)| n.to_string()).unwrap_or_default(),
        theirs,
        speed: Vec::new(),
        bring: Vec::new(),
        trainer: None,
        last_time: None,
        ambiguous_teams: Vec::new(),
    }
}

/// Their threats to at least this many of yours get the red tag.
const THREAT_TO: usize = 3;
/// How many of theirs get a "Leads" tag, and the rate it takes.
const LEADS_SHOWN: usize = 2;
const LEAD_AT_LEAST: f64 = 0.1;

/// Puts the advisor's picks and tags on the preview.
pub fn apply_advice(data: &mut PreviewData, advice: &duelnote_infer::advisor::Advice) {
    data.bring = advice
        .bring
        .iter()
        .map(|p| (p.index, p.reason.clone()))
        .collect();
    let threat_to = THREAT_TO.min(data.yours.len().max(1));
    let mut leads: Vec<(&str, f64)> = advice
        .threats
        .iter()
        .filter(|t| t.hits_hard < threat_to)
        .filter_map(|t| Some((t.name.as_str(), t.lead?)))
        .filter(|(_, l)| *l >= LEAD_AT_LEAST)
        .collect();
    leads.sort_by(|a, b| b.1.total_cmp(&a.1));
    leads.truncate(LEADS_SHOWN);
    for slot in &mut data.theirs {
        let Some(name) = &slot.name else { continue };
        let Some(t) = advice.threats.iter().find(|t| &t.name == name) else {
            continue;
        };
        slot.tag = if t.hits_hard >= threat_to {
            Some((format!("Threat to {} of yours", t.hits_hard), true))
        } else {
            leads
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, l)| (format!("Leads {:.0}%", l * 100.), false))
        };
    }
}

/// Speed tiers for the preview's speed spine.
pub fn speed_rows(entries: &[duelnote_infer::speed::SpeedEntry]) -> Vec<SpeedRow> {
    entries
        .iter()
        .map(|e| SpeedRow {
            yours: e.yours,
            name: display_name(&e.name),
            low: e.low,
            high: e.high,
            scarf: e.scarf,
            maybe: e.maybe,
        })
        .collect()
}

/// "duelnote-2026-12-10-rin.html": the date and the opponent, with anything a
/// file system might refuse taken out.
fn file_name(date: &str, opponent: Option<&str>) -> String {
    let who: String = opponent
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if who.is_empty() {
        format!("duelnote-{date}.html")
    } else {
        format!("duelnote-{date}-{who}.html")
    }
}

fn result(outcome: Option<Outcome>) -> BattleResult {
    match outcome {
        Some(Outcome::Won) => BattleResult::Won,
        Some(Outcome::Lost) => BattleResult::Lost,
        None => BattleResult::Unfinished,
    }
}

/// The ones sent out, or the whole preview team if none were.
fn brought(side: &SideState) -> Vec<String> {
    let seen: Vec<String> = side
        .team
        .iter()
        .filter(|m| m.seen)
        .map(|m| display_name(&m.name))
        .collect();
    if seen.is_empty() {
        side.team.iter().map(|m| display_name(&m.name)).collect()
    } else {
        seen
    }
}

/// Unknown health counts as full: nothing has been seen to hurt it.
fn health(m: &MonState) -> f32 {
    if m.fainted {
        0.
    } else {
        m.hp.map_or(1., |hp| hp.fraction().clamp(0., 1.))
    }
}

fn own_rows(side: &SideState) -> Vec<SnapshotRow> {
    let any_seen = side.team.iter().any(|m| m.seen);
    side.team
        .iter()
        .filter(|m| !any_seen || m.seen)
        .map(|m| SnapshotRow {
            name: display_name(m.mega.as_deref().unwrap_or(&m.name)),
            fraction: health(m),
            label: match (m.fainted, m.hp) {
                (true, _) => "0%".into(),
                (_, Some(Hp::Exact { current, .. })) => current.to_string(),
                (_, Some(Hp::Percent(p))) => format!("{p}%"),
                (_, None) => String::new(),
            },
            fainted: m.fainted,
        })
        .collect()
}

fn rows(side: &SideState) -> Vec<SnapshotRow> {
    side.team
        .iter()
        .map(|m| SnapshotRow {
            name: display_name(m.mega.as_deref().unwrap_or(&m.name)),
            fraction: health(m),
            label: match (m.fainted, m.hp) {
                (true, _) => "0%".into(),
                (_, Some(Hp::Exact { current, .. })) => current.to_string(),
                (_, Some(Hp::Percent(p))) => format!("{p}%"),
                (_, None) => String::new(),
            },
            fainted: m.fainted,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use duelnote_infer::panel::{MoveOption, TargetOdds, Threat};

    #[test]
    fn carries_every_option_and_threat() {
        let panel = Panel {
            name: "Garchomp".into(),
            options: vec![MoveOption {
                name: "Earthquake".into(),
                targets: vec![TargetOdds {
                    target: "Incineroar".into(),
                    low: 0.46,
                    high: 0.55,
                    health: Some(0.48),
                    ko_chance: 0.8,
                    if_mega: None,
                }],
                verdict: "Knocks out 80% of the time".into(),
                idle: false,
                best: true,
            }],
            threats: vec![Threat {
                name: "Flare Blitz".into(),
                attacker: "Incineroar".into(),
                seen: true,
                chance: 1.,
                low: 0.27,
                high: 0.33,
            }],
        };
        let ui = live_panel(&panel);
        assert_eq!(ui.options[0].targets[0].health, Some(0.48));
        assert!(!ui.options[0].targets[0].knocks_out && ui.options[0].best);
        assert_eq!(ui.threats[0].name, "Flare Blitz");
    }

    use duelnote_battle::{event::EventKind, message::parse, storage::Store};

    fn ev(turn: u16, text: &str, confidence: f32) -> Event {
        Event {
            turn,
            time_ms: 0,
            side: None,
            kind: if text == "turn" {
                EventKind::TurnStarted
            } else {
                EventKind::Message(parse(text))
            },
            raw: (text != "turn").then(|| text.to_string()),
            confidence,
            hp_before: None,
            hp_after: None,
        }
    }

    fn battle() -> Vec<Event> {
        vec![
            ev(0, "Rin sent out Garchomp!", 1.),
            ev(0, "Go! Latias!", 1.),
            ev(1, "turn", 1.),
            ev(1, "Latias used Draco Meteor!", 1.),
            ev(1, "The opposing Garchomp fainted!", 0.4),
            ev(1, "You defeated Rin!", 1.),
        ]
    }

    fn stored() -> (BattleSummary, Vec<Event>) {
        let mut store = Store::in_memory().unwrap();
        // 2026-12-10 21:42 UTC.
        let id = store.save(1796938920000, "test", &battle()).unwrap();
        (
            store.summary(id).unwrap().unwrap(),
            store.events(id).unwrap(),
        )
    }

    #[test]
    fn replay_steps_carry_the_calc_for_your_move() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let book = SetBook::from_published("var SETDEX_CHAMPIONS = {};").unwrap();
        let team = duelnote_battle::team::parse_team(
            "Garchomp @ Life Orb\nAbility: Rough Skin\nLevel: 50\nSPs: 32 Atk / 32 Spe\nJolly Nature\n- Earthquake\n- Dragon Claw",
        )
        .unwrap();
        let events = vec![
            ev(0, "Rin sent out Raichu!", 1.),
            ev(0, "Go! Garchomp!", 1.),
            ev(1, "turn", 1.),
            ev(1, "Garchomp used Earthquake!", 1.),
            ev(1, "The opposing Raichu fainted!", 1.),
        ];
        let moments = calc_moments(&events, &team, &book, &calc);
        assert!(moments[0].is_none(), "no move before the first turn");
        let m = moments[1].as_ref().expect("a calc for Earthquake");
        assert_eq!(m.what, "Earthquake into Raichu");
        assert!(m.knocked_out && m.high > 1., "{m:?}");
        assert!(m.verdict.starts_with("Knocked it out"), "{}", m.verdict);
    }

    #[test]
    fn calc_moments_reflects_same_turn_mega_evolution() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let book = SetBook::from_published("var SETDEX_CHAMPIONS = {};").unwrap();
        let team = duelnote_battle::team::parse_team(
            "Dondozo @ Assault Vest\nLevel: 50\nSPs: 32 HP / 32 Atk\nAdamant Nature\n- Earthquake",
        )
        .unwrap();
        let events = vec![
            ev(0, "Rin sent out Sharpedo!", 1.),
            ev(0, "Go! Dondozo!", 1.),
            ev(1, "turn", 1.),
            ev(
                1,
                "The opposing Sharpedo has Mega Evolved into Mega Sharpedo!",
                1.,
            ),
            ev(1, "Dondozo used Earthquake!", 1.),
        ];
        let moments = calc_moments(&events, &team, &book, &calc);
        let m = moments[1].as_ref().expect("turn 1 had Earthquake");
        assert_eq!(m.what, "Earthquake into Mega Sharpedo");
    }

    #[test]
    fn a_better_move_is_found_when_one_knocks_out() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let book = SetBook::from_published("var SETDEX_CHAMPIONS = {};").unwrap();
        let team = duelnote_battle::team::parse_team(
            "Garchomp @ Life Orb\nLevel: 50\nSPs: 32 Atk / 32 Spe\nJolly Nature\n- Earthquake\n- Iron Head",
        )
        .unwrap();
        let events = vec![
            ev(0, "Rin sent out Raichu!", 1.),
            ev(0, "Go! Garchomp!", 1.),
            ev(1, "turn", 1.),
            ev(1, "Garchomp used Iron Head!", 1.),
            ev(2, "turn", 1.),
            ev(2, "Garchomp used Earthquake!", 1.),
        ];
        let better = better_moves(&events, &team, &book, &calc);
        let b = better[1].as_ref().expect("Earthquake was the better move");
        assert_eq!(
            (b.used.as_str(), b.better.as_str()),
            ("Iron Head", "Earthquake")
        );
        assert!(b.why.contains("Raichu"), "{}", b.why);
        assert!(better[2].is_none(), "Earthquake was the right call");
    }

    #[test]
    fn preview_slots_are_named_or_asked_about() {
        use duelnote_vision::IconMatch;
        let m = |name: &str, score| IconMatch {
            name: name.into(),
            score,
        };
        let slot = |ranked: Vec<IconMatch>, sure, picked: Option<&str>| PreviewSlot {
            ranked,
            sure,
            picked: picked.map(Into::into),
        };
        let slots = vec![
            slot(vec![m("incineroar", 0.6)], true, None),
            slot(
                vec![
                    m("volcarona", 0.3),
                    m("charizard", 0.29),
                    m("tatsugiri-droopy", 0.2),
                    m("tatsugiri", 0.19),
                ],
                false,
                None,
            ),
            slot(vec![m("raichu", 0.2)], false, Some("pikachu")),
            slot(vec![], false, None),
        ];
        let team = duelnote_battle::team::parse_team("Garchomp @ Life Orb\n- Earthquake").unwrap();
        let p = preview_data(true, &slots, Some(("Sand, last used", &team)), None);
        assert!(p.doubles);
        assert_eq!(p.yours[0].title, "Garchomp @ Life Orb");
        assert_eq!(p.your_note, "Sand, last used");
        assert_eq!(p.theirs[0].name.as_deref(), Some("Incineroar"));
        assert_eq!(p.theirs[1].name, None);
        let labels: Vec<&str> = p.theirs[1].choices.iter().map(|c| c.1.as_str()).collect();
        assert_eq!(
            labels,
            ["Volcarona", "Charizard", "Tatsugiri-Droopy"],
            "one choice per species"
        );
        assert_eq!(p.theirs[2].name.as_deref(), Some("Pikachu"));
        assert_eq!(p.theirs[2].line, "Picked by you");
        assert!(p.theirs[3].choices.is_empty() && p.theirs[3].name.is_none());
    }

    #[test]
    fn live_data_follows_the_battle() {
        let events = battle();
        let early = live_data(&events[..2], Vec::new(), None);
        assert_eq!(early.turn, 0);
        assert_eq!(early.them.trainer.as_deref(), Some("Rin"));
        assert_eq!(early.you.active[0].name, "Latias");
        assert_eq!(early.them.active[0].name, "Garchomp");
        assert_eq!(early.log.len(), 1);
        assert!(early.result.is_none());

        let done = live_data(&events, Vec::new(), None);
        assert_eq!(done.turn, 1);
        assert_eq!(done.them.active[0].health, HealthData::Percent(0));
        let last = done.log.last().unwrap();
        assert_eq!(last.turn, 1);
        assert_eq!(last.lines[0].side, LineSide::You);
        assert_eq!(last.lines[0].actor.as_deref(), Some("Latias"));
        assert!(last.lines[1].check, "an unsure reading is flagged");
        assert_eq!(last.lines[1].actor.as_deref(), Some("Garchomp"));
        assert_eq!(done.result, Some(BattleResult::Won));
        assert!(
            done.known.is_none(),
            "nothing left on their side to describe"
        );
    }

    #[test]
    fn history_rows_read_the_stored_battle() {
        let (summary, events) = stored();
        let now: Timestamp = "2026-12-10T23:00:00Z".parse().unwrap();
        let entry = history_entry(&summary, &events, now, &TimeZone::UTC);
        assert_eq!(entry.result, BattleResult::Won);
        assert_eq!(
            (entry.day.as_str(), entry.time.as_str()),
            ("Today", "21:42")
        );
        assert_eq!(entry.opponent, "Rin");
        assert_eq!(entry.yours, ["Latias"]);
        assert_eq!(entry.theirs, ["Garchomp"]);
        assert_eq!(entry.to_check, 1);
        assert!(entry.summary.starts_with("Won against Rin"));
        assert!(entry.html_replay.contains("battle-log-data"));
        assert_eq!(entry.file_name, "duelnote-2026-12-10-rin.html");
        assert_eq!(
            file_name("2026-12-10", Some("a/b:c")),
            "duelnote-2026-12-10-abc.html"
        );
        let later: Timestamp = "2026-12-12T09:00:00Z".parse().unwrap();
        let entry = history_entry(&summary, &events, later, &TimeZone::UTC);
        assert_eq!((entry.day.as_str(), entry.age_days), ("Thu 10 Dec", 2));
    }

    #[test]
    fn review_steps_carry_lines_curves_and_checks() {
        let (summary, events) = stored();
        let data = review_data(&summary, &events, |_| None, false, &[], &[]);
        assert_eq!(
            data.turns.iter().map(|t| t.turn).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(data.their_curve, [1., 0.]);
        let turn = &data.turns[1];
        assert_eq!(turn.lines[0].side, LineSide::You);
        assert_eq!(turn.lines[0].actor.as_deref(), Some("Latias"));
        assert!(turn.lines[1].check && turn.lines[1].side == LineSide::Them);
        assert_eq!(turn.lines[1].actor.as_deref(), Some("Garchomp"));
        assert!(turn.theirs[0].fainted);
    }

    #[test]
    fn line_actor_resolves_mega_forms_nicknames_and_skips_pending() {
        let preview = Event {
            turn: 0,
            time_ms: 0,
            side: Some(Side::Opponent),
            kind: EventKind::Preview {
                format: Format::Singles,
                opponents: vec![
                    Some("latios".into()),
                    Some("raichu".into()),
                    Some("garchomp".into()),
                ],
            },
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        };
        let named = Event {
            turn: 0,
            time_ms: 0,
            side: Some(Side::Own),
            kind: EventKind::Identified {
                mon: "Sir Chomps".into(),
                species: "Garchomp".into(),
            },
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        };
        let events = vec![
            preview,
            named,
            ev(0, "Rin sent out Latios!", 1.),
            ev(0, "Go! Sir Chomps!", 1.),
            ev(1, "turn", 1.),
            ev(
                1,
                "The opposing Latios has Mega Evolved into Mega Latios!",
                1.,
            ),
            ev(1, "The opposing Latios used Luster Purge!", 1.),
            ev(1, "Sir Chomps used Earthquake!", 1.),
            ev(2, "turn", 1.),
            ev(2, "Rin sent out Sparky!", 1.),
            ev(2, "The opposing Sparky used Thunderbolt!", 1.),
        ];
        let data = live_data(&events, Vec::new(), None);
        let turn1 = data.log.iter().find(|t| t.turn == 1).unwrap();
        assert_eq!(turn1.lines[0].actor.as_deref(), Some("Mega Latios"));
        assert_eq!(turn1.lines[1].actor.as_deref(), Some("Mega Latios"));
        assert_eq!(turn1.lines[2].actor.as_deref(), Some("Garchomp"));
        let turn2 = data.log.iter().find(|t| t.turn == 2).unwrap();
        assert_eq!(
            turn2.lines[1].actor, None,
            "pending nickname has no species"
        );
    }

    #[test]
    fn preview_names_are_capitalised() {
        let (summary, events) = stored();
        let data = review_data(&summary, &events, |_| None, false, &[], &[]);
        assert!(data.turns.iter().all(|t| {
            t.theirs
                .iter()
                .all(|r| r.name.starts_with(char::is_uppercase))
        }));
    }

    #[test]
    fn extender_aware_field_pills_and_revealed_move_turns() {
        let ev = |turn, text| Event {
            turn,
            time_ms: 0,
            side: None,
            kind: EventKind::Message(parse(text)),
            raw: Some(text.into()),
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        };
        let events = vec![
            ev(0, "Go! Pelipper!"),
            ev(0, "It started to rain!"),
            ev(0, "Kaito sent out Incineroar!"),
            ev(1, "The opposing Incineroar used Fake Out!"),
        ];
        let damp_team =
            duelnote_battle::team::parse_team("Pelipper @ Damp Rock\n- Hurricane").unwrap();
        let data = live_data_with(&events, Vec::new(), None, Some(&damp_team));
        assert!(
            data.field.iter().any(|f| f == "Rain, 8 turns"),
            "{:?}",
            data.field
        );
        assert_eq!(data.them.active[0].revealed_moves.len(), 1);
        assert_eq!(data.them.active[0].revealed_moves[0].name, "Fake Out");
        assert_eq!(data.them.active[0].revealed_moves[0].turn, 1);

        // Opponent sets Rain with an unconfirmed item -> "Rain, 5 (or 8) turns"
        let opp_rain = vec![
            ev(0, "Kaito sent out Pelipper!"),
            ev(0, "It started to rain!"),
        ];
        let opp_data = live_data_with(&opp_rain, Vec::new(), None, None);
        assert!(
            opp_data.field.iter().any(|f| f == "Rain, 5 (or 8) turns"),
            "{:?}",
            opp_data.field
        );
    }
}
