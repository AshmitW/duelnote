//! Speed tiers at team preview: everyone on both teams in Speed order. Yours
//! are exact from your team; theirs are ranges over the sets they likely
//! run, with a second entry when one of those sets holds a Choice Scarf.

use duelnote_battle::team::TeamMember;
use duelnote_calc::{CalcError, CalcField, CalcMon, CalcRequest, Calculator};

use crate::{SetBook, panel::member_mon, same};

/// One line of the speed spine.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeedEntry {
    pub yours: bool,
    pub name: String,
    /// Speed before stages and field effects; equal for an exact value.
    pub low: u16,
    pub high: u16,
    /// Holding (yours) or maybe holding (theirs) a Choice Scarf, already applied.
    pub scarf: bool,
    /// Theirs: only if they hold the Scarf.
    pub maybe: bool,
}

/// Spreads covering everything a battler could run, when no sets are known:
/// no Speed with a lowering nature, and full Speed with a raising one.
fn extremes(species: &str) -> [CalcMon; 2] {
    let mon = |nature: &str, spe: u16| CalcMon {
        species: species.to_string(),
        nature: Some(nature.into()),
        sps: if spe > 0 {
            [("spe".to_string(), spe)].into()
        } else {
            Default::default()
        },
        ..CalcMon::default()
    };
    [mon("Brave", 0), mon("Jolly", 32)]
}

fn speeds(calc: &Calculator, mons: &[CalcMon]) -> Result<Vec<Option<u16>>, CalcError> {
    let requests = mons
        .iter()
        .map(|m| CalcRequest {
            attacker: m.clone(),
            defender: m.clone(),
            // Any move will do: only the Speed stat is read back.
            move_name: "Protect".into(),
            crit: false,
            field: CalcField::default(),
        })
        .collect();
    Ok(calc
        .calculate_many(requests)?
        .into_iter()
        .map(|r| r.ok().map(|r| r.attacker_speed))
        .collect())
}

fn scarfed(speed: u16) -> u16 {
    (u32::from(speed) * 3 / 2) as u16
}

fn is_scarf(item: Option<&str>) -> bool {
    item.is_some_and(|i| same(i, "Choice Scarf"))
}

/// Both teams in Speed order, fastest first.
pub fn speed_tiers(
    yours: &[TeamMember],
    theirs: &[String],
    book: &SetBook,
    calc: &Calculator,
) -> Result<Vec<SpeedEntry>, CalcError> {
    let mut entries = Vec::new();
    let own: Vec<CalcMon> = yours.iter().map(member_mon).collect();
    for (m, speed) in yours.iter().zip(speeds(calc, &own)?) {
        let Some(speed) = speed else { continue };
        let scarf = is_scarf(m.item.as_deref());
        let speed = if scarf { scarfed(speed) } else { speed };
        entries.push(SpeedEntry {
            yours: true,
            name: m.species.clone(),
            low: speed,
            high: speed,
            scarf,
            maybe: false,
        });
    }
    for name in theirs {
        let sets = book.candidates(name);
        let mons: Vec<CalcMon> = if sets.is_empty() {
            extremes(name).to_vec()
        } else {
            sets.iter().map(|s| s.calc_mon()).collect()
        };
        let values = speeds(calc, &mons)?;
        let found: Vec<u16> = values.iter().flatten().copied().collect();
        let (Some(&low), Some(&high)) = (found.iter().min(), found.iter().max()) else {
            continue;
        };
        entries.push(SpeedEntry {
            yours: false,
            name: name.clone(),
            low,
            high,
            scarf: false,
            maybe: false,
        });
        // The fastest set holding a Scarf, as its own outlined entry.
        let fastest_scarf = sets
            .iter()
            .zip(&values)
            .filter(|(s, _)| is_scarf(s.item.as_deref()))
            .filter_map(|(_, v)| *v)
            .max();
        if let Some(v) = fastest_scarf {
            let v = scarfed(v);
            entries.push(SpeedEntry {
                yours: false,
                name: name.clone(),
                low: v,
                high: v,
                scarf: true,
                maybe: true,
            });
        }
    }
    entries.sort_by(|a, b| b.high.cmp(&a.high).then(b.yours.cmp(&a.yours)));
    Ok(entries)
}

/// A speed stage's multiplier: +1 is 1.5x, -1 is 2/3.
fn stage(s: i8) -> f32 {
    if s >= 0 {
        (2. + f32::from(s)) / 2.
    } else {
        2. / (2. - f32::from(s))
    }
}

/// A battler on the field: Speed as a range, before the field.
struct Mover {
    name: String,
    yours: bool,
    low: f32,
    high: f32,
}

