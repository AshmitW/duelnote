//! Exports a battle as Showdown battle-log protocol lines and as a short
//! plain-text summary. You are always p1, the opponent p2.

use crate::{
    event::{Event, EventKind, Format, Hp, Outcome, Side},
    message::{Effectiveness, Message, Mon, Status, Terrain, Weather},
    state::BattleState,
};

fn player(side: Side) -> &'static str {
    match side {
        Side::Own => "p1",
        Side::Opponent => "p2",
    }
}

/// "p1a: Garchomp", with the slot letter from where it stands now.
fn ident(state: &BattleState, side: Side, name: &str) -> String {
    let s = state.side(side);
    let slot = s
        .find(name)
        .and_then(|i| s.active.iter().position(|a| *a == Some(i)))
        .unwrap_or(0);
    let letter = if slot == 0 { 'a' } else { 'b' };
    format!("{}{letter}: {name}", player(side))
}

fn hp_text(hp: Hp) -> String {
    match hp {
        Hp::Exact { current, max } => format!("{current}/{max}"),
        Hp::Percent(p) => format!("{p}/100"),
    }
}

fn stat_id(stat: &str) -> &str {
    match stat {
        "Attack" => "atk",
        "Defense" => "def",
        "Sp. Atk" => "spa",
        "Sp. Def" => "spd",
        "Speed" => "spe",
        "accuracy" | "Accuracy" => "accuracy",
        "evasiveness" | "Evasiveness" => "evasion",
        other => other,
    }
}

