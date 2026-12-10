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
    /// A page that plays the battle in Showdown's replay viewer.
    pub html_replay: String,
    /// What to call the saved page, such as "duelnote-2026-12-10-rin.html".
    pub file_name: String,
}

/// Who a review line is about: you, them, or neither (the field, the game).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineSide {
    You,
    Them,
    Neither,
}

/// One line of a review's log.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewLine {
    /// Where the event sits in the battle's log, for edits.
    pub index: usize,
    pub side: LineSide,
    pub text: String,
    /// Read with low confidence: shown in the check colour, with a correction.
    pub check: bool,
    /// The crop of the screen it was read from, when one was kept.
    pub crop: Option<std::path::PathBuf>,
}

/// One battler's health in a snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotRow {
    pub name: String,
    pub fraction: f32,
    /// What to print: "171" for exact health, "64%" for theirs.
    pub label: String,
    pub fainted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReviewTurn {
    pub turn: u16,
    pub lines: Vec<ReviewLine>,
    pub yours: Vec<SnapshotRow>,
    pub theirs: Vec<SnapshotRow>,
}

/// A stored battle, ready to step through.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewData {
    pub id: i64,
    pub result: BattleResult,
    pub doubles: bool,
    pub opponent: String,
    /// Each team's total health after each turn, 0 to 1.
    pub your_curve: Vec<f32>,
    pub their_curve: Vec<f32>,
    pub turns: Vec<ReviewTurn>,
    /// Edits can be undone.
    pub can_undo: bool,
}

/// A fix from the review screen, for the owner of the store to apply.
#[derive(Clone, Debug, PartialEq)]
pub enum ReviewAction {
    /// The reading was right.
    Keep {
        index: usize,
    },
    /// The line wasn't really there.
    Remove {
        index: usize,
    },
    /// The game said this instead.
    Replace {
        index: usize,
        text: String,
    },
    Undo,
}

/// What the window asks of the rest of the app. Lives on the UI thread.
pub trait Backend {
    /// Stored battles, newest first.
    fn history(&self) -> Vec<HistoryEntry>;
    fn review(&self, id: i64) -> Option<ReviewData>;
    /// Applies a fix and returns the battle as it now reads.
    fn apply(&self, id: i64, action: ReviewAction) -> Option<ReviewData>;
}
