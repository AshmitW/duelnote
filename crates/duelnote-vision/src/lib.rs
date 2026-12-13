//! Screen reading: layout profiles, screen-type detection, text reading and icon matching.

pub mod detect;
pub mod evidence;
pub mod hp;
pub mod icons;
pub mod image;
pub mod ocr;
pub mod profile;
pub mod read;
mod runtime;
pub mod screen;
pub mod text;
pub mod vote;

pub use detect::{TextBox, TextDetector};
pub use evidence::{EvidenceKeeper, encode_png};
pub use icons::{
    IconMatch, IconMatcher, IconRgba, ItemMatcher, SlotVotes, base_species, is_sure, is_sure_item,
};
pub use image::{Image, PixelRect};
pub use ocr::PaddleOcr;
pub use profile::{
    Anchor, Fit, Found, Profile, ProfileError, Region, ScaleBy, ScreenCheck, ScreenType,
};
pub use read::{ReadError, Reading, ReadingEngine};
pub use screen::{BattleFormat, HudBox, ScreenError, ScreenReader, ScreenReading};
pub use vote::{MessageVoter, Voted};
