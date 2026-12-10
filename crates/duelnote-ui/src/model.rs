//! Plain data the core hands to the screens. The UI never calls the core;
//! the app fills these in and passes them over.

/// One of your moves into one target.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetData {
    pub target: String,
    /// Damage as fractions of the target's maximum health.
    pub low: f32,
    pub high: f32,
    /// The target's current health, 0 to 1.
    pub health: Option<f32>,
    pub knocks_out: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OptionData {
    pub name: String,
    pub targets: Vec<TargetData>,
    pub verdict: String,
    pub idle: bool,
    pub best: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThreatData {
    pub name: String,
    pub attacker: String,
    pub seen: bool,
    /// How likely they have it, 0 to 1.
    pub chance: f64,
    /// Into your battler, as fractions of its maximum health.
    pub low: f32,
    pub high: f32,
}

/// The live calc panel: your options and what to watch for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LivePanel {
    pub options: Vec<OptionData>,
    pub threats: Vec<ThreatData>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BattleResult {
    Won,
    Lost,
    Unfinished,
}

/// One past battle in the history list. The export texts come ready-made,
/// so copying them needs nothing from the core.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub id: i64,
    pub result: BattleResult,
    pub doubles: bool,
    pub turns: u16,
    /// Time of day, such as "21:42".
    pub time: String,
    /// The day pill it sits under, such as "Today".
    pub day: String,
    /// Whole days ago, for the time filter.
    pub age_days: u32,
    pub yours: Vec<String>,
    pub opponent: String,
    pub theirs: Vec<String>,
    /// A short note on their side, such as "Ran out of time".
    pub note: Option<String>,
    /// Readings still marked to check.
    pub to_check: u32,
    pub showdown_log: String,
    pub summary: String,
}
