//! Message grammar: battle messages turned into events.
//!
//! Each template compiles to a pattern that ignores spacing and case, since
//! the reader sometimes drops or adds a space ("usedSurf"). Names come back
//! as read; matching them against the regulation's lists happens later.
//! A message no template knows is kept as [`Event::Unknown`], never dropped.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Own,
    Opponent,
}

/// A battler named in a message. "The opposing X" is theirs, a bare name ours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mon {
    pub side: Side,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effectiveness {
    Super,
    NotVery,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    Rain,
    Sun,
    Sand,
    Snow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terrain {
    Electric,
    Grassy,
    Misty,
    Psychic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Poison,
    BadPoison,
    Burn,
    Paralysis,
    Sleep,
    Freeze,
    Confusion,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// "X sent out A!", "X sent out A and B!" (theirs) or "Go! A!" (ours).
    SentOut {
        side: Side,
        trainer: Option<String>,
        mons: Vec<String>,
    },
    /// "X withdrew A!" (theirs) or "Come back, A!" (ours).
    Withdrew {
        side: Side,
        mon: String,
    },
    UsedMove {
        mon: Mon,
        name: String,
    },
    Fainted {
        mon: Mon,
    },
    Effective {
        kind: Effectiveness,
        target: Option<Mon>,
    },
    CriticalHit {
        target: Option<Mon>,
    },
    /// Stages: +1 rose, +2 sharply, +3 drastically; -1 fell, -2 harshly,
    /// -3 severely. 0 means it would not go any further.
    StatChange {
        mon: Mon,
        /// One or more stats: "Defense and Sp. Def fell" names two.
        stats: Vec<String>,
        stages: i8,
    },
    MegaReacting {
        mon: Mon,
        item: String,
        trainer: String,
    },
    MegaEvolved {
        mon: Mon,
        form: String,
    },
    HitTimes {
        count: u8,
    },
    Recoil {
        mon: Mon,
    },
    Flinched {
        mon: Mon,
    },
    Protected {
        mon: Mon,
    },
    LostHp {
        mon: Mon,
    },
    EnergyDrained {
        mon: Mon,
    },
    StatusInflicted {
        mon: Mon,
        status: Status,
    },
    WeatherStarted(Weather),
    TerrainStarted(Terrain),
    Tailwind {
        side: Side,
    },
    TrickRoom {
        mon: Mon,
    },
    /// "X restored a little HP using its Leftovers!" and the like.
    ItemUsed {
        mon: Mon,
        item: String,
    },
    /// The turn timer ran out and the game picked a move.
    AutoChosen,
    Won {
        opponent: String,
    },
    Lost {
        opponent: String,
    },
    Unknown(String),
}

/// One template: a pattern plus how to build the event from its captures.
type Build = Box<dyn Fn(&[&str]) -> Option<Event> + Send + Sync>;

struct Template {
    pattern: Regex,
    build: Build,
}

/// Compiles "{mon} used {move}!" into a pattern where every literal character
/// may be followed by spaces, and every placeholder captures some text.
fn compile(template: &str) -> Regex {
    // The closing punctuation varies ("..." or "."), and is often lost when
    // a message is caught fading out, so any or none is accepted.
    let template = template.trim_end_matches(['!', '.']);
    let mut pattern = String::from("(?i)^\\s*");
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            for close in chars.by_ref() {
                if close == '}' {
                    break;
                }
            }
            pattern.push_str("(.+?)\\s*");
        } else if c != ' ' {
            pattern.push_str(&regex::escape(&c.to_string()));
            pattern.push_str("\\s*");
        }
    }
    pattern.push_str("[!.…]*\\s*$");
    Regex::new(&pattern).expect("templates compile")
}

