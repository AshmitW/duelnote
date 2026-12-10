//! Turns the core's results into the UI's plain data.

use duelnote_infer::panel::Panel;
use duelnote_ui::model::{LivePanel, OptionData, TargetData, ThreatData};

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
}
