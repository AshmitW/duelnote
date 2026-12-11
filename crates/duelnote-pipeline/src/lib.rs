//! From frames to battles: reads each frame, votes on messages, matches
//! preview icons, feeds the tracker and hands back finished battles with
//! their evidence crops. The app and the replay tool both run this.

use std::collections::HashMap;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use duelnote_battle::scan::{Line, Summary, read_summary};
use duelnote_battle::{
    event::{Event, Format, Side},
    fixes::WordFixes,
    replay::checks,
    state::BattleState,
    storage::{Store, StoreError},
    tracker::{Observation, Phase, Tracker},
};
use duelnote_vision::{
    BattleFormat, EvidenceKeeper, HudBox, IconMatch, IconMatcher, IconRgba, Image, MessageVoter,
    PaddleOcr, Profile, ScreenReader, ScreenReading, ScreenType, SlotVotes, TextDetector, Voted,
};

/// A reading of their name on the preview screen counts from this confidence.
const TRAINER_CONFIDENCE: f32 = 0.6;

/// Health-box pictures are matched this often (frames), until known.
const HUD_ICON_EVERY: u32 = 3;
/// And against every cached picture only this often, as that is slow.
const HUD_ALL_EVERY: u32 = 30;

/// Until calibrated, the layout's labels are looked for this often (frames).
const CALIBRATE_EVERY: u32 = 20;

/// How often preview icons are matched while a preview is up.
const ICON_EVERY: Duration = Duration::from_millis(500);

pub struct Config {
    /// Holds the reading models (`pp-ocrv6-small-rec`, `pp-ocrv6-small-det`).
    pub models: PathBuf,
    /// The user's icon cache, when they have one.
    pub icons: Option<PathBuf>,
    /// Keep crops of unsure readings.
    pub keep_crops: bool,
    pub fixes: WordFixes,
    /// Preview slots the user named, as (species, PNG of the slot): matched
    /// alongside the icon cache, so a corrected icon is known next time.
    pub learned: Vec<(String, Vec<u8>)>,
}

/// One of their six preview slots as matched so far.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewSlot {
    /// Best guesses, best first.
    pub ranked: Vec<IconMatch>,
    pub sure: bool,
    /// What the user said it is, which wins over any guess.
    pub picked: Option<String>,
}

/// What a frame produced.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// A diagnostic line (screen changes, HUD reads, icon matches).
    Note(String),
    /// A message the voter settled on, before it is parsed.
    Message(Voted),
    Event(Event),
    /// Team preview as matched so far: their six slots, and their name once
    /// it has been read.
    Preview {
        doubles: bool,
        slots: Vec<PreviewSlot>,
        trainer: Option<String>,
        /// "casual" or "ranked", from the header.
        mode: Option<String>,
    },
    /// A battle ended. Crops are PNGs by event index, for the flagged ones.
    Finished {
        events: Vec<Event>,
        crops: Vec<(usize, Vec<u8>)>,
    },
}

pub struct Pipeline {
    reader: ScreenReader,
    icon_dir: Option<PathBuf>,
    icons: Option<IconMatcher>,
    preview: [SlotVotes; 6],
    preview_matched: Option<Duration>,
    /// The latest picture of each preview slot, kept for learning.
    preview_crops: [Option<Image>; 6],
    picks: [Option<String>; 6],
    learned: Vec<IconRgba>,
    /// The layout has been checked against labels on this screen.
    calibrated: bool,
    /// The frame height the preview matcher was sized for.
    icons_height: u32,
    /// Every cached picture, Mega forms included, for health boxes.
    hud_icons: Option<Vec<IconRgba>>,
    /// Health-box matchers: their previewed six, and everything.
    hud_theirs: Option<IconMatcher>,
    hud_all: Option<IconMatcher>,
    /// The frame height the health-box matchers were sized for.
    hud_height: u32,
    /// Per shown name: the last sure species and how many times in a row.
    hud_votes: HashMap<(Side, String), (String, u8)>,
    /// Their sure preview species, for the health-box matcher.
    hud_preview: Vec<String>,
    /// Your saved team's species, matched before every picture.
    own_species: Vec<String>,
    hud_yours: Option<IconMatcher>,
    /// The latest health-box picture per shown name, kept to learn from.
    hud_crops: HashMap<(Side, String), Image>,
    /// Readings of their name on the preview screen, with how often each came up.
    trainer_votes: Vec<(String, u32)>,
    /// Casual or Ranked, from the preview header.
    mode: Option<String>,
    voter: MessageVoter,
    last: Option<ScreenReading>,
    tracker: Tracker,
    last_time: Duration,
    evidence: Option<EvidenceKeeper>,
    fixes: WordFixes,
    /// Crops of messages voted in, by the time they were first read (ms).
    crops: Vec<(u64, Vec<u8>)>,
    busy: f64,
    frames: u32,
    out: Vec<Output>,
}