/// "The opposing X" (any spacing) is theirs; anything else is ours.
fn mon(text: &str) -> Mon {
    static OPPOSING: LazyLock<Regex> = LazyLock::new(|| compile("the opposing {mon}"));
    match OPPOSING.captures(text) {
        Some(c) => Mon {
            side: Side::Opponent,
            name: clean(&c[1]),
        },
        None => Mon {
            side: Side::Own,
            name: clean(text),
        },
    }
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn names(list: &str) -> Vec<String> {
    static AND: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\s*\band\b\s*|\s*,\s*").unwrap());
    AND.split(list)
        .map(clean)
        .filter(|s| !s.is_empty())
        .collect()
}

/// How each stat change is worded, with its stages. 0: no further change.
/// Longer wordings come first, so "harshly fell" is not read as "fell".
const STAT_CHANGES: [(&str, i8); 8] = [
    ("won't go any higher", 0),
    ("won't go any lower", 0),
    ("rose drastically", 3),
    ("rose sharply", 2),
    ("severely fell", -3),
    ("harshly fell", -2),
    ("rose", 1),
    ("fell", -1),
];

static TEMPLATES: LazyLock<Vec<Template>> = LazyLock::new(|| {
    use Effectiveness as E;
    let t = |template: &str, build: fn(&[&str]) -> Option<Event>| Template {
        pattern: compile(template),
        build: Box::new(build),
    };
    let mut templates = vec![
        t("Go! {a} and {b}!", |c| {
            Some(Event::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec![clean(c[0]), clean(c[1])],
            })
        }),
        t("Go! {a}!", |c| {
            Some(Event::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec![clean(c[0])],
            })
        }),
        t("You're in charge, {a}!", |c| {
            Some(Event::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec![clean(c[0])],
            })
        }),
        t("Your foe's weak! Get 'em, {a}!", |c| {
            Some(Event::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec![clean(c[0])],
            })
        }),
        t("{trainer} sent out {mons}!", |c| {
            Some(Event::SentOut {
                side: Side::Opponent,
                trainer: Some(clean(c[0])),
                mons: names(c[1]),
            })
        }),
        t("Come back, {a}!", |c| {
            Some(Event::Withdrew {
                side: Side::Own,
                mon: clean(c[0]),
            })
        }),
        t("{a}, come back!", |c| {
            Some(Event::Withdrew {
                side: Side::Own,
                mon: clean(c[0]),
            })
        }),
        t("{trainer} withdrew {a}!", |c| {
            Some(Event::Withdrew {
                side: Side::Opponent,
                mon: clean(c[1]),
            })
        }),
        t("{mon} used {move}!", |c| {
            Some(Event::UsedMove {
                mon: mon(c[0]),
                name: clean(c[1]),
            })
        }),
        t("{mon} fainted!", |c| {
            Some(Event::Fainted { mon: mon(c[0]) })
        }),
        t("It's super effective!", |_| {
            Some(Event::Effective {
                kind: E::Super,
                target: None,
            })
        }),
        t("It's super effective on {mon}!", |c| {
            Some(Event::Effective {
                kind: E::Super,
                target: Some(mon(c[0])),
            })
        }),
        t("It's not very effective...", |_| {
            Some(Event::Effective {
                kind: E::NotVery,
                target: None,
            })
        }),
        t("It's not very effective on {mon}...", |c| {
            Some(Event::Effective {
                kind: E::NotVery,
                target: Some(mon(c[0])),
            })
        }),
        t("It doesn't affect {mon}...", |c| {
            Some(Event::Effective {
                kind: E::None,
                target: Some(mon(c[0])),
            })
        }),
        t("A critical hit!", |_| {
            Some(Event::CriticalHit { target: None })
        }),
        t("A critical hit on {mon}!", |c| {
            Some(Event::CriticalHit {
                target: Some(mon(c[0])),
            })
        }),
        t("{mon}'s {item} is reacting to {trainer}'s {ring}!", |c| {
            Some(Event::MegaReacting {
                mon: mon(c[0]),
                item: clean(c[1]),
                trainer: clean(c[2]),
            })
        }),
        t("{mon} has Mega Evolved into {form}!", |c| {
            Some(Event::MegaEvolved {
                mon: mon(c[0]),
                form: clean(c[1]),
            })
        }),
        // The game names the target generically here; the word is not needed.
        t("The {who} was hit {n} times!", |c| {
            Some(Event::HitTimes {
                count: c[1].trim().parse().ok()?,
            })
        }),
        t("Hit {n} times!", |c| {
            Some(Event::HitTimes {
                count: c[0].trim().parse().ok()?,
            })
        }),
        t("The {who} was hit 1 time!", |_| {
            Some(Event::HitTimes { count: 1 })
        }),
        t("{mon} was damaged by the recoil!", |c| {
            Some(Event::Recoil { mon: mon(c[0]) })
        }),
        t("{mon} flinched and couldn't move!", |c| {
            Some(Event::Flinched { mon: mon(c[0]) })
        }),
        t("{mon} protected itself!", |c| {
            Some(Event::Protected { mon: mon(c[0]) })
        }),
        t("{mon} lost some of its HP!", |c| {
            Some(Event::LostHp { mon: mon(c[0]) })
        }),
        t("{mon} had its energy drained!", |c| {
            Some(Event::EnergyDrained { mon: mon(c[0]) })
        }),
        t("{mon} was badly poisoned!", |c| {
            Some(Event::StatusInflicted {
                mon: mon(c[0]),
                status: Status::BadPoison,
            })
        }),
        t("{mon} was poisoned!", |c| {
            Some(Event::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Poison,
            })
        }),
        t("{mon} was burned!", |c| {
            Some(Event::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Burn,
            })
        }),
        t("{mon} is paralyzed! It may be unable to move!", |c| {
            Some(Event::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Paralysis,
            })
        }),
        t("{mon} fell asleep!", |c| {
            Some(Event::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Sleep,
            })
        }),
        t("{mon} was frozen solid!", |c| {
            Some(Event::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Freeze,
            })
        }),
        t("{mon} became confused!", |c| {
            Some(Event::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Confusion,
            })
        }),
        t("It started to rain!", |_| {
            Some(Event::WeatherStarted(Weather::Rain))
        }),
        t("The sunlight turned harsh!", |_| {
            Some(Event::WeatherStarted(Weather::Sun))
        }),
        t("A sandstorm kicked up!", |_| {
            Some(Event::WeatherStarted(Weather::Sand))
        }),
        t("It started to snow!", |_| {
            Some(Event::WeatherStarted(Weather::Snow))
        }),
        t("An electric current ran across the battlefield!", |_| {
            Some(Event::TerrainStarted(Terrain::Electric))
        }),
        t("Grass grew to cover the battlefield!", |_| {
            Some(Event::TerrainStarted(Terrain::Grassy))
        }),
        t("Mist swirled around the battlefield!", |_| {
            Some(Event::TerrainStarted(Terrain::Misty))
        }),
        t("The battlefield got weird!", |_| {
            Some(Event::TerrainStarted(Terrain::Psychic))
        }),
        t("The tailwind blew from behind your team!", |_| {
            Some(Event::Tailwind { side: Side::Own })
        }),
        t("The tailwind blew from behind the opposing team!", |_| {
            Some(Event::Tailwind {
                side: Side::Opponent,
            })
        }),
        t("{mon} twisted the dimensions!", |c| {
            Some(Event::TrickRoom { mon: mon(c[0]) })
        }),
        t("{mon} restored a little HP using its {item}!", |c| {
            Some(Event::ItemUsed {
                mon: mon(c[0]),
                item: clean(c[1]),
            })
        }),
        t("{mon} hung on using its {item}!", |c| {
            Some(Event::ItemUsed {
                mon: mon(c[0]),
                item: clean(c[1]),
            })
        }),
        t("{mon} restored HP using its {item}!", |c| {
            Some(Event::ItemUsed {
                mon: mon(c[0]),
                item: clean(c[1]),
            })
        }),
        t(
            "The server did not receive your input, so a move was automatically chosen for you.",
            |_| Some(Event::AutoChosen),
        ),
        t("You defeated {trainer}!", |c| {
            Some(Event::Won {
                opponent: clean(c[0]),
            })
        }),
        t("You lost to {trainer}!", |c| {
            Some(Event::Lost {
                opponent: clean(c[0]),
            })
        }),
    ];
    for (wording, stages) in STAT_CHANGES {
        templates.push(Template {
            pattern: compile(&format!("{{mon}}'s {{stat}} {wording}!")),
            build: Box::new(move |c: &[&str]| {
                Some(Event::StatChange {
                    mon: mon(c[0]),
                    stats: names(c[1]),
                    stages,
                })
            }),
        });
    }
    templates
});

