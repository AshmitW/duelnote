//! Evidence crops: the bit of screen each message was read from, kept so
//! the user can see what the game showed when they check a reading.

use std::{collections::VecDeque, time::Duration};

use crate::{image::Image, profile::Profile};

/// Crops kept while waiting for their message to be voted in. A message is
/// voted within a few seconds of first showing, so this covers it easily.
const KEEP: usize = 32;

/// Crops are stored at half size: still legible, a quarter of the bytes.
const SCALE: u32 = 2;

#[derive(Default)]
pub struct EvidenceKeeper {
    recent: VecDeque<(Duration, Image)>,
    last_text: Option<String>,
}

impl EvidenceKeeper {
    pub fn new() -> Self {
        Self::default()
    }

    /// Looks at one frame and what message was read on it. Keeps a crop only
    /// when a new message first appears, which is the time the voter reports.
    /// `flipped`: the frame is upside down (the phone held the other way).
    pub fn frame(
        &mut self,
        time: Duration,
        frame: &Image,
        profile: &Profile,
        message: Option<&str>,
        flipped: bool,
    ) {
        let new = message.is_some_and(|t| self.last_text.as_deref() != Some(t));
        self.last_text = message.map(str::to_string);
        if !new {
            return;
        }
        let Ok(region) = profile.region("message") else {
            return;
        };
        let mut rect = profile.rect(region, frame.width, frame.height);
        if flipped {
            rect.x = frame.width.saturating_sub(rect.x + rect.width);
            rect.y = frame.height.saturating_sub(rect.y + rect.height);
        }
        let mut crop = frame.crop(rect);
        if flipped {
            crop = crop.rotate_180();
        }
        let small = crop.resize((crop.width / SCALE).max(1), (crop.height / SCALE).max(1));
        self.recent.push_back((time, small));
        while self.recent.len() > KEEP {
            self.recent.pop_front();
        }
    }

    /// The crop for a message first read at `time`, as PNG.
    pub fn take(&mut self, time: Duration) -> Option<Vec<u8>> {
        let i = self.recent.iter().position(|(t, _)| *t == time)?;
        let (_, image) = self.recent.remove(i)?;
        encode_png(&image)
    }

    pub fn clear(&mut self) {
        self.recent.clear();
        self.last_text = None;
    }
}

pub fn encode_png(image: &Image) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&image.rgb).ok()?;
    writer.finish().ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_frame_where_a_message_first_shows() {
        let profile = Profile::phone();
        let frame = Image::filled(2992, 1224, [40, 90, 170]);
        let mut keeper = EvidenceKeeper::new();
        let ms = Duration::from_millis;
        keeper.frame(ms(0), &frame, &profile, None, false);
        keeper.frame(ms(100), &frame, &profile, Some("Go! Latias!"), false);
        keeper.frame(ms(200), &frame, &profile, Some("Go! Latias!"), false);
        keeper.frame(
            ms(300),
            &frame,
            &profile,
            Some("Latias used Psychic!"),
            false,
        );
        assert!(keeper.take(ms(200)).is_none());
        let png = keeper.take(ms(100)).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert!(keeper.take(ms(100)).is_none());
        assert!(keeper.take(ms(300)).is_some());
    }
}
