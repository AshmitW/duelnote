//! Message grammar: battle messages, as read off the screen, turned into actions.
//!
//! Each template compiles to a pattern that ignores spacing and case, since
//! the reader sometimes drops or adds a space ("usedSurf"). Names come back
//! as read; matching them against the regulation's lists happens later.
//! A message no template knows is kept as [`Message::Unknown`], never dropped.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

pub use crate::event::Side;

/// A battler named in a message. "The opposing X" is theirs, a bare name ours.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mon {
    pub side: Side,
    pub name: String,
}

impl Message {
    /// The trainer the message names, if any.
    pub fn trainer(&self) -> Option<&str> {
        match self {
            Message::SentOut { trainer, .. } => trainer.as_deref(),
            Message::MegaReacting { trainer, .. } => Some(trainer),
            Message::Won { opponent } | Message::Lost { opponent } => Some(opponent),
            _ => None,
        }
    }

    /// Whose side the message is about, when it names one.
    pub fn side(&self) -> Option<Side> {
        use Message::*;
        match self {
            SentOut { side, .. }
            | Withdrew { side, .. }
            | Tailwind { side, .. }
            | TailwindEnded { side }
            | Screen { side, .. }
            | ScreenEnded { side, .. } => Some(*side),
            UsedMove { mon, .. }
            | Fainted { mon, .. }
            | StatChange { mon, .. }
            | MegaReacting { mon, .. }
            | MegaEvolved { mon, .. }
            | Recoil { mon, .. }
            | Flinched { mon, .. }
            | Protected { mon, .. }
            | LostHp { mon, .. }
            | EnergyDrained { mon, .. }
            | StatusInflicted { mon, .. }
            | TrickRoom { mon, .. }
            | ItemUsed { mon, .. }
            | HpRestored { mon }
            | StatusDamage { mon, .. }
            | WeatherDamage { mon }
            | FlashFire { mon }
            | TypeChanged { mon, .. }
            | IllusionBroke { mon }
            | Commander { mon, .. }
            | SealedMoves { mon }
            | CuredStatus { mon, .. }
            | CannotMove { mon }
            | MoveEffect { mon }
            | HazardDamage { mon } => Some(mon.side),
            Hazard { side } => Some(*side),
            MoveFailed { mon, .. } => mon.as_ref().map(|m| m.side),
            Effective { target, .. } | CriticalHit { target, .. } => {
                target.as_ref().map(|m| m.side)
            }
            _ => None,
        }
    }

