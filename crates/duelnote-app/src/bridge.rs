//! Turns the core's results into the UI's plain data.

use std::path::PathBuf;

use duelnote_battle::message::{Status, Terrain, Weather};
use duelnote_battle::{
    event::{Event, EventKind, Format, Hp, Outcome, Side},
    export::{html_replay, showdown_log, summary as export_summary},
    names::display as display_name,
    replay::{checks, steps},
    state::{BattleState, MonState, SideState},
    storage::BattleSummary,
};
use duelnote_infer::{
    SetBook,
    panel::{Panel, evidence},
    predict,
};
use duelnote_ui::model::{
    BattleResult, BattlerData, BenchData, HealthData, HistoryEntry, KnownData, LineSide, LiveData,
    LiveLine, LivePanel, LiveTurn, OptionData, ReviewData, ReviewLine, ReviewTurn, SideData,
    SnapshotRow, TagTone, TargetData, ThreatData,
};
use jiff::{Timestamp, tz::TimeZone};

#[allow(dead_code)] // Used once the live pipeline is wired to the window.
pub fn live_panel(panel: &Panel) -> LivePanel {
    LivePanel {
        options: panel
            .options
            .iter()
            .map(|o| OptionData {
                name: o.name.clone(),
                targets: o
                    .targets
                    .iter()
                    .map(|t| TargetData {
                        target: t.target.clone(),
                        low: t.low,
                        high: t.high,
                        health: t.health,
                        knocks_out: t.ko_chance >= 1.,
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
                attacker: t.attacker.clone(),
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
) -> ReviewData {
    let steps = steps(events);
    let checks = checks(events);
    let end = BattleState::from_events(events);
    let curve = |side: Side| -> Vec<f32> {
        // Battlers not seen yet count as full, so the curve only falls.
        let size = end.side(side).team.len().max(1);
        steps
            .iter()
            .map(|s| {
                let team = &s.after.side(side).team;
                let unseen = size.saturating_sub(team.len()) as f32;
                (team.iter().map(health).sum::<f32>() + unseen) / size as f32
            })
            .collect()
    };
    let turns = steps
        .iter()
        .map(|s| ReviewTurn {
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
                        text: e.raw.clone().unwrap_or_else(|| format!("{m:?}")),
                        check: checks[i],
                        crop: crop(i),
                    })
                })
                .collect(),
            yours: rows(&s.after.own),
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
pub fn live_data(events: &[Event], panel: Option<LivePanel>, book: Option<&SetBook>) -> LiveData {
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
            .map(|&i| battler(&s.team[i], old))
            .collect();
        let on_field: Vec<usize> = s.active.iter().flatten().copied().collect();
        let bench = s
            .team
            .iter()
            .enumerate()
            .filter(|(i, _)| !on_field.contains(i))
            .map(|(_, m)| BenchData {
                name: Some(display_name(&m.name)),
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
                        text: e.raw.clone().unwrap_or_else(|| format!("{m:?}")),
                        check: checks[i],
                    })
                })
                .collect(),
        })
        .filter(|t| !t.lines.is_empty())
        .collect();
    LiveData {
        doubles: now.format == Some(Format::Doubles),
        turn: now.turn,
        you: side_data(Side::Own),
        them: side_data(Side::Opponent),
        field: field_tags(&now),
        log,
        known: known(&now, book),
        panel,
        result: now.ended.then(|| result(now.outcome)),
    }
}

fn line_side(side: Option<Side>) -> LineSide {
    match side {
        Some(Side::Own) => LineSide::You,
        Some(Side::Opponent) => LineSide::Them,
        None => LineSide::Neither,
    }
}

fn battler(m: &MonState, before: Option<&SideState>) -> BattlerData {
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
    BattlerData {
        name: display_name(m.mega.as_deref().unwrap_or(&m.name)),
        health: figure,
        previous,
        tags,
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

fn field_tags(state: &BattleState) -> Vec<String> {
    let mut tags = Vec::new();
    if let Some(w) = state.field.weather {
        tags.push(
            match w {
                Weather::Rain => "Rain",
                Weather::Sun => "Harsh sunlight",
                Weather::Sand => "Sandstorm",
                Weather::Snow => "Snow",
            }
            .to_string(),
        );
    }
    if let Some(t) = state.field.terrain {
        tags.push(
            match t {
                Terrain::Electric => "Electric Terrain",
                Terrain::Grassy => "Grassy Terrain",
                Terrain::Misty => "Misty Terrain",
                Terrain::Psychic => "Psychic Terrain",
            }
            .to_string(),
        );
    }
    if state.field.trick_room {
        tags.push("Trick Room".into());
    }
    if state.own.tailwind {
        tags.push("Your Tailwind".into());
    }
    if state.opponent.tailwind {
        tags.push("Their Tailwind".into());
    }
    tags
}

/// How many likely items or moves to list for their battler.
const KNOWN_LIKELY: usize = 3;

fn known(state: &BattleState, book: Option<&SetBook>) -> Option<KnownData> {
    let them = &state.opponent;
    let m = them
        .active
        .iter()
        .flatten()
        .map(|&i| &them.team[i])
        .find(|m| !m.fainted)?;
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
        name: display_name(&m.name),
        lines,
    })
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

fn rows(side: &SideState) -> Vec<SnapshotRow> {
    side.team
        .iter()
        .map(|m| SnapshotRow {
            name: display_name(&m.name),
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
            options: vec![MoveOption {
                name: "Earthquake".into(),
                targets: vec![TargetOdds {
                    target: "Incineroar".into(),
                    low: 0.46,
                    high: 0.55,
                    health: Some(0.48),
                    ko_chance: 0.8,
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
    fn live_data_follows_the_battle() {
        let events = battle();
        let early = live_data(&events[..2], None, None);
        assert_eq!(early.turn, 0);
        assert_eq!(early.them.trainer.as_deref(), Some("Rin"));
        assert_eq!(early.you.active[0].name, "Latias");
        assert_eq!(early.them.active[0].name, "Garchomp");
        assert_eq!(early.log.len(), 1);
        assert!(early.result.is_none());

        let done = live_data(&events, None, None);
        assert_eq!(done.turn, 1);
        assert_eq!(done.them.active[0].health, HealthData::Percent(0));
        let last = done.log.last().unwrap();
        assert_eq!(last.turn, 1);
        assert_eq!(last.lines[0].side, LineSide::You);
        assert!(last.lines[1].check, "an unsure reading is flagged");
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
        let data = review_data(&summary, &events, |_| None, false);
        assert_eq!(
            data.turns.iter().map(|t| t.turn).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(data.their_curve, [1., 0.]);
        let turn = &data.turns[1];
        assert_eq!(turn.lines[0].side, LineSide::You);
        assert!(turn.lines[1].check && turn.lines[1].side == LineSide::Them);
        assert!(turn.theirs[0].fainted);
    }

    #[test]
    fn preview_names_are_capitalised() {
        let (summary, events) = stored();
        let data = review_data(&summary, &events, |_| None, false);
        assert!(data.turns.iter().all(|t| {
            t.theirs
                .iter()
                .all(|r| r.name.starts_with(char::is_uppercase))
        }));
    }
}
