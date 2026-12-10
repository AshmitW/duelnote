//! Stat points from the stats a summary screen shows: the calculator works
//! out each stat for every number of points, and the matching one is kept.

use duelnote_calc::{CalcError, CalcField, CalcMon, CalcRequest, Calculator};

use crate::STAT_KEYS;

/// The most stat points a stat can have.
const MAX_SP: u16 = 32;

/// Stat points, HP to Speed, for the stats shown. A stat that matches no
/// number of points (a misread) is left at zero.
pub fn stat_points(
    species: &str,
    nature: Option<&str>,
    shown: &[Option<u16>; 6],
    calc: &Calculator,
) -> Result<[u16; 6], CalcError> {
    let requests = (0..=MAX_SP)
        .map(|sp| {
            let mon = CalcMon {
                species: species.to_string(),
                nature: nature.map(String::from),
                sps: STAT_KEYS.iter().map(|k| (k.to_string(), sp)).collect(),
                ..CalcMon::default()
            };
            CalcRequest {
                attacker: mon.clone(),
                defender: mon,
                move_name: "Protect".into(),
                crit: false,
                field: CalcField::default(),
            }
        })
        .collect();
    let by_sp: Vec<Vec<u16>> = calc
        .calculate_many(requests)?
        .into_iter()
        .map(|r| r.map(|r| r.attacker_stats).unwrap_or_default())
        .collect();
    let mut points = [0u16; 6];
    for (i, want) in shown.iter().enumerate() {
        let Some(want) = want else { continue };
        if let Some(sp) = by_sp.iter().position(|stats| stats.get(i) == Some(want)) {
            points[i] = sp as u16;
        }
    }
    Ok(points)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_from_shown_stats() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/calc/calc.js");
        let Ok(bundle) = std::fs::read_to_string(path) else {
            eprintln!("skipped: no calculator bundle in target/calc");
            return;
        };
        let calc = Calculator::start(bundle).unwrap();
        // Garchomp, Jolly, full Attack and Speed: Speed is 169 (as the
        // calculator test also checks).
        let shown = [None, None, None, None, None, Some(169)];
        let sp = stat_points("Garchomp", Some("Jolly"), &shown, &calc).unwrap();
        assert_eq!(sp[5], 32);
        let none = [None, None, None, None, None, Some(1)];
        assert_eq!(
            stat_points("Garchomp", Some("Jolly"), &none, &calc).unwrap(),
            [0; 6]
        );
    }
}
