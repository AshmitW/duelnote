//! Reads one frame: which screen it is, the HUD boxes and any battle message.

use std::{borrow::Cow, collections::HashMap};

use crate::{
    detect::TextDetector,
    image::Image,
    profile::{Profile, ProfileError, ScreenType},
    read::{ReadError, Reading, ReadingEngine},
    text,
};

/// Readings below this are treated as nothing there.
const MIN_CONFIDENCE: f32 = 0.6;
/// The second reader's reading counts from this confidence.
const SECOND_CONFIDENCE: f32 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BattleFormat {
    Singles,
    Doubles,
}

/// One HUD box: the name and HP text as read.
#[derive(Clone, Debug, PartialEq)]
pub struct HudBox {
    pub name: Reading,
    pub hp: Reading,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScreenReading {
    pub screen: ScreenType,
    /// From the header at team preview, or from the HUD in battle.
    pub format: Option<BattleFormat>,
    /// Opponent boxes, left then right. Singles fills only the right one.
    pub opponents: [Option<HudBox>; 2],
    /// Own boxes, left then right. Singles fills only the left one.
    pub own: [Option<HudBox>; 2],
    pub message: Option<Reading>,
    /// The frame was upside down and was read turned round.
    pub flipped: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ScreenError {
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error(transparent)]
    Profile(#[from] ProfileError),
}

/// A region's last look and reading, reused while its pixels stay the same.
struct Cached {
    thumb: Vec<u8>,
    reading: Reading,
}

/// Frames of "nothing recognised" before trying the frame turned round.
const FLIP_AFTER: u32 = 6;

pub struct ScreenReader {
    engine: Box<dyn ReadingEngine>,
    /// Reads Korean, which the main engine leaves out: asked only when the
    /// main reading of a region comes back empty or unsure.
    second: Option<Box<dyn ReadingEngine>>,
    detector: TextDetector,
    profile: Profile,
    cache: HashMap<String, Cached>,
    flipped: bool,
    unrecognised: u32,
    /// Read at team preview and kept until the results, since a fainted
    /// battler can leave a doubles battle showing one box a side.
    battle_format: Option<BattleFormat>,
}

impl ScreenReader {
    pub fn new(engine: Box<dyn ReadingEngine>, detector: TextDetector, profile: Profile) -> Self {
        ScreenReader {
            engine,
            second: None,
            detector,
            profile,
            cache: HashMap::new(),
            flipped: false,
            unrecognised: 0,
            battle_format: None,
        }
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Adds a second reader for what the main one can't read (Korean).
    pub fn set_second_reader(&mut self, engine: Box<dyn ReadingEngine>) {
        self.second = Some(engine);
        self.cache.clear();
    }

    /// Reads a crop that holds one name or label: the main reading, or the
    /// second reader's when the main one is empty or unsure and the second
    /// is sure.
    fn read_name_line(&mut self, crop: &Image, names: bool) -> Result<Reading, ScreenError> {
        let main = self.engine.read_line(crop)?;
        if !names {
            return Ok(main);
        }
        let letters = main.text.chars().filter(|c| c.is_alphanumeric()).count();
        if letters >= 2 && main.confidence >= MIN_CONFIDENCE {
            return Ok(main);
        }
        let Some(second) = self.second.as_mut() else {
            return Ok(main);
        };
        let other = second.read_line(crop)?;
        Ok(
            if other.confidence >= SECOND_CONFIDENCE && other.confidence > main.confidence {
                other
            } else {
                main
            },
        )
    }

    /// Switches layouts, for a source whose frame shape changed.
    /// Applies a layout correction (see `Profile::calibrate`).
    pub fn set_fit(&mut self, fit: Option<crate::profile::Fit>) {
        self.profile.fit = fit;
        self.cache.clear();
    }

    /// Sets how the game's menus scale (see `Profile::scale_by`).
    pub fn set_scale(&mut self, by: crate::profile::ScaleBy) {
        self.profile.scale_by = by;
        self.cache.clear();
    }

    pub fn set_profile(&mut self, profile: Profile) {
        self.profile = profile;
        self.cache.clear();
        self.flipped = false;
        self.unrecognised = 0;
    }

    pub fn read(&mut self, frame: &Image) -> Result<ScreenReading, ScreenError> {
        let image = if self.flipped {
            Cow::Owned(frame.rotate_180())
        } else {
            Cow::Borrowed(frame)
        };
        let image = image.as_ref();
        let screen = self.classify(image)?;
        if screen != ScreenType::Other {
            self.unrecognised = 0;
        } else {
            self.unrecognised += 1;
            if self.unrecognised >= FLIP_AFTER {
                self.unrecognised = 0;
                let other = if self.flipped {
                    frame.clone()
                } else {
                    frame.rotate_180()
                };
                let kept = std::mem::take(&mut self.cache);
                if self.classify(&other)? != ScreenType::Other {
                    self.flipped = !self.flipped;
                    self.cache.clear();
                    log::info!(
                        "the screen is {}",
                        if self.flipped {
                            "upside down"
                        } else {
                            "upright"
                        }
                    );
                    return self.read(frame);
                }
                self.cache = kept;
            }
        }

        match screen {
            ScreenType::TeamPreview => {
                let header = self.read_region(image, "battle_format")?;
                if text::similarity(&header.text, "Double Battle") > 0.75 {
                    self.battle_format = Some(BattleFormat::Doubles);
                } else if text::similarity(&header.text, "Single Battle") > 0.75 {
                    self.battle_format = Some(BattleFormat::Singles);
                }
            }
            ScreenType::Results => self.battle_format = None,
            _ => {}
        }
        let mut format = self.battle_format;

        let (mut opponents, mut own) = ([None, None], [None, None]);
        if matches!(screen, ScreenType::BattleIdle | ScreenType::MoveMenu) {
            opponents = [
                self.hud_box(image, "opp_name_left", "opp_hp_left")?,
                self.hud_box(image, "opp_name_right", "opp_hp_right")?,
            ];
            own = [
                self.hud_box(image, "own_name_a", "own_hp_a")?,
                self.hud_box(image, "own_name_b", "own_hp_b")?,
            ];
            // Joined mid-battle: guess from the boxes until a preview is seen.
            if format.is_none() {
                format = Some(if opponents[0].is_some() || own[1].is_some() {
                    BattleFormat::Doubles
                } else {
                    BattleFormat::Singles
                });
            }
        }

        let message = match screen {
            ScreenType::Other | ScreenType::BattleIdle => self.message(image)?,
            _ => None,
        };
        Ok(ScreenReading {
            screen,
            format,
            opponents,
            own,
            message,
            flipped: self.flipped,
        })
    }

    fn classify(&mut self, image: &Image) -> Result<ScreenType, ScreenError> {
        for i in 0..self.profile.screens.len() {
            let check = self.profile.screens[i].clone();
            let reading = self.read_region(image, &check.region)?;
            if reading.confidence < MIN_CONFIDENCE {
                continue;
            }
            if shows(&check, &reading.text) {
                return Ok(check.screen);
            }
        }
        Ok(ScreenType::Other)
    }

    fn hud_box(
        &mut self,
        image: &Image,
        name: &str,
        hp: &str,
    ) -> Result<Option<HudBox>, ScreenError> {
        let name = self.read_region(image, name)?;
        if !plausible_name(&name) {
            return Ok(None);
        }
        let hp = self.read_region(image, hp)?;
        Ok(Some(HudBox { name, hp }))
    }

    /// Reads a region, reusing the last reading when its pixels look the same.
    /// Every line of text on the frame, with where it is, for screens read
    /// without a layout (such as a team member's summary).
    pub fn read_all(
        &mut self,
        image: &Image,
    ) -> Result<Vec<(crate::image::PixelRect, Reading)>, ScreenError> {
        let mut boxes = self.detector.detect(image, 0.5)?;
        boxes.sort_by_key(|b| (b.rect.y, b.rect.x));
        let mut lines = Vec::new();
        for b in boxes {
            let reading = self.read_name_line(&image.crop(b.rect), true)?;
            if reading.confidence >= MIN_CONFIDENCE && !reading.text.trim().is_empty() {
                lines.push((b.rect, reading));
            }
        }
        Ok(lines)
    }

    /// Reads one named region of the profile as a line of text.
    pub fn read_named(&mut self, image: &Image, name: &str) -> Result<Reading, ScreenError> {
        self.read_region(image, name)
    }

    /// Rereads a kept full-resolution message-band crop (bypassing the frame
    /// cache), used when a voted reading broke a game rule.
    pub fn read_message_crop(&mut self, band: &Image) -> Result<Option<Reading>, ScreenError> {
        let line_height = band.height as f32 * 0.16;
        let mut lines: Vec<_> = self
            .detector
            .detect(band, 1.)?
            .into_iter()
            .filter(|b| b.rect.height as f32 >= line_height && b.rect.width > b.rect.height * 2)
            .collect();
        lines.sort_by_key(|b| b.rect.y);
        let mut text = String::new();
        let mut confidence: f32 = 1.;
        for line in lines {
            let reading = self.engine.read_line(&band.crop(line.rect))?;
            if reading.confidence < MIN_CONFIDENCE {
                continue;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&reading.text);
            confidence = confidence.min(reading.confidence);
        }
        let reading = Reading {
            confidence: if text.is_empty() { 0. } else { confidence },
            text,
        };
        Ok(useful_message(&reading))
    }

    /// Reads the game's own Battle Log panel when `ScreenType::BattleLog` is up:
    /// returns `(turn_number, lines)` if the panel changed since the last read.
    pub fn read_battle_log(
        &mut self,
        frame: &Image,
    ) -> Result<Option<(u16, Vec<String>)>, ScreenError> {
        let image = if self.flipped {
            Cow::Owned(frame.rotate_180())
        } else {
            Cow::Borrowed(frame)
        };
        let image = image.as_ref();
        let header = self.read_region(image, "log_turn")?;
        let turn: u16 = header
            .text
            .split_whitespace()
            .find_map(|w| w.parse::<u16>().ok())
            .filter(|&t| t > 0)
            .unwrap_or(0);
        if turn == 0 {
            return Ok(None);
        }
        // The scrollable battle-log modal occupies the centre 60% width and
        // 13%..86% height of the fitted game area.
        let panel_rect = crate::image::PixelRect {
            x: (image.width as f32 * 0.20) as u32,
            y: (image.height as f32 * 0.13) as u32,
            width: (image.width as f32 * 0.60) as u32,
            height: (image.height as f32 * 0.73) as u32,
        };
        let panel = image.crop(panel_rect);
        let thumb = thumbnail(&panel);
        if let Some(cached) = self.cache.get("battle_log_panel")
            && unchanged(&cached.thumb, &thumb)
        {
            return Ok(None);
        }
        self.cache.insert(
            "battle_log_panel".into(),
            Cached {
                thumb,
                reading: Reading {
                    text: String::new(),
                    confidence: 1.,
                },
            },
        );
        let boxes = self.detector.detect(&panel, 0.5)?;
        let mut items: Vec<(u32, String)> = Vec::new();
        for b in boxes {
            // Skip narrow badge pills ("HP Restored", "Fainted") on the left rail.
            if b.rect.width < b.rect.height * 3 {
                continue;
            }
            let reading = self.engine.read_line(&panel.crop(b.rect))?;
            if reading.confidence >= MIN_CONFIDENCE && !reading.text.trim().is_empty() {
                items.push((b.rect.y, reading.text));
            }
        }
        items.sort_by_key(|(y, _)| *y);
        Ok(Some((turn, items.into_iter().map(|(_, t)| t).collect())))
    }

    fn read_region(&mut self, image: &Image, name: &str) -> Result<Reading, ScreenError> {
        let region = *self.profile.region(name)?;
        let rect = self.profile.rect(&region, image.width, image.height);
        let crop = image.crop(rect);
        let thumb = thumbnail(&crop);
        if let Some(cached) = self.cache.get(name)
            && unchanged(&cached.thumb, &thumb)
        {
            return Ok(cached.reading.clone());
        }
        // Only regions that hold a name can hold Korean.
        let names = name.contains("_name") || name == "preview_trainer";
        let reading = self.read_name_line(&crop, names)?;
        self.cache.insert(
            name.to_string(),
            Cached {
                thumb,
                reading: reading.clone(),
            },
        );
        Ok(reading)
    }

    /// Finds the message line in the message band, if there is one.
    fn message(&mut self, image: &Image) -> Result<Option<Reading>, ScreenError> {
        let region = *self.profile.region("message")?;
        let band_rect = self.profile.rect(&region, image.width, image.height);
        let band = image.crop(band_rect);
        let thumb = thumbnail(&band);
        if let Some(cached) = self.cache.get("message")
            && unchanged(&cached.thumb, &thumb)
        {
            return Ok(useful_message(&cached.reading));
        }
        let line_height = band.height as f32 * 0.16;
        let mut lines: Vec<_> = self
            .detector
            .detect(&band, 1.)?
            .into_iter()
            .filter(|b| b.rect.height as f32 >= line_height && b.rect.width > b.rect.height * 2)
            .collect();
        lines.sort_by_key(|b| b.rect.y);
        let mut text = String::new();
        let mut confidence: f32 = 1.;
        for line in lines {
            let reading = self.engine.read_line(&band.crop(line.rect))?;
            if reading.confidence < MIN_CONFIDENCE {
                continue;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&reading.text);
            confidence = confidence.min(reading.confidence);
        }
        let reading = Reading {
            confidence: if text.is_empty() { 0. } else { confidence },
            text,
        };
        self.cache.insert(
            "message".into(),
            Cached {
                thumb,
                reading: reading.clone(),
            },
        );
        Ok(useful_message(&reading))
    }
}

/// An empty HUD slot shows only background, which reads as a few stray
/// symbols at best. Names are at least three letters, nearly all letters.
/// Whether a region's reading is the label a screen check looks for.
fn shows(check: &crate::profile::ScreenCheck, text: &str) -> bool {
    let seen = if check.prefix {
        text.chars()
            .take(check.text.chars().count())
            .collect::<String>()
    } else {
        text.to_string()
    };
    text::similarity(&seen, &check.text) >= check.min_similarity
}

fn plausible_name(reading: &Reading) -> bool {
    let letters = reading.text.chars().filter(|c| c.is_alphabetic()).count();
    let total = reading.text.chars().filter(|c| !c.is_whitespace()).count();
    reading.confidence >= 0.85 && letters >= 3 && letters * 10 >= total * 8
}

fn useful_message(reading: &Reading) -> Option<Reading> {
    (reading.confidence >= MIN_CONFIDENCE
        && reading.text.chars().filter(|c| c.is_alphabetic()).count() >= 4)
        .then(|| reading.clone())
}

/// A 16 by 8 grey thumbnail, enough to tell whether a region changed.
fn thumbnail(image: &Image) -> Vec<u8> {
    if image.width == 0 || image.height == 0 {
        return Vec::new();
    }
    image
        .resize(16, 8)
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| ((p[0] as u16 + p[1] as u16 + p[2] as u16) / 3) as u8)
        .collect()
}

fn unchanged(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && !a.is_empty()
        && a.iter()
            .zip(b)
            .map(|(x, y)| x.abs_diff(*y) as u32)
            .sum::<u32>()
            < a.len() as u32 * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_label_is_not_the_preview_title() {
        let profile = crate::profile::Profile::phone();
        let previews: Vec<_> = profile
            .screens
            .iter()
            .filter(|c| c.screen == ScreenType::TeamPreview)
            .collect();
        let any = |text: &str| previews.iter().any(|c| shows(c, text));
        assert!(any("Select 3 for battle"));
        assert!(any("Select 4 for battle"));
        assert!(!any("SELECTRIC"));
        assert!(!any("ELECTRIC"));
    }

    #[test]
    fn thumbnails_spot_changes() {
        let a = thumbnail(&Image::filled(100, 40, [100, 100, 100]));
        let b = thumbnail(&Image::filled(100, 40, [101, 100, 100]));
        let c = thumbnail(&Image::filled(100, 40, [140, 140, 140]));
        assert!(unchanged(&a, &b));
        assert!(!unchanged(&a, &c));
        assert!(!unchanged(&[], &[]));
    }

    #[test]
    fn empty_slots_are_not_names() {
        let r = |text: &str, confidence| Reading {
            text: text.into(),
            confidence,
        };
        assert!(plausible_name(&r("Tatsugiri", 0.99)));
        assert!(plausible_name(&r("Mr. Mime", 0.95)));
        for junk in ["15 回", "CC 2", "___ 一", "X网", "11 A"] {
            assert!(!plausible_name(&r(junk, 0.9)), "{junk}");
        }
        assert!(!plausible_name(&r("Tatsugiri", 0.5)));
    }

    #[test]
    fn short_or_doubtful_messages_are_dropped() {
        let r = |text: &str, confidence| Reading {
            text: text.into(),
            confidence,
        };
        assert!(useful_message(&r("Metagross fainted!", 0.97)).is_some());
        assert!(useful_message(&r("C", 0.99)).is_none());
        assert!(useful_message(&r("Metagross fainted!", 0.3)).is_none());
    }
}
