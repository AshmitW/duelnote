//! The team preview advisor: which of theirs threaten your team, how often
//! each leads, and which of yours to bring, with a short reason for each.

use duelnote_battle::{event::Format, names::display, team::TeamMember};
use duelnote_calc::{CalcError, CalcField, CalcMon, CalcRequest, Calculator};

use crate::{Evidence, SetBook, panel::member_mon, predict, speed::SpeedEntry, usage::UsageBook};

/// A hit that takes at least this share of a battler's health is "hard".
const HARD: f32 = 0.5;
/// Their moves considered when no set is known.
const MOVES: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Threat {
    pub name: String,
    /// How many of yours it hits hard.
    pub hits_hard: usize,
    /// How often it leads, 0 to 1, from usage.
    pub lead: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    /// Index into your team.
    pub index: usize,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Advice {
    pub threats: Vec<Threat>,
    pub bring: Vec<Pick>,
}

/// Their likely set as the calculator's input, with the moves it likely has.
fn their_mon(name: &str, book: &SetBook, usage: Option<&UsageBook>) -> (CalcMon, Vec<String>) {
    let prediction = predict(book.candidates(name), &Evidence::default(), None).ok();
    if let Some((set, _)) = prediction.as_ref().and_then(|p| p.sets.first()) {
        return (set.calc_mon(), set.moves.clone());
    }
    let moves = usage.map(|u| u.moves(name, MOVES)).unwrap_or_default();
    (
        CalcMon {
            species: name.to_string(),
            ..CalcMon::default()
        },
        moves,
    )
}

/// The best share of `defender`'s health each attacker's moves take, by pair.
fn best_hits(
    calc: &Calculator,
    attackers: &[(CalcMon, Vec<String>)],
    defenders: &[CalcMon],
    doubles: bool,
) -> Result<Vec<Vec<f32>>, CalcError> {
    let mut requests = Vec::new();
    let mut slots = Vec::new();
    for (a, (mon, moves)) in attackers.iter().enumerate() {
        for (d, defender) in defenders.iter().enumerate() {
            for mv in moves {
                requests.push(CalcRequest {
                    attacker: mon.clone(),
                    defender: defender.clone(),
                    move_name: mv.clone(),
                    crit: false,
                    field: CalcField {
                        doubles,
                        ..CalcField::default()
                    },
                });
                slots.push((a, d));
            }
        }
    }
    let mut best = vec![vec![0f32; defenders.len()]; attackers.len()];
    for ((a, d), result) in slots.into_iter().zip(calc.calculate_many(requests)?) {
        if let Ok(r) = result {
            let share = f32::from(r.max()) / f32::from(r.defender_max_hp.max(1));
            best[a][d] = best[a][d].max(share);
        }
    }
    Ok(best)
}

fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// Advice for team preview. `speed` gives "outspeeds" reasons when present.
pub fn advise(
    yours: &[TeamMember],
    theirs: &[String],
    format: Format,
    book: &SetBook,
    usage: Option<&UsageBook>,
    speed: &[SpeedEntry],
    calc: &Calculator,
) -> Result<Advice, CalcError> {
    if yours.is_empty() || theirs.is_empty() {
        return Ok(Advice::default());
    }
    let doubles = format == Format::Doubles;
    let mine: Vec<(CalcMon, Vec<String>)> = yours
        .iter()
        .map(|m| (member_mon(m), m.moves.clone()))
        .collect();
    let foes: Vec<(CalcMon, Vec<String>)> =
        theirs.iter().map(|n| their_mon(n, book, usage)).collect();
    let mine_def: Vec<CalcMon> = mine.iter().map(|m| m.0.clone()).collect();
    let foes_def: Vec<CalcMon> = foes.iter().map(|m| m.0.clone()).collect();
    let into_you = best_hits(calc, &foes, &mine_def, doubles)?;
    let into_them = best_hits(calc, &mine, &foes_def, doubles)?;

    let threats = theirs
        .iter()
        .zip(&into_you)
        .map(|(name, row)| Threat {
            name: name.clone(),
            hits_hard: row.iter().filter(|&&s| s >= HARD).count(),
            lead: usage.and_then(|u| u.lead(name)),
        })
        .collect();

    // Score each of yours: what it does to them, less what they do to it.
    let fastest_foe = speed.iter().filter(|e| !e.yours).map(|e| e.high).max();
    let mut scored: Vec<(f32, usize)> = (0..yours.len())
        .map(|i| {
            let offence: f32 = into_them[i].iter().map(|s| s.min(1.)).sum();
            let defence: f32 = into_you.iter().map(|row| 1. - row[i].min(1.)).sum();
            (offence + defence, i)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let count = if doubles { 4 } else { 3 }.min(yours.len());
    let bring = scored
        .into_iter()
        .take(count)
        .map(|(_, i)| {
            let mine_speed = speed
                .iter()
                .find(|e| e.yours && e.name == yours[i].species)
                .map(|e| e.high);
            let outspeeds = matches!((mine_speed, fastest_foe), (Some(m), Some(f)) if m > f);
            let beaten: Vec<String> = theirs
                .iter()
                .zip(&into_them[i])
                .filter(|(_, s)| **s >= HARD)
                .map(|(n, _)| display(n))
                .take(2)
                .collect();
            let beaten: Vec<&str> = beaten.iter().map(String::as_str).collect();
            let reason = match (outspeeds, beaten.is_empty()) {
                (true, _) => format!("Outspeeds all {}", theirs.len()),
                (false, false) => format!("Hits {} hard", list(&beaten)),
                (false, true) => "Takes little from their team".to_string(),
            };
            Pick { index: i, reason }
        })
        .collect();
    Ok(Advice { threats, bring })
}

#[cfg(test)]
mod tests {
    use super::*;
    use duelnote_battle::team::parse_team;

    #[test]
    fn advice_from_the_real_calculator() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        let yours = parse_team(
            "Garchomp @ Life Orb\nJolly Nature\nSPs: 32 Atk / 32 Spe\n- Earthquake\n- Dragon Claw\n\n\
             Pelipper @ Damp Rock\nBold Nature\nSPs: 32 HP / 32 Def\n- Hurricane\n- Protect\n\n\
             Kingambit @ Black Glasses\nAdamant Nature\nSPs: 32 HP / 32 Atk\n- Kowtow Cleave\n- Iron Head\n\n\
             Maushold @ Focus Sash\nJolly Nature\nSPs: 32 Spe\n- Follow Me\n- Protect",
        )
        .unwrap();
        let usage = UsageBook::from_json(
            r#"{"data":{"Raichu":{"usage":0.1,"lead":0.4,"moves":[["thunderbolt",0.9],["surf",0.6]]},"Ninetales-Alola":{"usage":0.1,"lead":0.2,"moves":[["blizzard",0.9],["moonblast",0.8]]}}}"#,
        )
        .unwrap();
        let theirs = vec!["Raichu".to_string(), "Ninetales-Alola".to_string()];
        let advice = advise(
            &yours,
            &theirs,
            Format::Singles,
            &SetBook::default(),
            Some(&usage),
            &[],
            &calc,
        )
        .unwrap();
        assert_eq!(advice.bring.len(), 3);
        assert!(
            !advice
                .bring
                .iter()
                .any(|p| yours[p.index].species == "Maushold"),
            "a support set with no attacks isn't brought: {advice:?}"
        );
        assert_eq!(advice.threats[0].lead, Some(0.4));
        let ninetales = &advice.threats[1];
        assert!(
            ninetales.hits_hard >= 1,
            "Blizzard hits Garchomp hard: {advice:?}"
        );
    }
}