fn hud(boxes: &[Option<HudBox>; 2]) -> String {
    boxes
        .iter()
        .flatten()
        .map(|b| format!("{} {}", b.name.text, b.hp.text))
        .collect::<Vec<_>>()
        .join(" | ")
}

impl Pipeline {
    pub fn new(config: Config) -> Result<Self, String> {
        let ocr = PaddleOcr::load(&config.models.join("pp-ocrv6-small-rec"))
            .map_err(|e| e.to_string())?;
        let det = TextDetector::load(&config.models.join("pp-ocrv6-small-det"))
            .map_err(|e| e.to_string())?;
        let learned: Vec<IconRgba> = config
            .learned
            .iter()
            .filter_map(|(name, png)| IconRgba::from_png(name, png))
            .collect();
        let icons = config.icons.as_deref().and_then(|dir| {
            let p = Profile::phone();
            load_matcher(dir, &learned, &p, p.reference[1] as u32)
        });
        Ok(Self {
            reader: ScreenReader::new(Box::new(ocr), det, Profile::phone()),
            icon_dir: config.icons,
            icons,
            preview: Default::default(),
            preview_matched: None,
            preview_crops: Default::default(),
            picks: Default::default(),
            learned,
            trainer_votes: Vec::new(),
            calibrated: false,
            icons_height: 0,
            hud_icons: None,
            hud_theirs: None,
            hud_all: None,
            hud_height: 0,
            hud_votes: HashMap::new(),
            hud_preview: Vec::new(),
            hud_crops: HashMap::new(),
            own_species: Vec::new(),
            hud_yours: None,
            mode: None,
            voter: MessageVoter::new(),
            last: None,
            tracker: Tracker::new(),
            last_time: Duration::ZERO,
            evidence: config.keep_crops.then(EvidenceKeeper::new),
            fixes: config.fixes,
            crops: Vec::new(),
            busy: 0.,
            frames: 0,
            out: Vec::new(),
        })
    }

    /// The battle as read so far.
    pub fn state(&self) -> &BattleState {
        self.tracker.state()
    }

    pub fn set_fixes(&mut self, fixes: WordFixes) {
        self.fixes = fixes;
    }

    /// Frames read and the average time a frame took, in milliseconds.
    pub fn stats(&self) -> (u32, f64) {
        (self.frames, self.busy * 1e3 / self.frames.max(1) as f64)
    }

    fn note(&mut self, line: String) {
        self.out.push(Output::Note(line));
    }

