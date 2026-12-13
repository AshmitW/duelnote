//! The live calc panel as plain data: your options against each target, and
//! what their likely moves do to you. The UI draws this; it never calls the
//! calculator itself.

use duelnote_battle::{
    event::{Format, Hp, Side},
    message::{Screen, Status, Terrain, Weather},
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
    /// Secondary damage range if this un-Mega'd opponent Mega Evolves.
    pub if_mega: Option<(f32, f32)>,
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
    /// Your battler these options are for.
    pub name: String,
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
    let own_field = field_for(state, Side::Own);
    let opp_field = field_for(state, Side::Opponent);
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

    // Your moves into each target, once per set they plausibly run, so the
    // range narrows as the battle rules sets out.
    let opp_already_mega = state
        .opponent
        .team
        .iter()
        .any(|m| m.mega.is_some() && !names::same_mon(&m.name, "Ditto"));
    let mut requests = Vec::new();
    let mut weights: Vec<Vec<f64>> = Vec::new();
    let mut mega_defs: Vec<Option<CalcMon>> = Vec::new();
    for (foe, prediction) in &foes {
        let sets = plausible(prediction);
        let mons: Vec<(CalcMon, f64)> = if sets.is_empty() {
            vec![(with_battle(likely_mon(foe, prediction), foe), 1.)]
        } else {
            sets.iter()
                .map(|(set, p)| (with_battle(set.calc_mon(), foe), *p))
                .collect()
        };
        weights.push(mons.iter().map(|m| m.1).collect());
        mega_defs.push(potential_mega_defender(
            foe,
            &sets,
            prediction,
            opp_already_mega,
        ));
        for mv in &member.moves {
            for (defender, _) in &mons {
                requests.push(CalcRequest {
                    attacker: mine.clone(),
                    defender: defender.clone(),
                    move_name: mv.clone(),
                    crit: false,
                    field: own_field.clone(),
                });
            }
        }
    }
    // Optional "if Mega" defender calcs for un-Mega'd opponents holding a plausible Mega Stone.
    let mut mega_slots: Vec<(usize, usize)> = Vec::new();
    for (foe_idx, mega_def) in mega_defs.iter().enumerate() {
        let Some(defender) = mega_def else { continue };
        for (mv_idx, mv) in member.moves.iter().enumerate() {
            requests.push(CalcRequest {
                attacker: mine.clone(),
                defender: defender.clone(),
                move_name: mv.clone(),
                crit: false,
                field: own_field.clone(),
            });
            mega_slots.push((mv_idx, foe_idx));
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
                field: opp_field.clone(),
            });
            threat_list.push((foe.name.clone(), mv, chance, seen));
        }
    }

    let mut results = calc.calculate_many(requests)?.into_iter();
    // Results come foe by foe, move by move, set by set.
    let mut by_move: Vec<Vec<TargetOdds>> = vec![Vec::new(); member.moves.len()];
    for ((foe, _), set_weights) in foes.iter().zip(&weights) {
        for targets in by_move.iter_mut() {
            let rows: Vec<(TargetOdds, f64)> = set_weights
                .iter()
                .filter_map(|w| match results.next() {
                    Some(Ok(r)) => Some((odds(&foe.name, &r), *w)),
                    _ => None,
                })
                .collect();
            if let Some(t) = combine(&rows) {
                targets.push(t);
            }
        }
    }
    for (mv_idx, foe_idx) in mega_slots {
        if let Some(Ok(r)) = results.next()
            && let Some(target) = by_move.get_mut(mv_idx).and_then(|v| v.get_mut(foe_idx))
        {
            let max_hp = f32::from(r.defender_max_hp.max(1));
            let mlo = f32::from(r.min()) / max_hp;
            let mhi = f32::from(r.max()) / max_hp;
            let meaningful = (target.high > 0. || mhi > 0.)
                && ((mlo - target.low).abs() >= 0.03 || (mhi - target.high).abs() >= 0.03);
            if meaningful {
                target.if_mega = Some((mlo, mhi));
            }
        }
    }
    let fake_out_possible = foes.iter().any(|(foe, prediction)| {
        let fresh_entry =
            foe.entered_turn == state.turn || (state.turn <= 1 && foe.entered_turn == 0);
        if !fresh_entry {
            return false;
        }
        foe.moves.iter().any(|m| names::same_mon(m, "Fake Out"))
            || prediction
                .moves()
                .iter()
                .any(|(m, c)| names::same_mon(m, "Fake Out") && *c >= 0.25)
    });
    let mut options = Vec::new();
    for (mv, targets) in member.moves.iter().zip(by_move) {
        let idle = targets.iter().all(|t| t.high <= 0.);
        options.push(MoveOption {
            name: mv.clone(),
            verdict: helper_verdict(mv, &targets, state, fake_out_possible),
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
    Ok(Panel {
        name: own.name.clone(),
        options,
        threats,
    })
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
        if_mega: None,
    }
}

/// Deterministic helper verdicts appended where battle state guarantees them
/// (weather accuracy bypasses and Protect blocking likely Turn-1/switch-in Fake Out).
fn helper_verdict(
    move_name: &str,
    targets: &[TargetOdds],
    state: &BattleState,
    fake_out_possible: bool,
) -> String {
    let norm = names::normalize(move_name);
    if fake_out_possible
        && matches!(
            norm.as_str(),
            "protect"
                | "detect"
                | "spikyshield"
                | "kingsshield"
                | "banefulbunker"
                | "burningbulwark"
                | "silktrap"
        )
    {
        return "Blocks Fake Out this turn".into();
    }
    let mut base = verdict(targets);
    let weather_note = match (state.field.weather, norm.as_str()) {
        (
            Some(Weather::Rain),
            "hurricane" | "thunder" | "bleakwindstorm" | "wildboltstorm" | "sandsearstorm",
        ) => Some("can't miss in Rain"),
        (Some(Weather::Snow), "blizzard") => Some("can't miss in Snow"),
        _ => None,
    };
    if let Some(note) = weather_note {
        base = format!("{base} · {note}");
    }
    base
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

/// Sets at least this share as likely as the top set count towards a range.
const PLAUSIBLE: f64 = 0.25;
/// At most this many sets per target, most likely first.
const SETS: usize = 5;

/// The sets worth calculating against, with their probability.
fn plausible(prediction: &Prediction) -> Vec<(crate::CandidateSet, f64)> {
    let top = prediction.confidence();
    prediction
        .sets
        .iter()
        .filter(|(_, p)| *p >= top * PLAUSIBLE)
        .take(SETS)
        .cloned()
        .collect()
}

/// One target's odds over several sets: the widest range, the most likely
/// set's health, and the knock-out chance weighted by each set's probability.
fn combine(rows: &[(TargetOdds, f64)]) -> Option<TargetOdds> {
    let (first, _) = rows.first()?;
    let total: f64 = rows.iter().map(|r| r.1).sum::<f64>().max(f64::EPSILON);
    Some(TargetOdds {
        target: first.target.clone(),
        low: rows.iter().map(|r| r.0.low).fold(f32::MAX, f32::min),
        high: rows.iter().map(|r| r.0.high).fold(0., f32::max),
        health: first.health,
        ko_chance: (rows
            .iter()
            .map(|r| f64::from(r.0.ko_chance) * r.1)
            .sum::<f64>()
            / total) as f32,
        if_mega: None,
    })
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
        calc.species = mega_calc_species(form, mon.item.as_deref().or(calc.item.as_deref()));
    }
    if let Some(ty) = &mon.override_type {
        calc.types = vec![ty.clone()];
    }
    calc
}

/// Converts a game Mega form name ("Mega Latios", "Mega Raichu" + "Raichunite Y",
/// "Mega Charizard Y", "Mega Tatsugiri") to Smogon calc's species identifier.
pub fn mega_calc_species(form: &str, item: Option<&str>) -> String {
    let trimmed = form.trim();
    if trimmed.to_ascii_lowercase().contains("-mega") {
        return trimmed.to_string();
    }
    let rest = trimmed
        .strip_prefix("Mega ")
        .or_else(|| trimmed.strip_prefix("mega "))
        .unwrap_or(trimmed)
        .trim();
    let mut parts: Vec<&str> = rest.split_whitespace().collect();
    let form_suffix = parts
        .last()
        .copied()
        .filter(|p| matches!(*p, "X" | "Y" | "Z" | "x" | "y" | "z"))
        .map(|p| {
            parts.pop();
            p.to_ascii_uppercase()
        });
    let item_suffix = item.and_then(|it| {
        let last = it.split_whitespace().last()?;
        matches!(last, "X" | "Y" | "Z" | "x" | "y" | "z").then(|| last.to_ascii_uppercase())
    });
    let suffix = form_suffix.or(item_suffix);
    let base = names::display(&parts.join("-"));
    let base = default_form(&base);
    match suffix {
        Some(s) => format!("{base}-Mega-{s}"),
        None => format!("{base}-Mega"),
    }
}

fn is_mega_stone(item: &str) -> bool {
    let lower = item.trim().to_ascii_lowercase();
    if lower == "eviolite" {
        return false;
    }
    lower.ends_with("ite")
        || lower.ends_with("ite x")
        || lower.ends_with("ite y")
        || lower.ends_with("ite z")
}

/// Returns the Mega-Evolved defender `CalcMon` for an un-Mega'd opponent when
/// Mega Evolution is still legal for their side and a Mega Stone is plausible.
fn potential_mega_defender(
    foe: &MonState,
    sets: &[(crate::CandidateSet, f64)],
    prediction: &Prediction,
    opp_already_mega: bool,
) -> Option<CalcMon> {
    if opp_already_mega || foe.mega.is_some() {
        return None;
    }
    if let Some(revealed) = foe.item.as_deref()
        && !is_mega_stone(revealed)
    {
        return None;
    }
    let (base_calc, stone) = if let Some((set, _)) = sets
        .iter()
        .find(|(s, _)| s.item.as_deref().is_some_and(is_mega_stone))
    {
        (set.calc_mon(), set.item.clone()?)
    } else {
        let revealed = foe.item.as_deref().filter(|it| is_mega_stone(it))?;
        (likely_mon(foe, prediction), revealed.to_string())
    };
    let mut calc = with_battle(base_calc, foe);
    calc.species = mega_calc_species(&format!("Mega {}", foe.name), Some(&stone));
    calc.item = Some(stone);
    // Let the calculator pick the Mega form's own ability rather than carrying
    // over a base-form ability (e.g. Intimidate -> Tough Claws / Drought).
    calc.ability = None;
    Some(calc)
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

fn field_for(state: &BattleState, attacker: Side) -> CalcField {
    let defender = state.side(attacker.other());
    let has_screen = |want: Screen| defender.screens.iter().any(|(s, _)| *s == want);
    let veil = has_screen(Screen::AuroraVeil);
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
        attacker_tailwind: state.side(attacker).tailwind,
        defender_tailwind: defender.tailwind,
        reflect: veil || has_screen(Screen::Reflect),
        light_screen: veil || has_screen(Screen::LightScreen),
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
    fn ranges_narrow_as_sets_are_ruled_out() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let team = parse_team(TEAM).unwrap();
        let book = SetBook::from_published(
            r#"var SETDEX_CHAMPIONS = {
  "Incineroar": {
    "Bulky": {"ability":"Intimidate","item":"Sitrus Berry","nature":"Careful","sps":{"hp":32,"sd":32},"moves":["Fake Out","Flare Blitz","Knock Off","Parting Shot"]},
    "Frail": {"ability":"Intimidate","item":"Safety Goggles","nature":"Adamant","sps":{"at":32,"sp":32},"moves":["Fake Out","Flare Blitz","Knock Off","U-turn"]}
  }
};"#,
        )
        .unwrap();
        let mut events = vec![
            event(
                EventKind::Message(parse("Rival sent out Incineroar!")),
                None,
            ),
            event(EventKind::Message(parse("Go! Garchomp!")), None),
        ];
        let range = |events: &[Event]| {
            let state = BattleState::from_events(events);
            let p = panel(&state, &team, &book, &calc, 0).unwrap();
            let t = p.options[0].targets[0].clone();
            t.high - t.low
        };
        let both = range(&events);
        events.push(event(
            EventKind::Message(parse(
                "The opposing Incineroar restored a little HP using its Sitrus Berry!",
            )),
            None,
        ));
        let bulky_only = range(&events);
        assert!(bulky_only < both, "{bulky_only} should be under {both}");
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

        // Aurora Veil on opponent's side reduces Earthquake damage significantly.
        let mut veiled = state.clone();
        veiled.opponent.screens.push((Screen::AuroraVeil, 1));
        let veiled = panel(&veiled, &team, &book, &calc, 0).unwrap();
        assert!(
            veiled.options[0].targets[0].high < eq.targets[0].high * 0.75,
            "Aurora Veil should reduce incoming damage: veiled={} vs normal={}",
            veiled.options[0].targets[0].high,
            eq.targets[0].high
        );

        // Protean / Libero type override changes STAB (Garchomp becoming Rock boosts Rock Slide).
        let mut rock_chomp = state.clone();
        let idx = rock_chomp.own.find("Garchomp").unwrap();
        rock_chomp.own.team[idx].override_type = Some("Rock".into());
        let rock_panel = panel(&rock_chomp, &team, &book, &calc, 0).unwrap();
        let base_rs = p.options.iter().find(|o| o.name == "Rock Slide").unwrap();
        let rock_rs = rock_panel
            .options
            .iter()
            .find(|o| o.name == "Rock Slide")
            .unwrap();
        assert!(
            rock_rs.targets[0].high > base_rs.targets[0].high * 1.4,
            "Rock override should grant STAB on Rock Slide: {} vs {}",
            rock_rs.targets[0].high,
            base_rs.targets[0].high
        );
    }

    #[test]
    fn mega_calc_species_and_if_mega_rules() {
        assert_eq!(mega_calc_species("Mega Slowbro", None), "Slowbro-Mega");
        assert_eq!(
            mega_calc_species("Mega Charizard Y", None),
            "Charizard-Mega-Y"
        );
        assert_eq!(
            mega_calc_species("Mega Raichu", Some("Raichunite Y")),
            "Raichu-Mega-Y"
        );
        assert_eq!(
            mega_calc_species("Mega Garchomp", Some("Garchompite Z")),
            "Garchomp-Mega-Z"
        );
        assert_eq!(
            mega_calc_species("Mega Tatsugiri", Some("Tatsugirinite")),
            "Tatsugiri-Curly-Mega"
        );

        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let team = parse_team(TEAM).unwrap();
        let mega_sets = r#"{
  "Slowbro": {
    "VGC Mega": {"ability":"Regenerator","item":"Slowbronite","nature":"Bold","sps":{"hp":32,"df":32},"moves":["Scald","Slack Off","Calm Mind","Psychic"]}
  }
}"#;
        let book = SetBook::from_published(mega_sets).unwrap();
        let events = vec![
            event(
                EventKind::Preview {
                    format: Format::Doubles,
                    opponents: vec![Some("slowbro".into()), Some("staraptor".into())],
                },
                None,
            ),
            event(EventKind::Message(parse("Rival sent out Slowbro!")), None),
            event(EventKind::Message(parse("Go! Garchomp!")), None),
        ];
        let base_state = BattleState::from_events(&events);
        let p = panel(&base_state, &team, &book, &calc, 0).unwrap();
        let eq = p.options.iter().find(|o| o.name == "Earthquake").unwrap();
        let (mlo, mhi) = eq.targets[0]
            .if_mega
            .expect("un-Mega'd Slowbro with Slowbronite set should show if Mega");
        assert!(
            mhi < eq.targets[0].high,
            "Mega Slowbro's 180 Def should lower Earthquake damage: {mlo}..{mhi} vs {}",
            eq.targets[0].high
        );

        // Another opponent Mega Evolving suppresses if_mega for Slowbro.
        let mut other_mega = base_state.clone();
        let star = other_mega.opponent.find("Staraptor").unwrap();
        other_mega.opponent.team[star].mega = Some("Mega Staraptor".into());
        let p_blocked = panel(&other_mega, &team, &book, &calc, 0).unwrap();
        assert_eq!(
            p_blocked.options[0].targets[0].if_mega, None,
            "another opponent Mega Evolving must suppress if_mega"
        );

        // Ditto copying a Mega does NOT consume their Mega Evolution.
        let mut ditto_mega = base_state.clone();
        ditto_mega.opponent.team.push(MonState {
            name: "Ditto".into(),
            mega: Some("Mega Garchomp".into()),
            ..MonState::default()
        });
        let p_ditto = panel(&ditto_mega, &team, &book, &calc, 0).unwrap();
        assert!(
            p_ditto.options[0].targets[0].if_mega.is_some(),
            "Ditto's Mega must not suppress if_mega on real teammates"
        );

        // Revealing a non-Mega item suppresses if_mega.
        let mut non_mega_item = base_state.clone();
        let sb = non_mega_item.opponent.find("Slowbro").unwrap();
        non_mega_item.opponent.team[sb].item = Some("Leftovers".into());
        let p_item = panel(&non_mega_item, &team, &book, &calc, 0).unwrap();
        assert_eq!(p_item.options[0].targets[0].if_mega, None);
    }
}