/// Parses one message. Templates are tried in order; the first match wins.
pub fn parse(message: &str) -> Event {
    for template in TEMPLATES.iter() {
        if let Some(caps) = template.pattern.captures(message) {
            let parts: Vec<&str> = caps
                .iter()
                .skip(1)
                .map(|m| m.map_or("", |m| m.as_str()))
                .collect();
            if let Some(event) = (template.build)(&parts) {
                return event;
            }
        }
    }
    Event::Unknown(clean(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opp(name: &str) -> Mon {
        Mon {
            side: Side::Opponent,
            name: name.into(),
        }
    }

    fn own(name: &str) -> Mon {
        Mon {
            side: Side::Own,
            name: name.into(),
        }
    }

    #[test]
    fn moves_and_sides() {
        assert_eq!(
            parse("The opposing Tatsugiri used Surf!"),
            Event::UsedMove {
                mon: opp("Tatsugiri"),
                name: "Surf".into()
            }
        );
        assert_eq!(
            parse("Annihilape used Drain Punch!"),
            Event::UsedMove {
                mon: own("Annihilape"),
                name: "Drain Punch".into()
            }
        );
    }

    #[test]
    fn missing_spaces_still_match() {
        assert_eq!(
            parse("Annihilape usedDrainPunch!"),
            Event::UsedMove {
                mon: own("Annihilape"),
                name: "DrainPunch".into()
            }
        );
        assert_eq!(
            parse("Go!Metagross!"),
            Event::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec!["Metagross".into()]
            }
        );
        assert_eq!(
            parse("The opposing Tatsugiri has MegaEvolved into Mega Tatsugiri!"),
            Event::MegaEvolved {
                mon: opp("Tatsugiri"),
                form: "Mega Tatsugiri".into()
            }
        );
    }

    #[test]
    fn send_outs() {
        assert_eq!(
            parse("Noel sent out Latios and Armarouge!"),
            Event::SentOut {
                side: Side::Opponent,
                trainer: Some("Noel".into()),
                mons: vec!["Latios".into(), "Armarouge".into()]
            }
        );
        assert_eq!(
            parse("Go! Garchomp and Greninja!"),
            Event::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec!["Garchomp".into(), "Greninja".into()]
            }
        );
    }

    #[test]
    fn stat_changes() {
        assert_eq!(
            parse("The opposing Tatsugiri's Sp. Atk harshly fell!"),
            Event::StatChange {
                mon: opp("Tatsugiri"),
                stats: vec!["Sp. Atk".into()],
                stages: -2
            }
        );
        assert_eq!(
            parse("Metagross's Attack rose sharply!"),
            Event::StatChange {
                mon: own("Metagross"),
                stats: vec!["Attack".into()],
                stages: 2
            }
        );
        assert!(matches!(
            parse("Metagross's Attack went sideways!"),
            Event::Unknown(_)
        ));
    }

    #[test]
    fn mega_and_effectiveness() {
        assert_eq!(
            parse("The opposing Tatsugiri's Tatsugirinite is reacting to みなと's Omni Ring!"),
            Event::MegaReacting {
                mon: opp("Tatsugiri"),
                item: "Tatsugirinite".into(),
                trainer: "みなと".into()
            }
        );
        assert_eq!(
            parse("It's not very effective..."),
            Event::Effective {
                kind: Effectiveness::NotVery,
                target: None
            }
        );
        assert_eq!(
            parse("It's super effective on Garchomp!"),
            Event::Effective {
                kind: Effectiveness::Super,
                target: Some(own("Garchomp"))
            }
        );
        assert_eq!(
            parse("The battler was hit 3 times!"),
            Event::HitTimes { count: 3 }
        );
    }

    #[test]
    fn several_stats_and_loose_endings() {
        assert_eq!(
            parse("Pawmot's Defense and Sp. Def fell"),
            Event::StatChange {
                mon: own("Pawmot"),
                stats: vec!["Defense".into(), "Sp. Def".into()],
                stages: -1
            }
        );
        assert_eq!(
            parse("It's not very effective on the opposing Corviknight."),
            Event::Effective {
                kind: Effectiveness::NotVery,
                target: Some(opp("Corviknight"))
            }
        );
        assert_eq!(
            parse("The opposing Incineroar was damaged by the recoil"),
            Event::Recoil {
                mon: opp("Incineroar")
            }
        );
        assert_eq!(
            parse("The opposing Raichu flinched and couldn't move!"),
            Event::Flinched { mon: opp("Raichu") }
        );
        assert_eq!(
            parse("The battler was hit 1 time!"),
            Event::HitTimes { count: 1 }
        );
    }

    #[test]
    fn unknown_is_kept() {
        assert_eq!(parse("Clear  Body"), Event::Unknown("Clear Body".into()));
    }
}