    pub fn frame(&mut self, time: Duration, image: &Image) -> Result<Vec<Output>, String> {
        let shape = Profile::for_frame(image.width, image.height);
        let new_shape = shape.name != self.reader.profile().name;
        if new_shape || image.height != self.icons_height {
            if new_shape {
                let beta = if shape.beta { " (beta)" } else { "" };
                self.note(format!("layout  {}{beta}", shape.name));
            }
            self.icons_height = image.height;
            self.icons = self
                .icon_dir
                .as_deref()
                .and_then(|d| load_matcher(d, &self.learned, &shape, image.height));
            if new_shape {
                self.reader.set_profile(shape);
                self.calibrated = false;
            }
        }
        // Until the layout lines up with this screen, look for its labels now
        // and then, and correct every region from where they are.
        if !self.calibrated && self.frames.is_multiple_of(CALIBRATE_EVERY) {
            self.calibrate(image);
        }
        let t = Instant::now();
        let now = self.reader.read(image).map_err(|e| e.to_string())?;
        self.busy += t.elapsed().as_secs_f64();
        self.frames += 1;
        self.last_time = time;
        let at = format!("{:7.2}s", time.as_secs_f64());
        let previous = self.last.take();
        let last = previous.as_ref();
        if last.map(|l| l.screen) != Some(now.screen)
            || last.map(|l| l.flipped) != Some(now.flipped)
        {
            let flip = if now.flipped { " (upside down)" } else { "" };
            self.note(format!(
                "{at}  screen  {:?}{flip}{}",
                now.screen,
                now.format.map(|f| format!(" {f:?}")).unwrap_or_default()
            ));
            let phase = phase(now.screen);
            let format = now.format.map(format_of);
            self.observe(time, Observation::Screen { phase, format });
        }
        if let Some(evidence) = &mut self.evidence {
            evidence.frame(
                time,
                image,
                self.reader.profile(),
                now.message.as_ref().map(|r| r.text.as_str()),
                now.flipped,
            );
        }
        if let Some(voted) = self.voter.push(time, now.message.as_ref()) {
            self.message(voted);
        }
        let (opp, own) = (hud(&now.opponents), hud(&now.own));
        if !opp.is_empty() && last.map(|l| hud(&l.opponents)) != Some(opp.clone()) {
            self.note(format!("{at}  them    {opp}"));
        }
        if !own.is_empty() && last.map(|l| hud(&l.own)) != Some(own.clone()) {
            self.note(format!("{at}  you     {own}"));
        }
        for (side, boxes) in [(Side::Opponent, &now.opponents), (Side::Own, &now.own)] {
            for b in boxes.iter().flatten() {
                let hud = Observation::Hud {
                    side,
                    name: b.name.text.clone(),
                    hp: b.hp.text.clone(),
                    confidence: b.name.confidence.min(b.hp.confidence),
                };
                self.observe(time, hud);
            }
        }
        if matches!(now.screen, ScreenType::BattleIdle | ScreenType::MoveMenu)
            && self.frames.is_multiple_of(HUD_ICON_EVERY)
        {
            self.match_hud_icons(time, image, &now);
        }
        let in_preview = now.screen == ScreenType::TeamPreview;
        if in_preview
            && let Some(matcher) = &self.icons
            && self.preview_matched.is_none_or(|t| time >= t + ICON_EVERY)
        {
            self.preview_matched = Some(time);
            let profile = self.reader.profile();
            for (slot, votes) in self.preview.iter_mut().enumerate() {
                if let Ok(region) = profile.region(&format!("opp_icon_{}", slot + 1)) {
                    let crop = image.crop(profile.rect(region, image.width, image.height));
                    votes.add(&matcher.rank(&crop, 5));
                    self.preview_crops[slot] = Some(crop);
                }
            }
            if let Ok(reading) = self.reader.read_named(image, "preview_trainer")
                && reading.confidence >= TRAINER_CONFIDENCE
            {
                let text = self.fixes.apply(reading.text.trim());
                if !text.is_empty() {
                    match self.trainer_votes.iter_mut().find(|(t, _)| *t == text) {
                        Some((_, n)) => *n += 1,
                        None => self.trainer_votes.push((text, 1)),
                    }
                }
            }
            if self.mode.is_none()
                && let Ok(reading) = self.reader.read_named(image, "battle_mode")
            {
                let text = reading.text.to_lowercase();
                self.mode = if text.contains("ranked") {
                    Some("ranked".into())
                } else if text.contains("casual") {
                    Some("casual".into())
                } else {
                    None
                };
            }
            let slots = self.preview_slots();
            let doubles = now.format == Some(BattleFormat::Doubles);
            let trainer = self
                .trainer_votes
                .iter()
                .max_by_key(|(_, n)| *n)
                .map(|(t, _)| t.clone());
            self.out.push(Output::Preview {
                doubles,
                slots,
                trainer,
                mode: self.mode.clone(),
            });
        } else if !in_preview && self.preview_matched.take().is_some() {
            self.end_preview(time, &at, now.format.or(last.and_then(|l| l.format)));
        }
        self.last = Some(now);
        Ok(std::mem::take(&mut self.out))
    }