/// The battle as Showdown protocol lines.
pub fn showdown_log(events: &[Event], you: &str) -> String {
    let mut state = BattleState::default();
    let mut lines: Vec<String> = Vec::new();
    let mut opponent = None;
    for e in events {
        // Names resolve against the state before the event (who was where).
        match &e.kind {
            EventKind::Preview { format, opponents } => {
                let kind = match format {
                    Format::Singles => "singles",
                    Format::Doubles => "doubles",
                };
                lines.push(format!("|gametype|{kind}"));
                lines.push(format!("|player|p1|{you}|"));
                for name in opponents.iter().flatten() {
                    lines.push(format!("|poke|p2|{name}, L50|"));
                }
                lines.push("|teampreview".into());
                lines.push("|start".into());
            }
            EventKind::TurnStarted => lines.push(format!("|turn|{}", e.turn)),
            EventKind::Hp { mon, hp } => {
                if let Some(side) = e.side {
                    let before = state.mon(side, mon).and_then(|m| m.hp);
                    let lost = before.is_some_and(|b| b.fraction() > hp.fraction());
                    let verb = if lost { "-damage" } else { "-heal" };
                    if before.is_some() {
                        lines.push(format!(
                            "|{verb}|{}|{}",
                            ident(&state, side, mon),
                            hp_text(*hp)
                        ));
                    }
                }
            }
            EventKind::Ended { outcome } => match outcome {
                Some(Outcome::Won) => lines.push(format!("|win|{you}")),
                Some(Outcome::Lost) => {
                    let name = opponent.clone().unwrap_or_else(|| "Opponent".into());
                    lines.push(format!("|win|{name}"));
                }
                None => lines.push("|tie".into()),
            },
            EventKind::Message(m) => {
                if let Message::SentOut {
                    side: Side::Opponent,
                    trainer: Some(t),
                    ..
                } = m
                    && opponent.is_none()
                {
                    opponent = Some(t.clone());
                    lines.push(format!("|player|p2|{t}|"));
                }
                state.apply(e);
                message_lines(&state, m, &mut lines);
                continue;
            }
        }
        state.apply(e);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn message_lines(state: &BattleState, m: &Message, out: &mut Vec<String>) {
    let id = |mon: &Mon| ident(state, mon.side, &mon.name);
    match m {
        Message::SentOut { side, mons, .. } => {
            for name in mons {
                let hp = state
                    .mon(*side, name)
                    .and_then(|m| m.hp)
                    .map_or("100/100".into(), hp_text);
                out.push(format!(
                    "|switch|{}|{name}, L50|{hp}",
                    ident(state, *side, name)
                ));
            }
        }
        Message::UsedMove { mon, name } => out.push(format!("|move|{}|{name}|", id(mon))),
        Message::Fainted { mon } => out.push(format!("|faint|{}", id(mon))),
        Message::Effective { kind, target } => {
            let tag = match kind {
                Effectiveness::Super => "-supereffective",
                Effectiveness::NotVery => "-resisted",
                Effectiveness::None => "-immune",
            };
            out.push(format!(
                "|{tag}|{}",
                target.as_ref().map(id).unwrap_or_default()
            ));
        }
        Message::CriticalHit { target } => {
            out.push(format!(
                "|-crit|{}",
                target.as_ref().map(id).unwrap_or_default()
            ));
        }
        Message::StatChange { mon, stats, stages } => {
            let tag = if *stages >= 0 { "-boost" } else { "-unboost" };
            for name in crate::message::split_names(&mon.name) {
                let who = ident(state, mon.side, &name);
                for stat in stats {
                    out.push(format!(
                        "|{tag}|{who}|{}|{}",
                        stat_id(stat),
                        stages.unsigned_abs()
                    ));
                }
            }
        }
        Message::MegaEvolved { mon, form } => {
            out.push(format!(
                "|detailschange|{}|{}, L50",
                id(mon),
                form.trim_start_matches("Mega ").to_string() + "-Mega"
            ));
        }
        Message::StatusInflicted { mon, status } => {
            let code = match status {
                Status::Burn => "brn",
                Status::Paralysis => "par",
                Status::Poison => "psn",
                Status::BadPoison => "tox",
                Status::Sleep => "slp",
                Status::Freeze => "frz",
                Status::Confusion => {
                    out.push(format!("|-start|{}|confusion", id(mon)));
                    return;
                }
            };
            out.push(format!("|-status|{}|{code}", id(mon)));
        }
        Message::WeatherStarted(w) => {
            let name = match w {
                Weather::Rain => "RainDance",
                Weather::Sun => "SunnyDay",
                Weather::Sand => "Sandstorm",
                Weather::Snow => "Snow",
            };
            out.push(format!("|-weather|{name}"));
        }
        Message::TerrainStarted(t) => {
            let name = match t {
                Terrain::Electric => "Electric Terrain",
                Terrain::Grassy => "Grassy Terrain",
                Terrain::Misty => "Misty Terrain",
                Terrain::Psychic => "Psychic Terrain",
            };
            out.push(format!("|-fieldstart|move: {name}"));
        }
        Message::Protected { mon } => out.push(format!("|-activate|{}|move: Protect", id(mon))),
        Message::ItemUsed { mon, item } => out.push(format!("|-enditem|{}|{item}", id(mon))),
        _ => {}
    }
}

/// A few lines anyone can read: result, teams, and how each turn went.
pub fn summary(events: &[Event]) -> String {
    let state = BattleState::from_events(events);
    let result = match state.outcome {
        Some(Outcome::Won) => "Won",
        Some(Outcome::Lost) => "Lost",
        None => "Unfinished",
    };
    let format = match state.format {
        Some(Format::Doubles) => "doubles",
        _ => "singles",
    };
    let names = |side: Side| -> String {
        state
            .side(side)
            .team
            .iter()
            .filter(|m| m.seen)
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut out = format!(
        "{result} against {} ({format}, {} turn{})\nYou brought: {}\nThey brought: {}\n",
        state
            .opponent
            .trainer
            .as_deref()
            .unwrap_or("an unknown opponent"),
        state.turn,
        if state.turn == 1 { "" } else { "s" },
        names(Side::Own),
        names(Side::Opponent),
    );
    for e in events {
        if let EventKind::Message(m) = &e.kind
            && let Some(text) = &e.raw
            && !matches!(m, Message::Unknown(_))
        {
            out.push_str(&format!("Turn {}: {text}\n", e.turn));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::parse;

    fn ev(turn: u16, kind: EventKind, side: Option<Side>) -> Event {
        Event {
            turn,
            time_ms: 0,
            side,
            raw: match &kind {
                EventKind::Message(Message::Unknown(t)) => Some(t.clone()),
                _ => None,
            },
            kind,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        }
    }

    fn msg(turn: u16, text: &str) -> Event {
        Event {
            raw: Some(text.into()),
            ..ev(turn, EventKind::Message(parse(text)), None)
        }
    }

    fn battle() -> Vec<Event> {
        vec![
            ev(
                0,
                EventKind::Preview {
                    format: Format::Doubles,
                    opponents: vec![Some("Incineroar".into())],
                },
                None,
            ),
            msg(0, "Rin sent out Incineroar and Raichu!"),
            msg(0, "Go! Pawmot and Maushold!"),
            ev(
                0,
                EventKind::Hp {
                    mon: "Incineroar".into(),
                    hp: Hp::Percent(100),
                },
                Some(Side::Opponent),
            ),
            ev(1, EventKind::TurnStarted, None),
            msg(1, "The opposing Raichu used Fake Out!"),
            msg(1, "Pawmot and Maushold's Attack fell!"),
            ev(
                1,
                EventKind::Hp {
                    mon: "Incineroar".into(),
                    hp: Hp::Percent(52),
                },
                Some(Side::Opponent),
            ),
            msg(1, "The opposing Incineroar fainted!"),
            msg(1, "You defeated Rin!"),
            ev(
                1,
                EventKind::Ended {
                    outcome: Some(Outcome::Won),
                },
                None,
            ),
        ]
    }

    #[test]
    fn protocol_lines() {
        let log = showdown_log(&battle(), "Me");
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines[0], "|gametype|doubles");
        assert!(lines.contains(&"|player|p2|Rin|"));
        assert!(lines.contains(&"|switch|p2a: Incineroar|Incineroar, L50|100/100"));
        assert!(lines.contains(&"|switch|p2b: Raichu|Raichu, L50|100/100"));
        assert!(lines.contains(&"|switch|p1b: Maushold|Maushold, L50|100/100"));
        assert!(lines.contains(&"|turn|1"));
        assert!(lines.contains(&"|move|p2b: Raichu|Fake Out|"));
        assert!(lines.contains(&"|-unboost|p1a: Pawmot|atk|1"));
        assert!(lines.contains(&"|-unboost|p1b: Maushold|atk|1"));
        assert!(lines.contains(&"|-damage|p2a: Incineroar|52/100"));
        assert!(lines.contains(&"|faint|p2a: Incineroar"));
        assert_eq!(*lines.last().unwrap(), "|win|Me");
    }

    #[test]
    fn plain_summary() {
        let text = summary(&battle());
        assert!(text.starts_with("Won against Rin (doubles, 1 turn)"));
        assert!(text.contains("They brought: Incineroar, Raichu"));
        assert!(text.contains("Turn 1: The opposing Raichu used Fake Out!"));
    }
}
