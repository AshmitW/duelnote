use std::{sync::Arc, time::Duration};

/// One picture from a source, as 8-bit RGB rows with no padding.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Arc<[u8]>,
    /// Time since the source started (stream or file time, not wall time).
    pub time: Duration,
    /// Counts every decoded picture, including ones that were not sampled.
    pub index: u64,
}

impl Frame {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (y as usize * self.width as usize + x as usize) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("time", &self.time)
            .field("index", &self.index)
            .finish()
    }
}