    /// Ends whatever is in progress, as when the source stops.
    pub fn finish(&mut self) -> Vec<Output> {
        let end = self.last_time;
        if self.preview_matched.take().is_some() {
            let format = self.last.as_ref().and_then(|l| l.format);
            self.end_preview(end, "    end ", format);
        }
        if let Some(voted) = self.voter.flush() {
            self.message(voted);
        }
        let events = self.tracker.finish(end);
        self.out.extend(events.into_iter().map(Output::Event));
        self.take_finished();
        std::mem::take(&mut self.out)
    }

    fn observe(&mut self, time: Duration, observation: Observation) {
        let events = self.tracker.observe(time, observation);
        self.out.extend(events.into_iter().map(Output::Event));
        self.take_finished();
    }

    fn take_finished(&mut self) {
        for events in self.tracker.take_finished() {
            let flagged = checks(&events);
            let crops = events
                .iter()
                .enumerate()
                .filter(|(i, _)| flagged[*i])
                .filter_map(|(i, e)| {
                    let (_, png) = self.crops.iter().find(|(t, _)| *t == e.time_ms)?;
                    Some((i, png.clone()))
                })
                .collect();
            self.crops.clear();
            self.out.push(Output::Finished { events, crops });
        }
    }

    fn message(&mut self, voted: Voted) {
        if let Some(png) = self.evidence.as_mut().and_then(|e| e.take(voted.time)) {
            self.crops.push((voted.time.as_millis() as u64, png));
        }
        let confidence = voted.votes as f32 / voted.frames.max(1) as f32;
        let text = self.fixes.apply(&voted.text);
        let time = voted.time;
        self.out.push(Output::Message(voted));
        self.observe(time, Observation::Message { text, confidence });
    }

    fn preview_slots(&self) -> Vec<PreviewSlot> {
        self.preview
            .iter()
            .zip(&self.picks)
            .map(|(votes, picked)| {
                let ranked = votes.ranked(3);
                PreviewSlot {
                    sure: duelnote_vision::is_sure(&ranked),
                    ranked,
                    picked: picked.clone(),
                }
            })
            .collect()
    }

    /// Finds the layout's labels on the frame and corrects the regions from
    /// them. Done once two or more are found.
    fn calibrate(&mut self, image: &Image) {
        let Ok(lines) = self.scan_lines(image) else {
            return;
        };
        let found: Vec<duelnote_vision::Found> = lines
            .iter()
            .map(|l| duelnote_vision::Found {
                text: l.text.clone(),
                x: l.x as f32,
                y: l.y as f32,
                width: l.width as f32,
                height: l.height as f32,
            })
            .collect();
        let mut profile = self.reader.profile().clone();
        profile.fit = None;
        let labels = profile.screens.iter().filter(|c| {
            found.iter().any(|f| {
                let n = |t: &str| t.to_lowercase().replace(' ', "");
                n(&f.text).starts_with(&n(&c.text))
            })
        });
        let enough = labels.count() >= 2;
        let full = |f: &duelnote_vision::Fit| f.left == 0. && f.width == image.width as f32;
        if let Some(fit) = profile.calibrate(&found, image.width, image.height) {
            if full(&fit) {
                self.reader.set_fit(None);
                self.calibrated = enough;
                return;
            }
            self.note(format!(
                "layout  game area from x {:.0} to {:.0}",
                fit.left,
                fit.left + fit.width
            ));
            self.reader.set_fit(Some(fit));
            self.calibrated = enough;
        }
    }

    /// Reads one region of the current layout, for checking a layout by hand.
    pub fn read_region(&mut self, image: &Image, name: &str) -> String {
        self.reader
            .read_named(image, name)
            .map(|r| r.text)
            .unwrap_or_default()
    }