    /// The primary battler named by the message, when there is one.
    pub fn actor(&self) -> Option<(Side, &str)> {
        use Message::*;
        match self {
            SentOut { side, mons, .. } => mons.first().map(|m| (*side, m.as_str())),
            Withdrew { side, mon } => Some((*side, mon.as_str())),
            MegaEvolved { mon, form } if !form.is_empty() => Some((mon.side, form.as_str())),
            UsedMove { mon, .. }
            | Fainted { mon }
            | StatChange { mon, .. }
            | MegaReacting { mon, .. }
            | MegaEvolved { mon, .. }
            | Recoil { mon }
            | Flinched { mon }
            | Protected { mon }
            | LostHp { mon }
            | EnergyDrained { mon }
            | StatusInflicted { mon, .. }
            | TrickRoom { mon }
            | ItemUsed { mon, .. }
            | HpRestored { mon }
            | StatusDamage { mon, .. }
            | WeatherDamage { mon }
            | FlashFire { mon }
            | TypeChanged { mon, .. }
            | IllusionBroke { mon }
            | Commander { mon, .. }
            | SealedMoves { mon }
            | CuredStatus { mon, .. }
            | CannotMove { mon }
            | MoveEffect { mon }
            | HazardDamage { mon } => {
                (!mon.name.is_empty()).then_some((mon.side, mon.name.as_str()))
            }
            MoveFailed { mon, .. } => mon
                .as_ref()
                .filter(|m| !m.name.is_empty())
                .map(|m| (m.side, m.name.as_str())),
            Effective { target, .. } | CriticalHit { target } => target
                .as_ref()
                .filter(|m| !m.name.is_empty())
                .map(|m| (m.side, m.name.as_str())),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effectiveness {
    Super,
    NotVery,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Weather {
    Rain,
    Sun,
    Sand,
    Snow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Terrain {
    Electric,
    Grassy,
    Misty,
    Psychic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Poison,
    BadPoison,
    Burn,
    Paralysis,
    Sleep,
    Freeze,
    Confusion,
}

fn screen_of(name: &str) -> Option<Screen> {
    [Screen::Reflect, Screen::LightScreen, Screen::AuroraVeil]
        .into_iter()
        .find(|s| crate::names::normalize(s.name()) == crate::names::normalize(name))
}

/// Damage-halving screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Screen {
    Reflect,
    LightScreen,
    AuroraVeil,
}

impl Screen {
    pub fn name(self) -> &'static str {
        match self {
            Screen::Reflect => "Reflect",
            Screen::LightScreen => "Light Screen",
            Screen::AuroraVeil => "Aurora Veil",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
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
    WeatherEnded,
    TerrainEnded,
    Tailwind {
        side: Side,
    },
    TailwindEnded {
        side: Side,
    },
    TrickRoomEnded,
    /// Reflect, Light Screen or Aurora Veil went up on a side.
    Screen {
        side: Side,
        screen: Screen,
    },
    ScreenEnded {
        side: Side,
        screen: Screen,
    },
    TrickRoom {
        mon: Mon,
    },
    /// "X restored a little HP using its Leftovers!" and the like.
    ItemUsed {
        mon: Mon,
        item: String,
    },
    /// "X had its HP restored." (Grassy Terrain, Recover, Slack Off, etc.).
    HpRestored {
        mon: Mon,
    },
    /// "X was hurt by its burn!" / poison / Leech Seed.
    StatusDamage {
        mon: Mon,
        status: Option<Status>,
    },
    /// "X is buffeted by the sandstorm!"
    WeatherDamage {
        mon: Mon,
    },
    /// "The power of X's Fire-type moves rose!" (Flash Fire).
    FlashFire {
        mon: Mon,
    },
    /// "X transformed into the Dark type!" (Protean / Libero).
    TypeChanged {
        mon: Mon,
        new_type: String,
    },
    /// "The opposing Zoroark's illusion wore off!" (Illusion).
    IllusionBroke {
        mon: Mon,
    },
    /// "Tatsugiri was swallowed by Dondozo and became Dondozo's commander!" (Commander).
    Commander {
        mon: Mon,
        partner: String,
    },
    /// "X cannot use Y!", "But it failed!", "X avoided the attack!", "X's attack missed!".
    MoveFailed {
        mon: Option<Mon>,
        move_name: Option<String>,
    },
    /// "X sealed any moves its target shares with it!" (Imprison).
    SealedMoves {
        mon: Mon,
    },
    /// "The Choice Scarf only allows the use of Earthquake!" (move menu notice).
    ChoiceLocked {
        item: String,
        move_name: String,
    },
    /// Move-selection warning shown in the menu while choosing (no PP, Taunt, Assault Vest, etc.).
    MenuNotice(String),
    /// "X woke up!", "X thawed out!", "X snapped out of its confusion!".
    CuredStatus {
        mon: Mon,
        status: Status,
    },
    /// "X is fast asleep.", "X is paralyzed! It can't move!", etc.
    CannotMove {
        mon: Mon,
    },
    /// "X used up all its electricity!" and other post-move side effects.
    MoveEffect {
        mon: Mon,
    },
    /// Entry hazards set on a side ("Pointed stones float in the air...").
    Hazard {
        side: Side,
    },
    /// Entry hazard damage ("Pointed stones dug into X!").
    HazardDamage {
        mon: Mon,
    },
    /// "Tidying up complete!"
    FieldCleared,
    /// "Your time has run out!" / "You have been idle for too long!".
    TimeOut,
    /// "The battle has ended due to a forfeit."
    Forfeit,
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
type Build = Box<dyn Fn(&[&str]) -> Option<Message> + Send + Sync>;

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
    // A name the reader couldn't read (Korean, to the main reader) leaves
    // just "The opposing": theirs, name unknown.
    if clean(text).eq_ignore_ascii_case("the opposing") {
        return Mon {
            side: Side::Opponent,
            name: String::new(),
        };
    }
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

/// Strips a Ribbon/Mark title ("the Festive", "the Former Titan",
/// "the Catch of the Day") from a battler's name on either side.
pub fn strip_title(text: &str) -> String {
    static TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+\bthe\b\s+.+$").unwrap());
    let cleaned = clean(text);
    let stripped = clean(&TITLE.replace(&cleaned, ""));
    if stripped.is_empty() {
        cleaned
    } else {
        stripped
    }
}

/// Strips a leading "the opposing " prefix from an already-split name.
fn strip_opposing(text: &str) -> String {
    static OPP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^\s*the\s+opposing\s+").unwrap());
    clean(&OPP.replace(text, ""))
}

fn names(list: &str) -> Vec<String> {
    static AND: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\s*\band\b\s*|\s*,\s*").unwrap());
    AND.split(list)
        .map(|name| strip_title(&strip_opposing(name)))
        // A name the reader left out leaves only punctuation.
        .filter(|name| name.chars().any(char::is_alphanumeric))
        .filter(|s| !s.is_empty())
        .collect()
}

/// Splits "Pawmot and Maushold" or "Farigiraf and the opposing Rillaboom",
/// stripping any repeated "the opposing" prefix and any ribbon/mark title.
pub fn split_names(list: &str) -> Vec<String> {
    names(list)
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
    let t = |template: &str, build: fn(&[&str]) -> Option<Message>| Template {
        pattern: compile(template),
        build: Box::new(build),
    };
    let mut templates = vec![
        t("Go! {a} and {b}!", |c| {
            Some(Message::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec![strip_title(c[0]), strip_title(c[1])],
            })
        }),
        t("Go! {a}!", |c| {
            Some(Message::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec![strip_title(c[0])],
            })
        }),
        t("You're in charge, {a}!", |c| {
            Some(Message::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec![strip_title(c[0])],
            })
        }),
        t("Your foe's weak! Get 'em, {a}!", |c| {
            Some(Message::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec![strip_title(c[0])],
            })
        }),
        t("{trainer} sent out {mons}!", |c| {
            Some(Message::SentOut {
                side: Side::Opponent,
                trainer: Some(clean(c[0])),
                mons: names(c[1]),
            })
        }),
        t("Good! Come back, {a}!", |c| {
            Some(Message::Withdrew {
                side: Side::Own,
                mon: strip_title(c[0]),
            })
        }),
        t("OK, {a}! Come back!", |c| {
            Some(Message::Withdrew {
                side: Side::Own,
                mon: strip_title(c[0]),
            })
        }),
        t("{a}, that's enough! Come back!", |c| {
            Some(Message::Withdrew {
                side: Side::Own,
                mon: strip_title(c[0]),
            })
        }),
        t("Come back, {a}!", |c| {
            Some(Message::Withdrew {
                side: Side::Own,
                mon: strip_title(c[0]),
            })
        }),
        t("{a}, come back!", |c| {
            Some(Message::Withdrew {
                side: Side::Own,
                mon: strip_title(c[0]),
            })
        }),
        t("{trainer} withdrew {a}!", |c| {
            Some(Message::Withdrew {
                side: Side::Opponent,
                mon: strip_title(c[1]),
            })
        }),
        t("{mon} went back to {trainer}!", |c| {
            let m = mon(c[0]);
            Some(Message::Withdrew {
                side: m.side,
                mon: strip_title(&m.name),
            })
        }),
        t("{mon} was dragged out!", |c| {
            let m = mon(c[0]);
            Some(Message::SentOut {
                side: m.side,
                trainer: None,
                mons: vec![strip_title(&m.name)],
            })
        }),
        t("{mon} used up all its electricity!", |c| {
            Some(Message::MoveEffect { mon: mon(c[0]) })
        }),
        t("{mon} used {move}!", |c| {
            Some(Message::UsedMove {
                mon: mon(c[0]),
                name: clean(c[1]),
            })
        }),
        t("{mon} fainted!", |c| {
            Some(Message::Fainted { mon: mon(c[0]) })
        }),
        t("It's super effective!", |_| {
            Some(Message::Effective {
                kind: E::Super,
                target: None,
            })
        }),
        t("It's super effective on {mon}!", |c| {
            Some(Message::Effective {
                kind: E::Super,
                target: Some(mon(c[0])),
            })
        }),
        t("It's extremely effective!", |_| {
            Some(Message::Effective {
                kind: E::Super,
                target: None,
            })
        }),
        t("It's extremely effective on {mon}!", |c| {
            Some(Message::Effective {
                kind: E::Super,
                target: Some(mon(c[0])),
            })
        }),
        t("It's not very effective...", |_| {
            Some(Message::Effective {
                kind: E::NotVery,
                target: None,
            })
        }),
        t("It's not very effective on {mon}...", |c| {
            Some(Message::Effective {
                kind: E::NotVery,
                target: Some(mon(c[0])),
            })
        }),
        t("It doesn't affect {mon}...", |c| {
            Some(Message::Effective {
                kind: E::None,
                target: Some(mon(c[0])),
            })
        }),
        t("A critical hit!", |_| {
            Some(Message::CriticalHit { target: None })
        }),
        t("A critical hit on {mon}!", |c| {
            Some(Message::CriticalHit {
                target: Some(mon(c[0])),
            })
        }),
        t("{mon}'s {item} is reacting to {trainer}'s {ring}!", |c| {
            Some(Message::MegaReacting {
                mon: mon(c[0]),
                item: clean(c[1]),
                trainer: clean(c[2]),
            })
        }),
        t("{mon} has Mega Evolved into {form}!", |c| {
            Some(Message::MegaEvolved {
                mon: mon(c[0]),
                form: clean(c[1]),
            })
        }),
        // The game names the target generically here; the word is not needed.
        t("The {who} was hit {n} times!", |c| {
            Some(Message::HitTimes {
                count: c[1].trim().parse().ok()?,
            })
        }),
        t("Hit {n} times!", |c| {
            Some(Message::HitTimes {
                count: c[0].trim().parse().ok()?,
            })
        }),
        t("The {who} was hit 1 time!", |_| {
            Some(Message::HitTimes { count: 1 })
        }),
        t("{mon} was damaged by the recoil!", |c| {
            Some(Message::Recoil { mon: mon(c[0]) })
        }),
        t("{mon} flinched and couldn't move!", |c| {
            Some(Message::Flinched { mon: mon(c[0]) })
        }),
        t("{mon} protected itself!", |c| {
            Some(Message::Protected { mon: mon(c[0]) })
        }),
        t("{mon} lost some of its HP!", |c| {
            Some(Message::LostHp { mon: mon(c[0]) })
        }),
        t("{mon} had its energy drained!", |c| {
            Some(Message::EnergyDrained { mon: mon(c[0]) })
        }),
        t("{mon} was badly poisoned!", |c| {
            Some(Message::StatusInflicted {
                mon: mon(c[0]),
                status: Status::BadPoison,
            })
        }),
        t("{mon} was poisoned!", |c| {
            Some(Message::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Poison,
            })
        }),
        t("{mon} was burned!", |c| {
            Some(Message::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Burn,
            })
        }),
        t("{mon} is paralyzed! It may be unable to move!", |c| {
            Some(Message::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Paralysis,
            })
        }),
        t("{mon} fell asleep!", |c| {
            Some(Message::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Sleep,
            })
        }),
        t("{mon} was frozen solid!", |c| {
            Some(Message::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Freeze,
            })
        }),
        t("{mon} became confused!", |c| {
            Some(Message::StatusInflicted {
                mon: mon(c[0]),
                status: Status::Confusion,
            })
        }),
        t("It started to rain!", |_| {
            Some(Message::WeatherStarted(Weather::Rain))
        }),
        t("The sunlight turned harsh!", |_| {
            Some(Message::WeatherStarted(Weather::Sun))
        }),
        t("A sandstorm kicked up!", |_| {
            Some(Message::WeatherStarted(Weather::Sand))
        }),
        t("It started to snow!", |_| {
            Some(Message::WeatherStarted(Weather::Snow))
        }),
        t("An electric current ran across the battlefield!", |_| {
            Some(Message::TerrainStarted(Terrain::Electric))
        }),
        t("Grass grew to cover the battlefield!", |_| {
            Some(Message::TerrainStarted(Terrain::Grassy))
        }),
        t("Mist swirled around the battlefield!", |_| {
            Some(Message::TerrainStarted(Terrain::Misty))
        }),
        t("The battlefield got weird!", |_| {
            Some(Message::TerrainStarted(Terrain::Psychic))
        }),
        t("The tailwind blew from behind your team!", |_| {
            Some(Message::Tailwind { side: Side::Own })
        }),
        t("The tailwind blew from behind the opposing team!", |_| {
            Some(Message::Tailwind {
                side: Side::Opponent,
            })
        }),
        t("The rain stopped.", |_| Some(Message::WeatherEnded)),
        t("The harsh sunlight faded.", |_| Some(Message::WeatherEnded)),
        t("The sandstorm subsided.", |_| Some(Message::WeatherEnded)),
        t("The snow stopped.", |_| Some(Message::WeatherEnded)),
        t("The electricity disappeared from the battlefield.", |_| {
            Some(Message::TerrainEnded)
        }),
        t("The grass disappeared from the battlefield.", |_| {
            Some(Message::TerrainEnded)
        }),
        t("The mist disappeared from the battlefield.", |_| {
            Some(Message::TerrainEnded)
        }),
        t("The weirdness disappeared from the battlefield!", |_| {
            Some(Message::TerrainEnded)
        }),
        t("The weirdness disappeared from the battlefield.", |_| {
            Some(Message::TerrainEnded)
        }),
        t("The twisted dimensions returned to normal!", |_| {
            Some(Message::TrickRoomEnded)
        }),
        t("Your team's tailwind petered out!", |_| {
            Some(Message::TailwindEnded { side: Side::Own })
        }),
        t("The opposing team's tailwind petered out!", |_| {
            Some(Message::TailwindEnded {
                side: Side::Opponent,
            })
        }),
        t(
            "Reflect made your team stronger against physical moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Own,
                    screen: Screen::Reflect,
                })
            },
        ),
        t(
            "Reflect made your side stronger against physical moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Own,
                    screen: Screen::Reflect,
                })
            },
        ),
        t(
            "Reflect made the opposing team stronger against physical moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Opponent,
                    screen: Screen::Reflect,
                })
            },
        ),
        t(
            "Reflect made the opposing side stronger against physical moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Opponent,
                    screen: Screen::Reflect,
                })
            },
        ),
        t(
            "Light Screen made your team stronger against special moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Own,
                    screen: Screen::LightScreen,
                })
            },
        ),
        t(
            "Light Screen made your side stronger against special moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Own,
                    screen: Screen::LightScreen,
                })
            },
        ),
        t(
            "Light Screen made the opposing team stronger against special moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Opponent,
                    screen: Screen::LightScreen,
                })
            },
        ),
        t(
            "Light Screen made the opposing side stronger against special moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Opponent,
                    screen: Screen::LightScreen,
                })
            },
        ),
        t(
            "Aurora Veil made your team stronger against physical and special moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Own,
                    screen: Screen::AuroraVeil,
                })
            },
        ),
        t(
            "Aurora Veil made your side stronger against physical and special moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Own,
                    screen: Screen::AuroraVeil,
                })
            },
        ),
        t(
            "Aurora Veil made the opposing team stronger against physical and special moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Opponent,
                    screen: Screen::AuroraVeil,
                })
            },
        ),
        t(
            "Aurora Veil made the opposing side stronger against physical and special moves!",
            |_| {
                Some(Message::Screen {
                    side: Side::Opponent,
                    screen: Screen::AuroraVeil,
                })
            },
        ),
        t("Your team's {screen} wore off!", |c| {
            screen_of(c[0]).map(|screen| Message::ScreenEnded {
                side: Side::Own,
                screen,
            })
        }),
        t("Your side's {screen} wore off!", |c| {
            screen_of(c[0]).map(|screen| Message::ScreenEnded {
                side: Side::Own,
                screen,
            })
        }),
        t("The opposing team's {screen} wore off!", |c| {
            screen_of(c[0]).map(|screen| Message::ScreenEnded {
                side: Side::Opponent,
                screen,
            })
        }),
        t("The opposing side's {screen} wore off!", |c| {
            screen_of(c[0]).map(|screen| Message::ScreenEnded {
                side: Side::Opponent,
                screen,
            })
        }),
        t("{mon} twisted the dimensions!", |c| {
            Some(Message::TrickRoom { mon: mon(c[0]) })
        }),
        t("{mon} restored a little HP using its {item}!", |c| {
            Some(Message::ItemUsed {
                mon: mon(c[0]),
                item: clean(c[1]),
            })
        }),
        t("{mon} hung on using its {item}!", |c| {
            Some(Message::ItemUsed {
                mon: mon(c[0]),
                item: clean(c[1]),
            })
        }),
        t("{mon} restored HP using its {item}!", |c| {
            Some(Message::ItemUsed {
                mon: mon(c[0]),
                item: clean(c[1]),
            })
        }),
        t("{mon} held up its {item} against {target}!", |c| {
            Some(Message::ItemUsed {
                mon: mon(c[0]),
                item: clean(c[1]),
            })
        }),
        t("Pointed stones float in the air on your side!", |_| {
            Some(Message::Hazard { side: Side::Own })
        }),
        t(
            "Pointed stones float in the air on the opposing side!",
            |_| {
                Some(Message::Hazard {
                    side: Side::Opponent,
                })
            },
        ),
        t(
            "Toxic spikes were scattered on the ground all around your side!",
            |_| Some(Message::Hazard { side: Side::Own }),
        ),
        t(
            "Toxic spikes were scattered on the ground all around the opposing side!",
            |_| {
                Some(Message::Hazard {
                    side: Side::Opponent,
                })
            },
        ),
        t(
            "Poison spikes were scattered on the ground all around your side!",
            |_| Some(Message::Hazard { side: Side::Own }),
        ),
        t(
            "Poison spikes were scattered on the ground all around the opposing side!",
            |_| {
                Some(Message::Hazard {
                    side: Side::Opponent,
                })
            },
        ),
        t(
            "Spikes were scattered on the ground all around your side!",
            |_| Some(Message::Hazard { side: Side::Own }),
        ),
        t(
            "Spikes were scattered on the ground all around the opposing side!",
            |_| {
                Some(Message::Hazard {
                    side: Side::Opponent,
                })
            },
        ),
        t(
            "A sticky web has been laid out on the ground around your side!",
            |_| Some(Message::Hazard { side: Side::Own }),
        ),
        t(
            "A sticky web has been laid out on the ground around the opposing side!",
            |_| {
                Some(Message::Hazard {
                    side: Side::Opponent,
                })
            },
        ),
        t("Pointed stones dug into {mon}!", |c| {
            Some(Message::HazardDamage { mon: mon(c[0]) })
        }),
        t("{mon} was hurt by the spikes!", |c| {
            Some(Message::HazardDamage { mon: mon(c[0]) })
        }),
        t(
            "The toxic spikes disappeared from the ground around your side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The toxic spikes disappeared from the ground around the opposing side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The poison spikes disappeared from the ground around your side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The poison spikes disappeared from the ground around the opposing side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The spikes disappeared from the ground around your side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The spikes disappeared from the ground around the opposing side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The pointed stones disappeared from around your side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The pointed stones disappeared from around the opposing side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The sticky web disappeared from the ground around your side!",
            |_| Some(Message::FieldCleared),
        ),
        t(
            "The sticky web disappeared from the ground around the opposing side!",
            |_| Some(Message::FieldCleared),
        ),
        t("{mon} had its HP restored.", |c| {
            Some(Message::HpRestored { mon: mon(c[0]) })
        }),
        t("{mon} regained health!", |c| {
            Some(Message::HpRestored { mon: mon(c[0]) })
        }),
        t("{mon} was hurt by its burn!", |c| {
            Some(Message::StatusDamage {
                mon: mon(c[0]),
                status: Some(Status::Burn),
            })
        }),
        t("{mon} was hurt by poison!", |c| {
            Some(Message::StatusDamage {
                mon: mon(c[0]),
                status: Some(Status::Poison),
            })
        }),
        t("{mon} is hurt by poison!", |c| {
            Some(Message::StatusDamage {
                mon: mon(c[0]),
                status: Some(Status::Poison),
            })
        }),
        t("{mon}'s health is sapped by Leech Seed!", |c| {
            Some(Message::StatusDamage {
                mon: mon(c[0]),
                status: None,
            })
        }),
        t("{mon} is buffeted by the sandstorm!", |c| {
            Some(Message::WeatherDamage { mon: mon(c[0]) })
        }),
        t("The power of {mon}'s Fire-type moves rose!", |c| {
            Some(Message::FlashFire { mon: mon(c[0]) })
        }),
        t("{mon} transformed into the {type} type!", |c| {
            Some(Message::TypeChanged {
                mon: mon(c[0]),
                new_type: clean(c[1]),
            })
        }),
        t("{mon}'s illusion wore off!", |c| {
            Some(Message::IllusionBroke { mon: mon(c[0]) })
        }),
        t(
            "{mon} was swallowed by {partner} and became {partner2}'s commander!",
            |c| {
                Some(Message::Commander {
                    mon: mon(c[0]),
                    partner: strip_opposing(c[1]),
                })
            },
        ),
        t("The {item} only allows the use of {move}!", |c| {
            Some(Message::ChoiceLocked {
                item: clean(c[0]),
                move_name: clean(c[1]),
            })
        }),
        t("There's no PP left for this move!", |_| {
            Some(Message::MenuNotice(
                "There's no PP left for this move!".into(),
            ))
        }),
        t(
            "The effects of the Assault Vest prevent status moves from being used!",
            |_| {
                Some(Message::MenuNotice(
                    "The effects of the Assault Vest prevent status moves from being used!".into(),
                ))
            },
        ),
        t("{mon} can't use {move} after the taunt!", |c| {
            Some(Message::MenuNotice(format!(
                "{} can't use {} after the taunt!",
                clean(c[0]),
                clean(c[1])
            )))
        }),
        t("{mon} can't use the sealed {move}!", |c| {
            Some(Message::MenuNotice(format!(
                "{} can't use the sealed {}!",
                clean(c[0]),
                clean(c[1])
            )))
        }),
        t("{mon}'s {move} is disabled!", |c| {
            Some(Message::MenuNotice(format!(
                "{}'s {} is disabled!",
                clean(c[0]),
                clean(c[1])
            )))
        }),
        t("{mon} cannot use {move}!", |c| {
            Some(Message::MoveFailed {
                mon: Some(mon(c[0])),
                move_name: Some(clean(c[1])),
            })
        }),
        t("{mon} can't use {move}!", |c| {
            Some(Message::MoveFailed {
                mon: Some(mon(c[0])),
                move_name: Some(clean(c[1])),
            })
        }),
        t("{mon} avoided the attack!", |c| {
            Some(Message::MoveFailed {
                mon: Some(mon(c[0])),
                move_name: None,
            })
        }),
        t("{mon}'s attack missed!", |c| {
            Some(Message::MoveFailed {
                mon: Some(mon(c[0])),
                move_name: None,
            })
        }),
        t("But it failed!", |_| {
            Some(Message::MoveFailed {
                mon: None,
                move_name: None,
            })
        }),
        t("{mon} sealed any moves its target shares with it!", |c| {
            Some(Message::SealedMoves { mon: mon(c[0]) })
        }),
        t("{mon} woke up!", |c| {
            Some(Message::CuredStatus {
                mon: mon(c[0]),
                status: Status::Sleep,
            })
        }),
        t("{mon} thawed out!", |c| {
            Some(Message::CuredStatus {
                mon: mon(c[0]),
                status: Status::Freeze,
            })
        }),
        t("{mon} snapped out of its confusion!", |c| {
            Some(Message::CuredStatus {
                mon: mon(c[0]),
                status: Status::Confusion,
            })
        }),
        t("{mon} is fast asleep.", |c| {
            Some(Message::CannotMove { mon: mon(c[0]) })
        }),
        t("{mon} is paralyzed! It can't move!", |c| {
            Some(Message::CannotMove { mon: mon(c[0]) })
        }),
        t("{mon} is frozen solid!", |c| {
            Some(Message::CannotMove { mon: mon(c[0]) })
        }),
        t("{mon} has no moves left that it can use!", |c| {
            Some(Message::CannotMove { mon: mon(c[0]) })
        }),
        t("It hurt itself in its confusion!", |_| {
            Some(Message::MoveFailed {
                mon: None,
                move_name: None,
            })
        }),
        t("Tidying up complete!", |_| Some(Message::FieldCleared)),
        t("Your time has run out!", |_| Some(Message::TimeOut)),
        t("You have been idle for too long!", |_| {
            Some(Message::TimeOut)
        }),
        t("The opposing trainer's time has run out!", |_| {
            Some(Message::TimeOut)
        }),
        t("The battle has ended due to a forfeit.", |_| {
            Some(Message::Forfeit)
        }),
        t(
            "The server did not receive your input, so a move was automatically chosen for you.",
            |_| Some(Message::AutoChosen),
        ),
        t("You defeated {trainer}!", |c| {
            Some(Message::Won {
                opponent: clean(c[0]),
            })
        }),
        t("You lost to {trainer}!", |c| {
            Some(Message::Lost {
                opponent: clean(c[0]),
            })
        }),
    ];
    for (wording, stages) in STAT_CHANGES {
        templates.push(Template {
            pattern: compile(&format!("{{mon}}'s {{stat}} {wording}!")),
            build: Box::new(move |c: &[&str]| {
                let raw_stats = names(c[1]);
                let stats: Option<Vec<String>> = raw_stats
                    .iter()
                    .map(|s| crate::rules::canonical_stat(s).map(str::to_string))
                    .collect();
                let stats = stats.filter(|v| !v.is_empty())?;
                Some(Message::StatChange {
                    mon: mon(c[0]),
                    stats,
                    stages,
                })
            }),
        });
    }
    templates
});

