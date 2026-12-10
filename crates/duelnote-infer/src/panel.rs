//! The live calc panel as plain data: your options against each target, and
//! what their likely moves do to you. The UI draws this; it never calls the
//! calculator itself.

use duelnote_battle::{
    event::{Format, Hp, Side},
    message::{Status, Terrain, Weather},
    names,
    state::{BattleState, MonState},
    team::TeamMember,
};
use duelnote_calc::{CalcError, CalcField, CalcMon, CalcRequest, CalcResult, Calculator};

use crate::{Evidence, Prediction, STAT_KEYS, SetBook, predict};

/// How many of their likely moves to show.
const THREATS: usize = 4;

/// One of your moves into one target.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetOdds {
    pub target: String,
    /// Damage as a fraction of the target's maximum HP.
    pub low: f32,
    pub high: f32,
    /// The target's current health, 0 to 1, when known.
    pub health: Option<f32>,
    /// Chance this hit knocks the target out from its current health.
    pub ko_chance: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MoveOption {
    pub name: String,
    pub targets: Vec<TargetOdds>,
    pub verdict: String,
    /// Does no damage (a status move, or nothing it can hit).
    pub idle: bool,
    pub best: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Threat {
    pub name: String,
    pub attacker: String,
    /// Used in this battle already.
    pub seen: bool,
    /// How likely it is they have it, 0 to 1.
    pub chance: f64,
    /// Into your battler, as a fraction of its maximum HP.
    pub low: f32,
    pub high: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Panel {
    pub options: Vec<MoveOption>,
    pub threats: Vec<Threat>,
}

/// Builds the panel for your battler in `slot`.
pub fn panel(
    state: &BattleState,
    team: &[TeamMember],
    book: &SetBook,
    calc: &Calculator,
    slot: usize,
) -> Result<Panel, CalcError> {
    let Some(own) = state
        .own
        .active
        .get(slot)
        .copied()
        .flatten()
        .map(|i| &state.own.team[i])
    else {
        return Ok(Panel::default());
    };
    let Some(member) =
        names::closest(&own.name, team.iter().map(|m| m.species.as_str())).map(|i| &team[i])
    else {
        return Ok(Panel::default());
    };
    let mine = with_battle(member_mon(member), own);
    let field = field(state);
    let foes: Vec<(&MonState, Prediction)> = state
        .opponent
        .active
        .iter()
        .flatten()
        .map(|&i| &state.opponent.team[i])
        .filter(|m| !m.fainted)
        .map(|m| {
            let p = predict(book.candidates(&m.name), &evidence(state, m), None)?;
            Ok((m, p))
        })
        .collect::<Result<_, CalcError>>()?;

    // Your moves into each target.
    let mut requests = Vec::new();
    for mv in &member.moves {
        for (foe, prediction) in &foes {
            requests.push(CalcRequest {
                attacker: mine.clone(),
                defender: with_battle(likely_mon(foe, prediction), foe),
                move_name: mv.clone(),
                crit: false,
                field: field.clone(),
            });
        }
    }
    // Their likely moves into you.
    let mut threat_list = Vec::new();
    for (foe, prediction) in &foes {
        let seen: Vec<&String> = foe.moves.iter().collect();
        let mut likely: Vec<(String, f64, bool)> =
            seen.iter().map(|m| ((*m).clone(), 1., true)).collect();
        for (mv, chance) in prediction.moves() {
            if likely.len() >= THREATS {
                break;
            }
            if !likely
                .iter()
                .any(|(m, ..)| names::similarity(m, &mv) >= 0.85)
            {
                likely.push((mv, chance, false));
            }
        }
        for (mv, chance, seen) in likely {
            requests.push(CalcRequest {
                attacker: with_battle(likely_mon(foe, prediction), foe),
                defender: mine.clone(),
                move_name: mv.clone(),
                crit: false,
                field: field.clone(),
            });
            threat_list.push((foe.name.clone(), mv, chance, seen));
        }
    }

    let mut results = calc.calculate_many(requests)?.into_iter();
    let mut options = Vec::new();
    for mv in &member.moves {
        let mut targets = Vec::new();
        for (foe, _) in &foes {
            let Some(Ok(r)) = results.next() else {
                continue;
            };
            targets.push(odds(&foe.name, &r));
        }
        let idle = targets.iter().all(|t| t.high <= 0.);
        options.push(MoveOption {
            name: mv.clone(),
            verdict: verdict(&targets),
            targets,
            idle,
            best: false,
        });
    }
    let score = |o: &MoveOption| {
        o.targets
            .iter()
            .map(|t| (t.ko_chance, (t.low + t.high) / 2.))
            .fold((0f32, 0f32), |a, b| (a.0.max(b.0), a.1.max(b.1)))
    };
    if let Some(best) = options
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.idle)
        .max_by(|a, b| {
            score(a.1)
                .partial_cmp(&score(b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _)| i)
    {
        options[best].best = true;
    }

    let threats = threat_list
        .into_iter()
        .filter_map(|(attacker, name, chance, seen)| {
            let r = results.next()?.ok()?;
            let max_hp = f32::from(r.defender_max_hp.max(1));
            Some(Threat {
                name,
                attacker,
                seen,
                chance,
                low: f32::from(r.min()) / max_hp,
                high: f32::from(r.max()) / max_hp,
            })
        })
        .collect();
    Ok(Panel { options, threats })
}

fn odds(target: &str, r: &CalcResult) -> TargetOdds {
    let max_hp = f32::from(r.defender_max_hp.max(1));
    let kos = r
        .rolls
        .iter()
        .filter(|&&d| d >= r.defender_hp && d > 0)
        .count();
    TargetOdds {
        target: target.to_string(),
        low: f32::from(r.min()) / max_hp,
        high: f32::from(r.max()) / max_hp,
        health: Some(f32::from(r.defender_hp) / max_hp),
        ko_chance: kos as f32 / r.rolls.len().max(1) as f32,
    }
}

/// One line on what the move does to its best target.
fn verdict(targets: &[TargetOdds]) -> String {
    let Some(t) = targets.iter().max_by(|a, b| {
        (a.ko_chance, a.high)
            .partial_cmp(&(b.ko_chance, b.high))
            .unwrap_or(std::cmp::Ordering::Equal)
    }) else {
        return "No target".into();
    };
    if t.high <= 0. {
        return "No damage".into();
    }
    if t.ko_chance >= 1. {
        return "Knocks out".into();
    }
    if t.ko_chance > 0. {
        return format!("Knocks out {:.0}% of the time", t.ko_chance * 100.);
    }
    let health = t.health.unwrap_or(1.);
    let hits = (health / ((t.low + t.high) / 2.)).ceil() as u32;
    match hits {
        2 => "Two hits to finish".into(),
        3 => "Three hits to finish".into(),
        n => format!("{n} hits to finish"),
    }
}

/// What the battle has shown about one opposing battler, for prediction.
pub fn evidence(state: &BattleState, mon: &MonState) -> Evidence {
    Evidence {
        format: state.format,
        moves: mon.moves.clone(),
        item: mon.item.clone(),
        ..Evidence::default()
    }
}

pub(crate) fn member_mon(m: &TeamMember) -> CalcMon {
    CalcMon {
        species: m.species.clone(),
        nature: m.nature.clone(),
        sps: STAT_KEYS
            .iter()
            .zip(m.sps)
            .filter(|(_, v)| *v > 0)
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
        item: m.item.clone(),
        ability: m.ability.clone(),
        ..CalcMon::default()
    }
}

/// Their most likely set, or the bare species when no sets are known.
fn likely_mon(mon: &MonState, prediction: &Prediction) -> CalcMon {
    match prediction.sets.first() {
        Some((set, _)) => set.calc_mon(),
        None => CalcMon {
            species: mon.name.clone(),
            ..CalcMon::default()
        },
    }
}

/// Adds what the battle has shown: health, stat stages, status, item, Mega.
fn with_battle(mut calc: CalcMon, mon: &MonState) -> CalcMon {
    match mon.hp {
        Some(Hp::Exact { current, .. }) => calc.hp = Some(current),
        Some(Hp::Percent(p)) => calc.hp_percent = Some(p),
        None => {}
    }
    for (stat, stage) in &mon.stages {
        if let Some(key) = stat_key(stat) {
            calc.boosts.insert(key.to_string(), *stage);
        }
    }
    calc.status = status_code(mon.status).to_string();
    if let Some(item) = &mon.item {
        calc.item = Some(item.clone());
    }
    if let Some(form) = &mon.mega {
        // "Mega Latios" -> "Latios-Mega", as the calculator names forms.
        let base = form.trim_start_matches("Mega ").replace(' ', "-");
        calc.species = format!("{}-Mega", default_form(&base));
    }
    calc
}

/// Species whose Mega the calculator only knows per form: the game's Mega
/// message names the base species, so the default form stands in.
fn default_form(base: &str) -> &str {
    match base {
        "Tatsugiri" => "Tatsugiri-Curly",
        "Meowstic" => "Meowstic-M",
        other => other,
    }
}

fn stat_key(stat: &str) -> Option<&'static str> {
    match stat {
        "Attack" => Some("atk"),
        "Defense" => Some("def"),
        "Sp. Atk" => Some("spa"),
        "Sp. Def" => Some("spd"),
        "Speed" => Some("spe"),
        _ => None,
    }
}

fn status_code(status: Option<Status>) -> &'static str {
    match status {
        Some(Status::Burn) => "brn",
        Some(Status::Paralysis) => "par",
        Some(Status::Poison) => "psn",
        Some(Status::BadPoison) => "tox",
        Some(Status::Sleep) => "slp",
        Some(Status::Freeze) => "frz",
        Some(Status::Confusion) | None => "",
    }
}

fn field(state: &BattleState) -> CalcField {
    CalcField {
        doubles: state.format == Some(Format::Doubles),
        weather: state.field.weather.map(|w| {
            match w {
                Weather::Rain => "Rain",
                Weather::Sun => "Sun",
                Weather::Sand => "Sand",
                Weather::Snow => "Snow",
            }
            .to_string()
        }),
        terrain: state.field.terrain.map(|t| {
            match t {
                Terrain::Electric => "Electric",
                Terrain::Grassy => "Grassy",
                Terrain::Misty => "Misty",
                Terrain::Psychic => "Psychic",
            }
            .to_string()
        }),
        trick_room: state.field.trick_room,
        attacker_tailwind: state.side(Side::Own).tailwind,
        defender_tailwind: state.side(Side::Opponent).tailwind,
        ..CalcField::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duelnote_battle::{
        event::{Event, EventKind},
        message::parse,
        team::parse_team,
    };

    const TEAM: &str = "\
Garchomp @ Life Orb
Ability: Rough Skin
SPs: 2 HP / 32 Atk / 32 Spe
Jolly Nature
- Earthquake
- Dragon Claw
- Rock Slide
- Protect
";

    const SETS: &str = r#"{
  "Incineroar": {
    "BSS Bulky": {"ability":"Intimidate","item":"Sitrus Berry","nature":"Careful","sps":{"hp":32,"sd":32,"df":2},"moves":["Fake Out","Flare Blitz","Knock Off","Parting Shot"]}
  }
}"#;

    fn event(kind: EventKind, side: Option<Side>) -> Event {
        Event {
            turn: 1,
            time_ms: 0,
            side,
            kind,
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        }
    }

    #[test]
    fn megas_known_only_per_form_get_the_default_form() {
        let mon = |form: &str| MonState {
            name: "x".into(),
            mega: Some(form.into()),
            ..MonState::default()
        };
        let species = |form| with_battle(CalcMon::default(), &mon(form)).species;
        assert_eq!(species("Mega Tatsugiri"), "Tatsugiri-Curly-Mega");
        assert_eq!(species("Mega Meowstic"), "Meowstic-M-Mega");
        assert_eq!(species("Mega Latios"), "Latios-Mega");
    }

    #[test]
    fn options_and_threats_from_a_battle() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let team = parse_team(TEAM).unwrap();
        let book = SetBook::from_published(SETS).unwrap();
        let mut events = vec![
            event(
                EventKind::Preview {
                    format: Format::Singles,
                    opponents: vec![],
                },
                None,
            ),
            event(
                EventKind::Message(parse("Rival sent out Incineroar!")),
                None,
            ),
            event(EventKind::Message(parse("Go! Garchomp!")), None),
            event(
                EventKind::Message(parse("The opposing Incineroar used Flare Blitz!")),
                None,
            ),
            event(EventKind::Message(parse("Garchomp's Attack fell!")), None),
        ];
        events.push(event(
            EventKind::Hp {
                mon: "Incineroar".into(),
                hp: Hp::Percent(40),
            },
            Some(Side::Opponent),
        ));
        let state = BattleState::from_events(&events);
        let p = panel(&state, &team, &book, &calc, 0).unwrap();

        assert_eq!(p.options.len(), 4);
        let eq = &p.options[0];
        assert_eq!(eq.targets[0].target, "Incineroar");
        assert!(eq.targets[0].health.unwrap() > 0.39 && eq.targets[0].health.unwrap() < 0.41);
        let protect = p.options.iter().find(|o| o.name == "Protect").unwrap();
        assert!(protect.idle && !protect.best);
        assert_eq!(p.options.iter().filter(|o| o.best).count(), 1);
        assert!(p.options.iter().find(|o| o.best).unwrap().name == "Earthquake");

        // Flare Blitz was seen; the rest come from the predicted set.
        assert_eq!(p.threats.len(), 4);
        assert!(p.threats[0].seen && p.threats[0].name == "Flare Blitz");
        assert!(p.threats[1..].iter().all(|t| !t.seen));
        let blitz = &p.threats[0];
        assert!(blitz.high > blitz.low && blitz.high < 1.);

        // The Attack drop is passed on: Earthquake does less than at +0.
        let mut plain = state.clone();
        let chomp = plain.own.find("Garchomp").unwrap();
        plain.own.team[chomp].stages.clear();
        let plain = panel(&plain, &team, &book, &calc, 0).unwrap();
        assert!(plain.options[0].targets[0].high > eq.targets[0].high);
    }
}
