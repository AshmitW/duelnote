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