/// While Tailwind or Trick Room is up and changes who moves first: a short
/// line saying so, such as "Trick Room: Kingambit moves first".
pub fn speed_cue(
    state: &duelnote_battle::state::BattleState,
    team: &[TeamMember],
    book: &SetBook,
    calc: &Calculator,
) -> Option<String> {
    use duelnote_battle::{message::Status, names};
    let tailwind = [state.own.tailwind, state.opponent.tailwind];
    if !state.field.trick_room && !tailwind.contains(&true) {
        return None;
    }
    fn active(side: &duelnote_battle::state::SideState) -> Vec<&duelnote_battle::state::MonState> {
        side.active
            .iter()
            .flatten()
            .map(|&i| &side.team[i])
            .filter(|m| !m.fainted)
            .collect()
    }
    let own = active(&state.own);
    let theirs = active(&state.opponent);
    let mine: Vec<TeamMember> = own
        .iter()
        .filter_map(|m| {
            names::closest(&m.name, team.iter().map(|t| t.species.as_str()))
                .map(|i| team[i].clone())
        })
        .collect();
    let their_names: Vec<String> = theirs.iter().map(|m| m.name.clone()).collect();
    let tiers = speed_tiers(&mine, &their_names, book, calc).ok()?;
    let mut movers = Vec::new();
    for (mons, yours) in [(&own, true), (&theirs, false)] {
        for m in mons.iter() {
            let Some(e) = tiers
                .iter()
                .find(|e| e.yours == yours && !e.maybe && names::same_mon(&m.name, &e.name))
            else {
                continue;
            };
            let mut mult = stage(m.stages.get("Speed").copied().unwrap_or(0));
            if m.status == Some(Status::Paralysis) {
                mult *= 0.5;
            }
            movers.push(Mover {
                name: names::display(&m.name),
                yours,
                low: f32::from(e.low) * mult,
                high: f32::from(e.high) * mult,
            });
        }
    }
    // The first mover, if it's clear: faster than everyone's best case
    // (slower, under Trick Room).
    let first = |field: bool| -> Option<&Mover> {
        let speed = |m: &Mover, v: f32| {
            let doubled = field && tailwind[usize::from(!m.yours)];
            if doubled { v * 2. } else { v }
        };
        let trick_room = field && state.field.trick_room;
        movers.iter().find(|m| {
            movers.iter().filter(|o| !std::ptr::eq(*o, *m)).all(|o| {
                if trick_room {
                    speed(m, m.high) < speed(o, o.low)
                } else {
                    speed(m, m.low) > speed(o, o.high)
                }
            })
        })
    };
    let now = first(true)?;
    if first(false).is_some_and(|before| before.name == now.name && before.yours == now.yours) {
        return None;
    }
    let cause = if state.field.trick_room {
        "Trick Room".to_string()
    } else if tailwind[0] && tailwind[1] {
        "Tailwind".to_string()
    } else if tailwind[0] {
        "Your Tailwind".to_string()
    } else {
        "Their Tailwind".to_string()
    };
    Some(format!("{cause}: {} moves first", now.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use duelnote_battle::team::parse_team;

    #[test]
    fn trick_room_turns_the_order_round() {
        use duelnote_battle::{
            event::{Event, EventKind},
            message::parse,
            state::BattleState,
        };
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let team = parse_team("Torkoal @ Charcoal\nQuiet Nature\n- Eruption").unwrap();
        let ev = |text: &str| Event {
            turn: 1,
            time_ms: 0,
            side: None,
            kind: EventKind::Message(parse(text)),
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        };
        let mut events = vec![ev("Rin sent out Raichu!"), ev("Go! Torkoal!")];
        let book = SetBook::default();
        let state = BattleState::from_events(&events);
        assert_eq!(speed_cue(&state, &team, &book, &calc), None, "nothing up");
        events.push(ev("Torkoal twisted the dimensions!"));
        let state = BattleState::from_events(&events);
        assert_eq!(
            speed_cue(&state, &team, &book, &calc).as_deref(),
            Some("Trick Room: Torkoal moves first")
        );
    }

    #[test]
    fn tiers_from_the_real_calculator() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let yours = parse_team(
            "Garchomp @ Choice Scarf\nJolly Nature\nSPs: 32 Spe\n- Earthquake\n\nIncineroar\nBrave Nature\n- Fake Out",
        )
        .unwrap();
        let book = SetBook::default();
        let tiers = speed_tiers(&yours, &["Raichu".into()], &book, &calc).unwrap();
        let garchomp = tiers.iter().find(|e| e.name == "Garchomp").unwrap();
        assert_eq!(
            (garchomp.high, garchomp.scarf),
            (253, true),
            "169 with a Scarf"
        );
        let raichu = tiers.iter().find(|e| e.name == "Raichu").unwrap();
        assert!(raichu.low < raichu.high, "no sets: the whole range");
        assert!(tiers.windows(2).all(|w| w[0].high >= w[1].high));
        assert!(!tiers.iter().any(|e| e.maybe), "no sets, so no Scarf guess");
    }
}