/// Parses one message. Templates are tried in order; the first match wins.
pub fn parse(message: &str) -> Message {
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
    Message::Unknown(clean(message))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_the_reader_left_out_stays_on_its_side() {
        let used = super::parse("The opposing  used Thunderbolt!");
        assert_eq!(
            used,
            Message::UsedMove {
                mon: Mon {
                    side: Side::Opponent,
                    name: String::new()
                },
                name: "Thunderbolt".into(),
            }
        );
    }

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
            Message::UsedMove {
                mon: opp("Tatsugiri"),
                name: "Surf".into()
            }
        );
        assert_eq!(
            parse("Annihilape used Drain Punch!"),
            Message::UsedMove {
                mon: own("Annihilape"),
                name: "Drain Punch".into()
            }
        );
    }

    #[test]
    fn missing_spaces_still_match() {
        assert_eq!(
            parse("Annihilape usedDrainPunch!"),
            Message::UsedMove {
                mon: own("Annihilape"),
                name: "DrainPunch".into()
            }
        );
        assert_eq!(
            parse("Go!Metagross!"),
            Message::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec!["Metagross".into()]
            }
        );
        assert_eq!(
            parse("The opposing Tatsugiri has MegaEvolved into Mega Tatsugiri!"),
            Message::MegaEvolved {
                mon: opp("Tatsugiri"),
                form: "Mega Tatsugiri".into()
            }
        );
    }

    #[test]
    fn send_outs() {
        assert_eq!(
            parse("Noel sent out Latios and Armarouge!"),
            Message::SentOut {
                side: Side::Opponent,
                trainer: Some("Noel".into()),
                mons: vec!["Latios".into(), "Armarouge".into()]
            }
        );
        assert_eq!(
            parse("Go! Garchomp and Greninja!"),
            Message::SentOut {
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
            Message::StatChange {
                mon: opp("Tatsugiri"),
                stats: vec!["Sp. Atk".into()],
                stages: -2
            }
        );
        assert_eq!(
            parse("Metagross's Attack rose sharply!"),
            Message::StatChange {
                mon: own("Metagross"),
                stats: vec!["Attack".into()],
                stages: 2
            }
        );
        assert!(matches!(
            parse("Metagross's Attack went sideways!"),
            Message::Unknown(_)
        ));
    }

    #[test]
    fn mega_and_effectiveness() {
        assert_eq!(
            parse("The opposing Tatsugiri's Tatsugirinite is reacting to みなと's Omni Ring!"),
            Message::MegaReacting {
                mon: opp("Tatsugiri"),
                item: "Tatsugirinite".into(),
                trainer: "みなと".into()
            }
        );
        assert_eq!(
            parse("It's not very effective..."),
            Message::Effective {
                kind: Effectiveness::NotVery,
                target: None
            }
        );
        assert_eq!(
            parse("It's super effective on Garchomp!"),
            Message::Effective {
                kind: Effectiveness::Super,
                target: Some(own("Garchomp"))
            }
        );
        assert_eq!(
            parse("The battler was hit 3 times!"),
            Message::HitTimes { count: 3 }
        );
        assert_eq!(
            parse("Garchomp used Earthquake!").actor(),
            Some((Side::Own, "Garchomp"))
        );
        assert_eq!(
            parse("The opposing Latios has Mega Evolved into Mega Latios!").actor(),
            Some((Side::Opponent, "Mega Latios"))
        );
        assert_eq!(parse("The sandstorm rages.").actor(), None);
    }

    #[test]
    fn titles_are_dropped() {
        assert_eq!(
            parse("Rin sent out Venusaur the Lively!"),
            Message::SentOut {
                side: Side::Opponent,
                trainer: Some("Rin".into()),
                mons: vec!["Venusaur".into()]
            }
        );
        assert_eq!(
            parse("Go! Maushold and Incineroar the Festive!"),
            Message::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec!["Maushold".into(), "Incineroar".into()]
            }
        );
        assert_eq!(
            parse("Go! Garchomp the Former Titan and Slowbro the Catch of the Day!"),
            Message::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec!["Garchomp".into(), "Slowbro".into()]
            }
        );
        assert_eq!(
            parse("Rin sent out Dragonite the Reliable Partner and Heatran the Early Riser!"),
            Message::SentOut {
                side: Side::Opponent,
                trainer: Some("Rin".into()),
                mons: vec!["Dragonite".into(), "Heatran".into()]
            }
        );
    }

    #[test]
    fn flash_fire_and_multi_opposing_stat_changes_never_make_phantom_mons() {
        assert_eq!(
            parse("The power of the opposing Heatran's Fire-type moves rose!"),
            Message::FlashFire {
                mon: opp("Heatran")
            }
        );
        let intimidate = parse("The opposing Farigiraf and the opposing Rillaboom's Attack fell!");
        assert_eq!(
            intimidate,
            Message::StatChange {
                mon: opp("Farigiraf and the opposing Rillaboom"),
                stats: vec!["Attack".into()],
                stages: -1
            }
        );
        assert_eq!(
            split_names("Farigiraf and the opposing Rillaboom"),
            vec!["Farigiraf", "Rillaboom"]
        );
        assert!(matches!(
            parse("The power of something's weird aura rose!"),
            Message::Unknown(_)
        ));
    }

    #[test]
    fn champions_messages_parse_cleanly() {
        assert_eq!(
            parse("The opposing Rillaboom went back to Sim!"),
            Message::Withdrew {
                side: Side::Opponent,
                mon: "Rillaboom".into()
            }
        );
        assert_eq!(
            parse("It's extremely effective on the opposing Heatran!"),
            Message::Effective {
                kind: Effectiveness::Super,
                target: Some(opp("Heatran"))
            }
        );
        assert_eq!(
            parse("Maushold had its HP restored."),
            Message::HpRestored {
                mon: own("Maushold")
            }
        );
        assert_eq!(
            parse("The opposing Grapploct was hurt by its burn!"),
            Message::StatusDamage {
                mon: opp("Grapploct"),
                status: Some(Status::Burn)
            }
        );
        assert_eq!(
            parse("The Choice Scarf only allows the use of Earthquake!"),
            Message::ChoiceLocked {
                item: "Choice Scarf".into(),
                move_name: "Earthquake".into()
            }
        );
        assert_eq!(
            parse("The opposing Farigiraf sealed any moves its target shares with it!"),
            Message::SealedMoves {
                mon: opp("Farigiraf")
            }
        );
        assert_eq!(
            parse("Incineroar cannot use Fake Out!"),
            Message::MoveFailed {
                mon: Some(own("Incineroar")),
                move_name: Some("Fake Out".into())
            }
        );
        assert_eq!(parse("Tidying up complete!"), Message::FieldCleared);
        assert_eq!(parse("Your time has run out!"), Message::TimeOut);
        assert_eq!(
            parse("Pawmot used up all its electricity!"),
            Message::MoveEffect { mon: own("Pawmot") }
        );
        assert_eq!(
            parse("The opposing Steelix held up its Red Card against Pawmot!"),
            Message::ItemUsed {
                mon: opp("Steelix"),
                item: "Red Card".into()
            }
        );
        assert_eq!(
            parse("Metagross was dragged out!"),
            Message::SentOut {
                side: Side::Own,
                trainer: None,
                mons: vec!["Metagross".into()]
            }
        );
    }

    #[test]
    fn several_stats_and_loose_endings() {
        assert_eq!(
            parse("Pawmot's Defense and Sp. Def fell"),
            Message::StatChange {
                mon: own("Pawmot"),
                stats: vec!["Defense".into(), "Sp. Def".into()],
                stages: -1
            }
        );
        assert_eq!(
            parse("It's not very effective on the opposing Corviknight."),
            Message::Effective {
                kind: Effectiveness::NotVery,
                target: Some(opp("Corviknight"))
            }
        );
        assert_eq!(
            parse("The opposing Incineroar was damaged by the recoil"),
            Message::Recoil {
                mon: opp("Incineroar")
            }
        );
        assert_eq!(
            parse("The opposing Raichu flinched and couldn't move!"),
            Message::Flinched { mon: opp("Raichu") }
        );
        assert_eq!(
            parse("The battler was hit 1 time!"),
            Message::HitTimes { count: 1 }
        );
    }

    #[test]
    fn unknown_is_kept() {
        assert_eq!(parse("Clear  Body"), Message::Unknown("Clear Body".into()));
    }

    #[test]
    fn round3_aurora_veil_side_protean_illusion_commander_and_forfeit() {
        assert_eq!(
            parse(
                "Aurora Veil made the opposing side stronger against physical and special moves!"
            ),
            Message::Screen {
                side: Side::Opponent,
                screen: Screen::AuroraVeil,
            }
        );
        assert_eq!(
            parse("The opposing side's Aurora Veil wore off!"),
            Message::ScreenEnded {
                side: Side::Opponent,
                screen: Screen::AuroraVeil,
            }
        );
        assert_eq!(
            parse("Greninja transformed into the Dark type!"),
            Message::TypeChanged {
                mon: own("Greninja"),
                new_type: "Dark".into(),
            }
        );
        assert_eq!(
            parse("The opposing Zoroark's illusion wore off!"),
            Message::IllusionBroke {
                mon: opp("Zoroark"),
            }
        );
        assert_eq!(
            parse("Tatsugiri was swallowed by Dondozo and became Dondozo's commander!"),
            Message::Commander {
                mon: own("Tatsugiri"),
                partner: "Dondozo".into(),
            }
        );
        assert_eq!(
            parse("The battle has ended due to a forfeit."),
            Message::Forfeit
        );
    }

    #[test]
    fn round4_hazards_clear_and_struggle_prelude() {
        assert_eq!(
            parse("Toxic spikes were scattered on the ground all around your side!"),
            Message::Hazard { side: Side::Own }
        );
        assert_eq!(
            parse("The toxic spikes disappeared from the ground around your side!"),
            Message::FieldCleared
        );
        assert_eq!(
            parse("A sticky web has been laid out on the ground around the opposing side!"),
            Message::Hazard {
                side: Side::Opponent,
            }
        );
        assert_eq!(
            parse("Pawmot has no moves left that it can use!"),
            Message::CannotMove { mon: own("Pawmot") }
        );
    }
}
