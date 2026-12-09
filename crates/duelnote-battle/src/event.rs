//! Battle events. A battle is stored as a list of these; everything else is derived.

/// Which player an event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Own,
    Opponent,
}

/// Battle format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
