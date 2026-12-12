//! Evidence crops: the bit of screen each message was read from, kept so
//! the user can see what the game showed when they check a reading.

use std::{collections::VecDeque, time::Duration};

use crate::{image::Image, profile::Profile};

/// Crops kept in memory while waiting for their message to be voted in or
/// reread if a rule check flags it.
const KEEP: usize = 48;

/// Evidence PNGs are stored at half size: still legible, a quarter of the bytes.
const SCALE: u32 = 2;

#[derive(Default)]
pub struct EvidenceKeeper {
    recent: VecDeque<(Duration, Image)>,
}

impl EvidenceKeeper {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps the full-resolution message band crop for every frame where a
    /// message was read, so both evidence crops (taken at the settled middle
    /// frame) and rule-breaker rereads have clean pixels in memory.
    /// `flipped`: the frame is upside down (the phone held the other way).
    pub fn frame(
        &mut self,
        time: Duration,
        frame: &Image,
        profile: &Profile,
        message: Option<&str>,
        flipped: bool,
    ) {
        if message.is_none() {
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
        self.recent.push_back((time, crop));
        while self.recent.len() > KEEP {
            self.recent.pop_front();
        }
    }

    /// The crop closest to `time` (within 2 seconds), downscaled and encoded
    /// as PNG for storage.
    pub fn take_near(&mut self, time: Duration) -> Option<Vec<u8>> {
        let (idx, _) = self
            .recent
            .iter()
            .enumerate()
            .map(|(i, (t, _))| (i, t.abs_diff(time)))
            .filter(|&(_, d)| d <= Duration::from_secs(2))
            .min_by_key(|&(_, d)| d)?;
        let (_, crop) = self.recent.remove(idx)?;
        let small = crop.resize((crop.width / SCALE).max(1), (crop.height / SCALE).max(1));
        encode_png(&small)
    }

    /// The crop for a message at exact `time`, as PNG.
    pub fn take(&mut self, time: Duration) -> Option<Vec<u8>> {
        let i = self.recent.iter().position(|(t, _)| *t == time)?;
        let (_, crop) = self.recent.remove(i)?;
        let small = crop.resize((crop.width / SCALE).max(1), (crop.height / SCALE).max(1));
        encode_png(&small)
    }

    /// Up to 3 evenly-spaced settled crops within `[start, end]`, for rereading
    /// a message that failed the rule checker.
    pub fn crops_in_range(&self, start: Duration, end: Duration) -> Vec<Image> {
        let matches: Vec<&Image> = self
            .recent
            .iter()
            .filter(|(t, _)| *t >= start && *t <= end)
            .map(|(_, img)| img)
            .collect();
        match matches.len() {
            0 => Vec::new(),
            1..=3 => matches.into_iter().cloned().collect(),
            n => vec![
                matches[n / 4].clone(),
                matches[n / 2].clone(),
                matches[(n * 3) / 4].clone(),
            ],
        }
    }

    pub fn clear(&mut self) {
        self.recent.clear();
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
        assert!(keeper.take(ms(200)).is_some());
        let png = keeper.take(ms(100)).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert!(keeper.take(ms(100)).is_none());
        assert!(keeper.take(ms(300)).is_some());
    }
}
