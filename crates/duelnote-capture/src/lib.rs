//! Frame sources: phone (view-only scrcpy session), capture card, window capture and video files.
//! Every source produces the same [`Frame`]s through a [`FrameStream`].

pub mod card;
mod error;
pub mod file;
mod frame;
pub mod h264;
pub mod phone;
pub mod pipeline;
pub mod window;

pub use card::{CardInfo, CardOptions, Picture, PictureTap, list_cards, start_card};
pub use error::{CaptureError, Result};
pub use file::{FileOptions, Pace, VideoFile, play_file};
pub use frame::Frame;
pub use phone::{BUNDLED_SCRCPY, PhoneOptions, ServerFile, find_adb, quiet, start_phone};
pub use pipeline::{DEFAULT_FPS, Delivery, FrameSink, FrameStream, Sampler, SourceEvent};
pub use window::{
    CHOOSES_WINDOW, WindowInfo, WindowOptions, find_window, list_windows, start_window,
};