    /// Every line of text on the frame.
    pub fn scan_lines(&mut self, image: &Image) -> Result<Vec<Line>, String> {
        let read = self.reader.read_all(image).map_err(|e| e.to_string())?;
        Ok(read
            .iter()
            .map(|(r, reading)| Line {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
                text: reading.text.clone(),
            })
            .collect())
    }

    /// Reads a team member's summary screen, and the member
    /// it's for. `species` are the names to look for; when several show (the
    /// member list), the one on the brightest, greenest box is the one chosen.
    pub fn scan_frame(
        &mut self,
        image: &Image,
        species: &[String],
    ) -> Result<Option<(Option<String>, Summary)>, String> {
        let lines = self.scan_lines(image)?;
        let Some(page) = read_summary(&lines) else {
            return Ok(None);
        };
        let named: Vec<(&Line, &String)> = lines
            .iter()
            .filter_map(|l| {
                species
                    .iter()
                    .find(|s| duelnote_battle::names::similarity(&l.text, s) >= 0.9)
                    .map(|s| (l, s))
            })
            .collect();
        // Behind a chosen member's name the box is lit: green well above blue.
        let lit = |l: &Line| {
            let (mut sum, mut n) = (0i64, 0i64);
            for y in (l.y..l.y + l.height).step_by(4) {
                for x in (l.x..l.x + l.width).step_by(4) {
                    if x < image.width && y < image.height {
                        let [r, g, b] = image.pixel(x, y);
                        sum += i64::from(g) + i64::from(r) / 2 - i64::from(b);
                        n += 1;
                    }
                }
            }
            sum / n.max(1)
        };
        let member = named
            .iter()
            .max_by_key(|(l, _)| lit(l))
            .map(|(_, s)| (*s).clone());
        Ok(Some((member, page)))
    }

    /// The user named a preview slot. Returns the slot's picture as a PNG, to
    /// keep as a learned icon; it is also matched from now on.
    pub fn pick(&mut self, slot: usize, species: &str) -> Option<Vec<u8>> {
        if slot >= 6 || self.preview_matched.is_none() {
            return None;
        }
        self.picks[slot] = Some(species.to_string());
        let png = self.preview_crops[slot]
            .as_ref()
            .and_then(duelnote_vision::encode_png)?;
        if let Some(icon) = IconRgba::from_png(species, &png) {
            self.learned.push(icon);
            let profile = self.reader.profile().clone();
            self.icons = self
                .icon_dir
                .as_deref()
                .and_then(|d| load_matcher(d, &self.learned, &profile, self.icons_height));
        }
        Some(png)
    }

    /// Your likely species: the saved team being played, or all your saved
    /// teams. Your health boxes are matched against these first.
    pub fn set_own_species(&mut self, mut species: Vec<String>) {
        species.sort();
        species.dedup();
        if species != self.own_species {
            self.own_species = species;
            self.hud_yours = None;
        }
    }

    /// The user said which species a battler is. Returns its health-box
    /// picture as a PNG when one was seen, to keep as a learned icon.
    pub fn name_battler(
        &mut self,
        time: Duration,
        side: Side,
        shown: &str,
        species: &str,
    ) -> Option<Vec<u8>> {
        let key = (side, duelnote_battle::names::normalize(shown));
        self.hud_votes.insert(key.clone(), (species.to_string(), 2));
        self.observe(
            time,
            Observation::Identified {
                side,
                name: shown.to_string(),
                species: species.to_string(),
            },
        );
        self.hud_crops
            .remove(&key)
            .as_ref()
            .and_then(duelnote_vision::encode_png)
    }

