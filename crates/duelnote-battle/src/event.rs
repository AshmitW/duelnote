//! Battle events. A battle is stored as a list of these; everything else is derived.

use serde::{Deserialize, Serialize};

/// Which player an event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Side {
    Own,
    Opponent,
}

/// Battle format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Format {
    Singles,
    Doubles,
}

impl Format {
    /// Active battlers per side.
    pub fn active_slots(self) -> u8 {
        match self {
            Format::Singles => 1,
            Format::Doubles => 2,
        }
    }
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Own => Side::Opponent,
            Side::Opponent => Side::Own,
        }
    }
}

/// HP as the HUD shows it: exact for your side, a whole percent for theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Hp {
    Exact { current: u16, max: u16 },
    Percent(u8),
}

impl Hp {
    /// HP as a fraction of the maximum, 0 to 1.
    pub fn fraction(self) -> f32 {
        match self {
            Hp::Exact { current, max } => current as f32 / max.max(1) as f32,
            Hp::Percent(p) => p as f32 / 100.,
        }
    }

    /// Reads "157/157" or "50%". `known_max` rescues an exact reading whose
    /// slash was read as a digit ("1577157" with a known maximum of 157).
    pub fn parse(text: &str, known_max: Option<u16>) -> Option<Hp> {
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        if let Some(digits) = text.strip_suffix('%').or_else(|| text.strip_suffix("%-")) {
            let p: u8 = digits.parse().ok()?;
            return (p <= 100).then_some(Hp::Percent(p));
        }
        if let Some((current, max)) = text.split_once('/') {
            let (current, max) = (current.parse().ok()?, max.parse().ok()?);
            return (current <= max && max > 0).then_some(Hp::Exact { current, max });
        }
        let max = known_max?;
        let digits = text
            .chars()
            .all(|c| c.is_ascii_digit())
            .then_some(text.as_str())?;
        let tail = max.to_string();
        let head = digits.strip_suffix(tail.as_str())?;
        // The last character of what is left is the misread slash.
        let current: u16 = head.get(..head.len().checked_sub(1)?)?.parse().ok()?;
        (current <= max).then_some(Hp::Exact { current, max })
    }
}

/// How a battle ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Won,
    Lost,
}

/// What happened, in the order it was seen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EventKind {
    /// Team preview. Opponent species come from icon matching and can be
    /// missing when no icon cache is set up or a match was unsure.
    Preview {
        format: Format,
        opponents: Vec<Option<String>>,
    },
    /// Your own team read off Team Preview (and Show Summary) before battle.
    OwnPreview {
        members: Vec<crate::team::TeamMember>,
    },
    /// The players picked their moves and a new turn's messages begin.
    TurnStarted,
    /// A battle message, parsed.
    Message(crate::message::Message),
    /// A settled HUD reading that differs from what was known.
    Hp {
        mon: String,
        hp: Hp,
    },
    Ended {
        outcome: Option<Outcome>,
    },
    /// The battler shown as `mon` is `species`, told by the picture in its
    /// health box. The shown name may be a nickname.
    Identified {
        mon: String,
        species: String,
    },
}

/// One entry in a battle's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub turn: u16,
    /// Time of the source frame, from the start of the footage or session.
    pub time_ms: u64,
    pub side: Option<Side>,
    pub kind: EventKind,
    /// The text as read, when the event came from text.
    pub raw: Option<String>,
    /// 0 to 1: how sure the reading was.
    pub confidence: f32,
    pub hp_before: Option<Hp>,
    pub hp_after: Option<Hp>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hp_readings() {
        assert_eq!(
            Hp::parse("157/157", None),
            Some(Hp::Exact {
                current: 157,
                max: 157
            })
        );
        assert_eq!(Hp::parse("50%", None), Some(Hp::Percent(50)));
        assert_eq!(Hp::parse("50%-", None), Some(Hp::Percent(50)));
        assert_eq!(Hp::parse("5", None), None);
        assert_eq!(Hp::parse("101%", None), None);
        assert_eq!(
            Hp::parse("1877187", Some(187)),
            Some(Hp::Exact {
                current: 187,
                max: 187
            })
        );
        assert_eq!(
            Hp::parse("961163", Some(163)),
            Some(Hp::Exact {
                current: 96,
                max: 163
            })
        );
        assert_eq!(Hp::parse("1877187", None), None);
        assert_eq!(Hp::parse("200/187", None), None);
    }
}
