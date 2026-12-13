//! The reusable pieces of the interface, one per component in the design.
//! Screens compose these and never restyle them.

mod cards;
mod chrome;
mod dial;
mod health;
mod history;
mod preview;
mod primitives;
mod settings;
mod setup;
mod side_card;
mod speed;
mod spine;
mod stats;
mod teams;
mod viewer;
mod window_list;

pub use cards::{
    CorrectionCard, EvidenceCrop, Known, LastTimeCard, OptionCard, Outcome, Range, SideSnapshot,
    SoFarPanel, TargetRange, ThreatCard,
};
pub use chrome::{AppBar, JourneyPill, Navigate, Page, Step, backdrop};
pub use dial::{Clocks, InlineTimer, TurnDial, waiting_ring};
pub use health::{HealthBar, HealthCurve};
pub use history::{HistoryRow, Segmented, day_pill};
pub use preview::{AskBox, PreviewRow, TagStyle};
pub use primitives::{
    Backing, Button, ButtonKind, Disclosure, Pictures, Pressable, Rich, SectionLabel, Side, Switch,
    Tag, TagKind, TextStyleExt, TypeChip, icon, picture, picture_facing, progress_bar,
    species_picture, veil_panel,
};
pub use settings::{SettingGroup, SettingRow, status_tag};
pub use setup::{
    AdbCard, ChoiceCard, DownloadRow, DownloadTone, move_slot, step_dots, waiting_card,
};
pub use side_card::{BenchMate, HealthFigure, SideCard};
pub use speed::{SpeedMode, SpeedPanel};
pub use spine::{Spine, SpineEvent, SpineItem};
pub use stats::{RecordLine, RecordList, stat_tile};
pub use teams::{MemberChip, NoticeCard, TeamCard, TeamDetail, UnsavedTeamBanner, team_tag_pill};
pub use viewer::{
    DeviceCard, DeviceItem, DeviceList, Main, ViewerActions, ViewerButton, ViewerCard, ViewerLook,
    ViewerStatus,
};
pub use window_list::{WindowList, screen_recording_note};
