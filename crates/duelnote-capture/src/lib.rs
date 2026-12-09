//! Frame sources: phone (view-only scrcpy session), capture card, window capture and video files.
//! Every source produces the same [`Frame`]s through a [`FrameStream`].

mod error;
pub mod file;
mod frame;
pub mod h264;
pub mod phone;
pub mod pipeline;

pub use error::{CaptureError, Result};
pub use file::{FileOptions, Pace, VideoFile, play_file};
pub use frame::Frame;
pub use phone::{PhoneOptions, ServerFile, start_phone};
pub use pipeline::{DEFAULT_FPS, FrameStream, Sampler, SourceEvent};