    /// Notes the preview's icons and hands the sure ones to the tracker.
    fn end_preview(&mut self, time: Duration, at: &str, format: Option<BattleFormat>) {
        let mut opponents = Vec::new();
        let picks = std::mem::take(&mut self.picks);
        self.preview_crops = Default::default();
        self.trainer_votes.clear();
        self.mode = None;
        for (slot, votes) in std::mem::take(&mut self.preview).iter().enumerate() {
            let ranked = votes.ranked(3);
            let sure = duelnote_vision::is_sure(&ranked);
            if let Some(name) = &picks[slot] {
                self.note(format!("{at}  icon {}  picked  {name}", slot + 1));
                opponents.push(Some(name.clone()));
                continue;
            }
            let list: Vec<String> = ranked
                .iter()
                .map(|m| format!("{} {:.2}", m.name, m.score))
                .collect();
            let label = if sure { "sure" } else { "unsure" };
            self.note(format!(
                "{at}  icon {}  {label:6}  {}",
                slot + 1,
                list.join(", ")
            ));
            opponents.push(sure.then(|| ranked[0].name.clone()));
        }
        let format = format.map(format_of).unwrap_or(Format::Singles);
        self.hud_preview = opponents.iter().flatten().cloned().collect();
        self.hud_theirs = None;
        self.hud_votes.clear();
        self.hud_crops.clear();
        self.observe(time, Observation::Preview { format, opponents });
    }

    /// Matches the picture in each health box whose battler isn't known yet.
    /// Two sure matches in a row name the species behind the shown name.
    fn match_hud_icons(&mut self, time: Duration, image: &Image, now: &ScreenReading) {
        let Some(dir) = self.icon_dir.clone() else {
            return;
        };
        let icons = self.hud_icons.get_or_insert_with(|| load_all_icons(&dir));
        if icons.is_empty() {
            return;
        }
        // The pictures are drawn about 80 to 140 pixels wide on the reference.
        let profile = self.reader.profile();
        let scale = image.height as f32 / profile.reference[1];
        let sizes: Vec<f32> = [80., 95., 110., 125., 140.]
            .iter()
            .map(|s| s * scale)
            .collect();
        if self.hud_height != image.height {
            self.hud_height = image.height;
            self.hud_theirs = None;
            self.hud_all = None;
        }
        let base = |n: &str| duelnote_battle::names::normalize(duelnote_vision::base_species(n));
        // A short list per side, with Mega forms: a box shows the Mega art
        // once it has Mega Evolved.
        let short = |names: &[String]| -> Vec<IconRgba> {
            let bases: Vec<String> = names
                .iter()
                .map(|n| base(&n.to_lowercase().replace(' ', "-")))
                .collect();
            icons
                .iter()
                .filter(|i| bases.contains(&base(&i.name)))
                .cloned()
                .collect()
        };
        if self.hud_theirs.is_none() && !self.hud_preview.is_empty() {
            self.hud_theirs = Some(IconMatcher::new(&short(&self.hud_preview), &sizes, 0.5));
        }
        if self.hud_yours.is_none() && !self.own_species.is_empty() {
            self.hud_yours = Some(IconMatcher::new(&short(&self.own_species), &sizes, 0.5));
        }
        // Every picture is slow to match: only now and then, when the short
        // list didn't settle it.
        let try_all = self.frames.is_multiple_of(HUD_ALL_EVERY);
        let mut found = Vec::new();
        let boxes = [
            (
                Side::Opponent,
                &now.opponents,
                ["opp_hud_icon_left", "opp_hud_icon_right"],
            ),
            (Side::Own, &now.own, ["own_hud_icon_a", "own_hud_icon_b"]),
        ];
        for (side, readings, regions) in boxes {
            for (reading, region) in readings.iter().zip(regions) {
                let Some(b) = reading else { continue };
                let name = b.name.text.trim().to_string();
                let key = (side, duelnote_battle::names::normalize(&name));
                if key.1.chars().count() < 2 || self.hud_votes.get(&key).is_some_and(|v| v.1 >= 2) {
                    continue;
                }
                let Ok(r) = profile.region(region) else {
                    continue;
                };
                let crop = image.crop(profile.rect(r, image.width, image.height));
                let short_list = match side {
                    Side::Opponent => self.hud_theirs.as_ref(),
                    Side::Own => self.hud_yours.as_ref(),
                };
                let mut ranked = short_list.map(|m| m.rank(&crop, 5)).unwrap_or_default();
                let mut sure = duelnote_vision::is_sure(&ranked);
                if !sure && try_all {
                    let all = self
                        .hud_all
                        .get_or_insert_with(|| IconMatcher::new(icons, &sizes, 0.5));
                    ranked = all.rank(&crop, 5);
                    sure = duelnote_vision::is_sure(&ranked);
                }
                self.hud_crops.insert(key.clone(), crop);
                if !sure {
                    continue;
                }
                let best = ranked[0].name.clone();
                let vote = self.hud_votes.entry(key).or_insert((best.clone(), 0));
                if vote.0 == best {
                    vote.1 += 1;
                } else {
                    *vote = (best.clone(), 1);
                }
                if vote.1 == 2 {
                    found.push((side, name, best));
                }
            }
        }
        for (side, name, species) in found {
            let at = format!("{:7.2}s", time.as_secs_f64());
            self.note(format!("{at}  picture {name} is {species}"));
            self.observe(
                time,
                Observation::Identified {
                    side,
                    name,
                    species,
                },
            );
        }
    }
}

