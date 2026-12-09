//! The reading engine: the one interface between the screen and the text on
//! it. The rest of the app only ever sees [`Reading`]s.

use crate::image::Image;

/// Text read from one crop, with the engine's confidence from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub text: String,
    pub confidence: f32,
}

pub trait ReadingEngine: Send {
    /// A short name for settings and logs.
    fn name(&self) -> &str;
    /// Reads one line of text from a crop.
    fn read_line(&mut self, crop: &Image) -> Result<Reading, ReadError>;
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("the reading model could not be loaded from {path}: {reason}")]
    Load { path: String, reason: String },
    #[error("reading failed: {0}")]
    Run(String),
}
