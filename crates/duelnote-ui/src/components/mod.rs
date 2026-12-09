//! The reusable pieces of the interface, one per component in the design.
//! Screens compose these and never restyle them.

mod cards;
mod chrome;
mod dial;
mod health;
mod primitives;
mod side_card;
mod spine;

pub use cards::{
    CorrectionCard, EvidenceCrop, Known, LastTimeCard, OptionCard, Outcome, Range, SideSnapshot,
    SoFarPanel, TargetRange, ThreatCard,
};
pub use chrome::{AppBar, JourneyPill, Step, backdrop};
pub use dial::{Clocks, InlineTimer, TurnDial};
pub use health::{HealthBar, HealthCurve};
pub use primitives::{
    Button, ButtonKind, Disclosure, Rich, SectionLabel, Side, Tag, TagKind, TextStyleExt, TypeChip, icon,
    picture, veil_panel,
};
pub use side_card::{BenchMate, HealthFigure, SideCard};
pub use spine::{Spine, SpineEvent, SpineItem};
