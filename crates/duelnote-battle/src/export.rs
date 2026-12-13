//! Exports a battle as Showdown battle-log protocol lines and as a short
//! plain-text summary. You are always p1, the opponent p2.

use crate::{
    event::{Event, EventKind, Format, Hp, Outcome, Side},
    message::{Effectiveness, Message, Mon, Status, Terrain, Weather},
    names::display,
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

fn target_mon(m: &Message) -> &Option<Mon> {
    match m {
        Message::Effective { target, .. } | Message::CriticalHit { target } => target,
        _ => &None,
    }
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
    let end = BattleState::from_events(events);
    let opponent = end.opponent.trainer.clone();
    let format = end.format.unwrap_or(Format::Singles);
    let mut lines: Vec<String> = vec![
        format!("|player|p1|{you}|"),
        format!("|player|p2|{}|", opponent.as_deref().unwrap_or("Opponent")),
        format!(
            "|gametype|{}",
            match format {
                Format::Singles => "singles",
                Format::Doubles => "doubles",
            }
        ),
        "|gen|9".into(),
    ];
    let mut state = BattleState::default();
    let mut last_target = None;
    let mut started = false;
    // Where the last hit on each side this turn ends (own, opponent). Health
    // is read off the HUD only when the menu comes back, so a drop lands
    // after later messages; it goes back to just after the hit that caused it.
    let mut hit_end: [Option<usize>; 2] = [None, None];
    let mut last_attacked: Option<Side> = None;
    let slot = |side: Side| match side {
        Side::Own => 0,
        Side::Opponent => 1,
    };
    for e in events {
        // Names resolve against the state before the event (who was where).
        match &e.kind {
            EventKind::Preview { opponents, .. } => {
                for name in opponents.iter().flatten() {
                    lines.push(format!("|poke|p2|{}, L50|", display(name)));
                }
                lines.push("|teampreview".into());
                lines.push("|start".into());
                started = true;
            }
            EventKind::OwnPreview { members } => {
                for m in members {
                    lines.push(format!("|poke|p1|{}, L50|", display(&m.species)));
                }
            }
            EventKind::TurnStarted => {
                hit_end = [None, None];
                last_attacked = None;
                lines.push(format!("|turn|{}", e.turn));
            }
            EventKind::Hp { mon, hp } => {
                if let Some(side) = e.side {
                    let before = state.mon(side, mon).and_then(|m| m.hp);
                    let lost = before.is_some_and(|b| b.fraction() > hp.fraction());
                    let verb = if lost { "-damage" } else { "-heal" };
                    if before.is_some() {
                        let line = format!("|{verb}|{}|{}", ident(&state, side, mon), hp_text(*hp));
                        match hit_end[slot(side)].filter(|_| lost) {
                            Some(at) => {
                                lines.insert(at, line);
                                for end in hit_end.iter_mut().flatten() {
                                    if *end >= at {
                                        *end += 1;
                                    }
                                }
                            }
                            None => lines.push(line),
                        }
                    }
                }
            }
            EventKind::Identified { .. } => {}
            EventKind::Ended { outcome } => match outcome {
                Some(Outcome::Won) => lines.push(format!("|win|{you}")),
                Some(Outcome::Lost) => {
                    let name = opponent.clone().unwrap_or_else(|| "Opponent".into());
                    lines.push(format!("|win|{name}"));
                }
                None => lines.push("|tie".into()),
            },
            EventKind::Message(m) => {
                if !started {
                    // Read from mid-battle: no preview came first.
                    lines.push("|start".into());
                    started = true;
                }
                state.apply(e);
                let before = lines.len();
                message_lines(&state, &end, m, &mut last_target, &mut lines);
                match m {
                    Message::UsedMove { mon, .. } => {
                        let foe = mon.side.other();
                        hit_end[slot(foe)] = Some(lines.len());
                        last_attacked = Some(foe);
                    }
                    Message::Effective { target, .. } | Message::CriticalHit { target } => {
                        let side = target.as_ref().map(|t| t.side).or(last_attacked);
                        if let Some(side) = side
                            && hit_end[slot(side)] == Some(before)
                        {
                            hit_end[slot(side)] = Some(lines.len());
                        }
                    }
                    _ => {}
                }
                continue;
            }
        }
        state.apply(e);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// In singles a move can only go at the one foe on the field. Doubles
/// messages don't say the target, so it stays blank there.
fn foe(state: &BattleState, side: Side) -> Option<String> {
    if state.format == Some(Format::Doubles) {
        return None;
    }
    let foes = state.side(side.other());
    let i = foes.active[0]?;
    let m = &foes.team[i];
    let shown = m.nickname.clone().unwrap_or_else(|| {
        let base = m.name.split('-').next().unwrap_or(&m.name);
        display(base)
    });
    Some(ident(state, side.other(), &shown))
}

fn message_lines(
    state: &BattleState,
    end: &BattleState,
    m: &Message,
    last_target: &mut Option<String>,
    out: &mut Vec<String>,
) {
    let id = |mon: &Mon| ident(state, mon.side, &mon.name);
    let target = |t: &Option<Mon>, last: &Option<String>| {
        t.as_ref()
            .map(id)
            .or_else(|| last.clone())
            .unwrap_or_default()
    };
    match m {
        Message::SentOut { side, mons, .. } => {
            for name in mons {
                let hp = state
                    .mon(*side, name)
                    .and_then(|m| m.hp)
                    .map_or("100/100".into(), hp_text);
                // A nickname stays the name; the species, known by the end
                // of the battle, goes in the details as Showdown expects.
                let species = end
                    .mon(*side, name)
                    .map_or_else(|| name.clone(), |m| display(&m.name));
                out.push(format!(
                    "|switch|{}|{species}, L50|{hp}",
                    ident(state, *side, name)
                ));
            }
        }
        Message::UsedMove { mon, name } => {
            *last_target = foe(state, mon.side);
            out.push(format!(
                "|move|{}|{name}|{}",
                id(mon),
                last_target.clone().unwrap_or_default()
            ));
        }
        Message::Fainted { mon } => out.push(format!("|faint|{}", id(mon))),
        Message::Effective { kind, .. } => {
            let tag = match kind {
                Effectiveness::Super => "-supereffective",
                Effectiveness::NotVery => "-resisted",
                Effectiveness::None => "-immune",
            };
            out.push(format!("|{tag}|{}", target(target_mon(m), last_target)));
        }
        Message::CriticalHit { .. } => {
            out.push(format!("|-crit|{}", target(target_mon(m), last_target)));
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

/// A standalone page that plays the battle in Showdown's own replay viewer,
/// the same layout Showdown uses for downloaded replays. The viewer and its
/// sprites load from Showdown when the page is opened; nothing is bundled.
pub fn html_replay(events: &[Event], you: &str) -> String {
    let state = BattleState::from_events(events);
    let title = format!(
        "{you} vs. {}",
        state.opponent.trainer.as_deref().unwrap_or("Opponent")
    );
    // The log sits inside a script tag: a closing tag in a name would end it.
    let log = showdown_log(events, you).replace("</", "<\\/");
    format!(
        "<!DOCTYPE html>\n<meta charset=\"utf-8\" />\n<title>{}</title>\n\
<div class=\"wrapper replay-wrapper\" style=\"max-width:1180px;margin:0 auto\">\n\
<div class=\"battle\"></div><div class=\"battle-log\"></div>\
<div class=\"replay-controls\"></div><div class=\"replay-controls-2\"></div>\n\
<script type=\"text/plain\" class=\"battle-log-data\">{log}</script>\n</div>\n\
<script src=\"https://play.pokemonshowdown.com/js/replay-embed.js\"></script>\n",
        escape_html(&title)
    )
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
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
        assert_eq!(
            lines[..4],
            [
                "|player|p1|Me|",
                "|player|p2|Rin|",
                "|gametype|doubles",
                "|gen|9"
            ]
        );
        assert!(lines.contains(&"|switch|p2a: Incineroar|Incineroar, L50|100/100"));
        assert!(lines.contains(&"|switch|p2b: Raichu|Raichu, L50|100/100"));
        assert!(lines.contains(&"|switch|p1b: Maushold|Maushold, L50|100/100"));
        assert!(lines.contains(&"|turn|1"));
        // Doubles messages don't name the target.
        // Doubles messages don't name the target.
        assert!(lines.contains(&"|move|p2b: Raichu|Fake Out|"));
        assert!(lines.contains(&"|-unboost|p1a: Pawmot|atk|1"));
        assert!(lines.contains(&"|-unboost|p1b: Maushold|atk|1"));
        assert!(lines.contains(&"|-damage|p2a: Incineroar|52/100"));
        assert!(lines.contains(&"|faint|p2a: Incineroar"));
        assert_eq!(*lines.last().unwrap(), "|win|Me");
    }

    #[test]
    fn singles_moves_and_effects_name_the_foe() {
        let events = vec![
            ev(
                0,
                EventKind::Preview {
                    format: Format::Singles,
                    opponents: vec![Some("tatsugiri-droopy".into())],
                },
                None,
            ),
            msg(0, "Teo sent out Tatsugiri!"),
            msg(0, "Go! Metagross!"),
            ev(1, EventKind::TurnStarted, None),
            msg(1, "Metagross used Meteor Mash!"),
            msg(1, "It's not very effective..."),
        ];
        let log = showdown_log(&events, "Me");
        assert!(log.contains("|poke|p2|Tatsugiri-Droopy, L50|"));
        assert!(log.contains(
            "|move|p1a: Metagross|Meteor Mash|p2a: Tatsugiri\n|-resisted|p2a: Tatsugiri\n"
        ));
    }

    #[test]
    fn nicknames_keep_their_name_and_show_their_species() {
        let at = |turn, side: Option<Side>, kind| Event {
            turn,
            time_ms: 0,
            side,
            kind,
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        };
        let msg =
            |turn, text: &str| at(turn, None, EventKind::Message(crate::message::parse(text)));
        let events = [
            at(
                0,
                None,
                EventKind::Preview {
                    format: Format::Singles,
                    opponents: vec![Some("charizard".into())],
                },
            ),
            msg(0, "Teo sent out Pikachu!"),
            msg(1, "The opposing Pikachu used Heat Wave!"),
            at(
                1,
                Some(Side::Opponent),
                EventKind::Identified {
                    mon: "Pikachu".into(),
                    species: "charizard".into(),
                },
            ),
        ];
        let log = showdown_log(&events, "Rin");
        assert!(
            log.contains("|switch|p2a: Pikachu|Charizard, L50|100/100"),
            "{log}"
        );
        assert!(log.contains("|move|p2a: Pikachu|Heat Wave|"), "{log}");
    }

    #[test]
    fn late_health_readings_go_after_the_hit() {
        let hp = |turn, mon: &str, p| {
            ev(
                turn,
                EventKind::Hp {
                    mon: mon.into(),
                    hp: Hp::Percent(p),
                },
                Some(Side::Opponent),
            )
        };
        let events = vec![
            msg(0, "Teo sent out Regidrago!"),
            msg(0, "Go! Pawmot!"),
            hp(0, "Regidrago", 100),
            ev(1, EventKind::TurnStarted, None),
            msg(1, "Pawmot used Ice Punch!"),
            msg(1, "It's super effective!"),
            msg(1, "The opposing Regidrago used Dragon Energy!"),
            hp(1, "Regidrago", 12),
        ];
        let log = showdown_log(&events, "Me");
        assert!(log.contains(
            "|move|p1a: Pawmot|Ice Punch|p2a: Regidrago\n|-supereffective|p2a: Regidrago\n\
             |-damage|p2a: Regidrago|12/100\n|move|p2a: Regidrago|Dragon Energy|"
        ));
    }

    #[test]
    fn html_replay_wraps_the_log() {
        let html = html_replay(&battle(), "Me <3");
        assert!(html.contains("<title>Me &lt;3 vs. Rin</title>"));
        assert!(html.contains("class=\"battle-log-data\">|player|p1|Me <3|"));
        assert!(html.contains("replay-embed.js"));
        let sneaky = html_replay(&battle(), "</script>");
        assert_eq!(sneaky.matches("</script>").count(), 2);
    }

    #[test]
    fn plain_summary() {
        let text = summary(&battle());
        assert!(text.starts_with("Won against Rin (doubles, 1 turn)"));
        assert!(text.contains("They brought: Incineroar, Raichu"));
        assert!(text.contains("Turn 1: The opposing Raichu used Fake Out!"));
    }
}
