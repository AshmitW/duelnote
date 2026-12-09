//! `--vision`: runs the screen reader over the frames and prints what changes.

use std::{
    path::Path,
    time::{Duration, Instant},
};

/// How often preview icons are matched while a preview is up.
const ICON_EVERY: Duration = Duration::from_millis(500);

use duelnote_capture::Frame;
use duelnote_vision::{
    HudBox, IconMatcher, IconRgba, Image, MessageVoter, PaddleOcr, Profile, ScreenReader,
    ScreenReading, SlotVotes, TextDetector, Voted,
};

pub struct VisionLog {
    reader: ScreenReader,
    icon_dir: std::path::PathBuf,
    icons: Option<IconMatcher>,
    /// Per-slot matches while a team preview is up, and when it last matched.
    preview: [SlotVotes; 6],
    preview_matched: Option<Duration>,
    voter: MessageVoter,
    last: Option<ScreenReading>,
    busy: f64,
    frames: u32,
}

fn hud(boxes: &[Option<HudBox>; 2]) -> String {
    boxes
        .iter()
        .flatten()
        .map(|b| format!("{} {}", b.name.text, b.hp.text))
        .collect::<Vec<_>>()
        .join(" | ")
}

impl VisionLog {
    pub fn new(models: &Path) -> Result<Self, String> {
        let ocr = PaddleOcr::load(&models.join("pp-ocrv6-small-rec")).map_err(|e| e.to_string())?;
        let det =
            TextDetector::load(&models.join("pp-ocrv6-small-det")).map_err(|e| e.to_string())?;
        let icon_dir = models.join("../icon-cache");
        let icons = load_icons(&icon_dir, &Profile::phone());
        Ok(VisionLog {
            icon_dir,
            icons,
            preview: Default::default(),
            preview_matched: None,
            reader: ScreenReader::new(Box::new(ocr), det, Profile::phone()),
            voter: MessageVoter::new(),
            last: None,
            busy: 0.,
            frames: 0,
        })
    }

    pub fn frame(&mut self, frame: &Frame) -> Result<(), String> {
        let image = Image::new(frame.width, frame.height, frame.rgb.to_vec());
        let shape = Profile::for_frame(frame.width, frame.height);
        if shape.name != self.reader.profile().name {
            let beta = if shape.beta { " (beta)" } else { "" };
            println!("layout  {}{beta}", shape.name);
            self.icons = load_icons(&self.icon_dir, &shape);
            self.reader.set_profile(shape);
        }
        let t = Instant::now();
        let now = self.reader.read(&image).map_err(|e| e.to_string())?;
        self.busy += t.elapsed().as_secs_f64();
        self.frames += 1;
        let at = format!("{:7.2}s", frame.time.as_secs_f64());
        let last = self.last.as_ref();
        if last.map(|l| l.screen) != Some(now.screen)
            || last.map(|l| l.flipped) != Some(now.flipped)
        {
            let flip = if now.flipped { " (upside down)" } else { "" };
            println!(
                "{at}  screen  {:?}{flip}{}",
                now.screen,
                now.format.map(|f| format!(" {f:?}")).unwrap_or_default()
            );
        }
        if let Some(voted) = self.voter.push(frame.time, now.message.as_ref()) {
            print_message(&voted);
        }
        let (opp, own) = (hud(&now.opponents), hud(&now.own));
        if !opp.is_empty() && last.map(|l| hud(&l.opponents)) != Some(opp.clone()) {
            println!("{at}  them    {opp}");
        }
        if !own.is_empty() && last.map(|l| hud(&l.own)) != Some(own.clone()) {
            println!("{at}  you     {own}");
        }
        let in_preview = now.screen == duelnote_vision::ScreenType::TeamPreview;
        if in_preview
            && let Some(matcher) = &self.icons
            && self
                .preview_matched
                .is_none_or(|t| frame.time >= t + ICON_EVERY)
        {
            self.preview_matched = Some(frame.time);
            let profile = self.reader.profile();
            for (slot, votes) in self.preview.iter_mut().enumerate() {
                if let Ok(region) = profile.region(&format!("opp_icon_{}", slot + 1)) {
                    let crop = image.crop(profile.rect(region, image.width, image.height));
                    votes.add(&matcher.rank(&crop, 5));
                }
            }
        } else if !in_preview && self.preview_matched.take().is_some() {
            self.print_icons(&at);
        }
        self.last = Some(now);
        Ok(())
    }

    fn print_icons(&mut self, at: &str) {
        for (slot, votes) in std::mem::take(&mut self.preview).iter().enumerate() {
            let ranked = votes.ranked(3);
            let sure = if duelnote_vision::is_sure(&ranked) {
                "sure"
            } else {
                "unsure"
            };
            let list: Vec<String> = ranked
                .iter()
                .map(|m| format!("{} {:.2}", m.name, m.score))
                .collect();
            println!("{at}  icon {}  {sure:6}  {}", slot + 1, list.join(", "));
        }
    }

    pub fn summary(&mut self) -> String {
        if self.preview_matched.take().is_some() {
            self.print_icons("    end ");
        }
        if let Some(voted) = self.voter.flush() {
            print_message(&voted);
        }
        format!(
            "vision: {} frames, {:.0} ms a frame on average",
            self.frames,
            self.busy * 1e3 / self.frames.max(1) as f64
        )
    }
}

fn print_message(voted: &Voted) {
    println!(
        "{:7.2}s  message {:?} ({}/{} frames)\n           event   {:?}",
        voted.time.as_secs_f64(),
        voted.text,
        voted.votes,
        voted.frames,
        duelnote_battle::message::parse(&voted.text)
    );
}

/// Loads the local icon cache, if there is one. Mega forms never show at
/// team preview, so they are left out.
fn load_icons(dir: &Path, profile: &Profile) -> Option<IconMatcher> {
    let mut icons = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let name = path.file_stem()?.to_string_lossy().into_owned();
        if name.contains("-mega") {
            continue;
        }
        if let Some(icon) = std::fs::read(&path)
            .ok()
            .and_then(|b| IconRgba::from_png(&name, &b))
        {
            icons.push(icon);
        }
    }
    (!icons.is_empty()).then(|| IconMatcher::new(&icons, &[profile.icon_size], 0.5))
}