/// Saves a finished battle and its crops. Returns the battle's id.
pub fn save(
    store: &mut Store,
    started_at: i64,
    source: &str,
    events: &[Event],
    crops: &[(usize, Vec<u8>)],
) -> Result<i64, StoreError> {
    let id = store.save(started_at, source, events)?;
    for (seq, png) in crops {
        store.save_crop(id, *seq, png, started_at)?;
    }
    Ok(id)
}

fn phase(screen: ScreenType) -> Phase {
    use ScreenType as S;
    match screen {
        S::TeamPreview => Phase::Preview,
        S::BattleIdle | S::MoveMenu | S::TargetPanel => Phase::Choosing,
        S::Results => Phase::Results,
        _ => Phase::Other,
    }
}

fn format_of(format: BattleFormat) -> Format {
    match format {
        BattleFormat::Singles => Format::Singles,
        BattleFormat::Doubles => Format::Doubles,
    }
}

/// The icon cache plus what the user taught it.
fn load_matcher(
    dir: &Path,
    learned: &[IconRgba],
    profile: &Profile,
    height: u32,
) -> Option<IconMatcher> {
    let mut icons = load_icon_list(dir)?;
    icons.extend(learned.iter().cloned());
    Some(IconMatcher::new(&icons, &[icon_size(profile, height)], 0.5))
}

/// How wide preview icons are drawn on a frame this high: the profile gives
/// it for its reference frame, and the game scales its menus with height.
fn icon_size(profile: &Profile, height: u32) -> f32 {
    profile.icon_size * height as f32 / profile.reference[1]
}

/// Loads the local icon cache, if there is one.
pub fn load_icons(dir: &Path, profile: &Profile) -> Option<IconMatcher> {
    let icons = load_icon_list(dir)?;
    Some(IconMatcher::new(&icons, &[profile.icon_size], 0.5))
}

/// Every cached icon, Mega forms included.
fn load_all_icons(dir: &Path) -> Vec<IconRgba> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_stem()?.to_string_lossy().into_owned();
            IconRgba::from_png(&name, &std::fs::read(&path).ok()?)
        })
        .collect()
}

/// The cached icons. Mega forms never show at team preview, so they are left out.
fn load_icon_list(dir: &Path) -> Option<Vec<IconRgba>> {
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
    (!icons.is_empty()).then_some(icons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use duelnote_battle::{event::EventKind, message::parse};

    #[test]
    fn saves_battles_with_their_crops() {
        let mut store = Store::in_memory().unwrap();
        let ev = |text: &str| Event {
            turn: 0,
            time_ms: 0,
            side: None,
            kind: EventKind::Message(parse(text)),
            raw: Some(text.into()),
            confidence: 0.3,
            hp_before: None,
            hp_after: None,
        };
        let id = save(
            &mut store,
            5,
            "test",
            &[ev("Go! Latias!")],
            &[(0, vec![1, 2])],
        )
        .unwrap();
        assert_eq!(store.crop(id, 0).unwrap(), Some(vec![1, 2]));
    }
}
