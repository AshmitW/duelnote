//! From frames to battles: reads each frame, votes on messages, matches
//! preview icons, feeds the tracker and hands back finished battles with
//! their evidence crops. The app and the replay tool both run this.

use std::collections::HashMap;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use duelnote_battle::scan::{Line, Summary, read_summary_with, read_team_items, read_team_list};
use duelnote_battle::{
    event::{Event, EventKind, Format, Side},
    fixes::WordFixes,
    replay::checks,
    rules::{CheckResult, RuleData, check_message},
    state::BattleState,
    storage::{Store, StoreError},
    team::TeamMember,
    tracker::{Observation, Phase, Tracker},
};
use duelnote_vision::{
    BattleFormat, EvidenceKeeper, Fit, HudBox, IconMatch, IconMatcher, IconRgba, Image,
    ItemMatcher, MessageVoter, PaddleOcr, PixelRect, Profile, ScaleBy, ScreenReader, ScreenReading,
    ScreenType, SlotVotes, TextDetector, Voted, is_sure_item,
};

/// A reading of their name on the preview screen counts from this confidence.
const TRAINER_CONFIDENCE: f32 = 0.6;

/// Health-box pictures are matched this often (frames), until known.
const HUD_ICON_EVERY: u32 = 3;
/// And against every cached picture only this often, as that is slow.
const HUD_ALL_EVERY: u32 = 30;

/// Minimum score for a short-list HUD match: a tiny 5–6 species shortlist
/// can satisfy `SURE_MARGIN` by chance when the true species is missing from
/// the list, so weaker short-list hits defer to the full-catalog matcher.
const HUD_SHORT_SCORE: f32 = 0.48;

/// Until the layout settles, its labels are looked for this often (frames),
/// doubling up to `CALIBRATE_MOST` while checks find nothing new.
const CALIBRATE_EVERY: u32 = 20;
const CALIBRATE_MOST: u32 = 80;
/// Checks in a row that must agree on the layout before it is settled.
const CALIBRATE_AGREE: u8 = 3;

/// How often preview icons are matched while a preview is up.
const ICON_EVERY: Duration = Duration::from_millis(500);

/// Everything read off a frame during team scan: the active summary panel (if
/// one is open) plus any `(species, held_item)` pairs visible in a team list.
#[derive(Debug, Clone, Default)]
pub struct ScanRead {
    pub active: Option<(Option<String>, Summary)>,
    pub team_items: Vec<(String, String)>,
    pub team_species: Vec<String>,
}

pub struct Config {
    /// Holds the reading models (`pp-ocrv6-small-rec`, `pp-ocrv6-small-det`,
    /// and `korean-pp-ocrv5-mobile-rec` for Korean names).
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
    /// The layout has been checked against labels on this screen often
    /// enough (see `CALIBRATE_AGREE`) to stop checking.
    calibrated: bool,
    /// Checks in a row that agreed on the layout, each with enough labels.
    agreeing: u8,
    /// Frames between checks, and the frame of the next one.
    check_gap: u32,
    next_check: u32,
    /// The frame size the layout was checked for.
    frame_size: (u32, u32),
    /// The game's scale the picture matchers were built for.
    icons_scale: f32,
    /// Battle messages read, and frames with a health box read, since the
    /// layout last changed: many of one and none of the other mean the
    /// layout is wrong.
    messages_seen: u32,
    health_seen: u32,
    /// Times the scaling was switched because health boxes didn't read.
    scale_tries: u8,
    /// Every observation with its time in ms, when asked for, to replay the
    /// battle logic later without reading the video again.
    recorded: Option<Vec<(u64, Observation)>>,
    /// Every cached picture, Mega forms included, for health boxes.
    hud_icons: Option<Vec<IconRgba>>,
    /// Health-box matchers: their previewed six, and everything.
    hud_theirs: Option<IconMatcher>,
    hud_all: Option<IconMatcher>,
    /// Per shown name: accumulated SlotVotes and frame count for health-box portraits.
    hud_slot_votes: HashMap<(Side, String), (SlotVotes, u8)>,
    /// Shown names already identified to a species (or named by the user).
    hud_done: HashMap<(Side, String), String>,
    /// Their sure preview species, for the health-box matcher.
    hud_preview: Vec<String>,
    /// True when Team Preview recognised all 6 opponent icons, so Battle HUD
    /// matching stays locked strictly to that roster (+ Mega forms).
    hud_preview_complete: bool,
    /// Your saved team's species, matched before every picture.
    own_species: Vec<String>,
    /// True when your own Team Preview scanned all 6 members.
    own_preview_complete: bool,
    hud_yours: Option<IconMatcher>,
    /// Cached held-item icons for Box left-rail team scanning.
    item_icons: Option<Vec<IconRgba>>,
    /// Built colour matcher keyed by the rounded left-rail row spacing `dy`.
    item_matcher: Option<(u32, ItemMatcher)>,

    /// Readings of their name on the preview screen, with how often each came up.
    trainer_votes: Vec<(String, u32)>,
    /// Casual or Ranked, from the preview header.
    mode: Option<String>,
    /// Battle format seen during team preview, preserved across transitions.
    preview_format: Option<BattleFormat>,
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
            load_matcher(dir, &learned, &p, 1.)
        });
        let mut reader = ScreenReader::new(Box::new(ocr), det, Profile::phone());
        // Korean names, which the main reader leaves out. Optional, so a
        // build without it still reads everything else.
        if let Ok(korean) = PaddleOcr::load(&config.models.join("korean-pp-ocrv5-mobile-rec")) {
            reader.set_second_reader(Box::new(korean));
        }
        Ok(Self {
            reader,
            icon_dir: config.icons,
            icons,
            preview: Default::default(),
            preview_matched: None,
            preview_crops: Default::default(),
            picks: Default::default(),
            learned,
            trainer_votes: Vec::new(),
            calibrated: false,
            agreeing: 0,
            check_gap: CALIBRATE_EVERY,
            next_check: 0,
            frame_size: (0, 0),
            icons_scale: 1.,
            messages_seen: 0,
            health_seen: 0,
            scale_tries: 0,
            recorded: None,
            hud_icons: None,
            hud_theirs: None,
            hud_all: None,
            hud_slot_votes: HashMap::new(),
            hud_done: HashMap::new(),
            hud_preview: Vec::new(),
            hud_preview_complete: false,

            own_species: Vec::new(),
            own_preview_complete: false,
            hud_yours: None,
            item_icons: None,
            item_matcher: None,
            mode: None,
            preview_format: None,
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

    /// The current battle's full event list (including any Battle Log updates).
    pub fn events(&self) -> &[Event] {
        self.tracker.events()
    }

    /// True once the current battle has moved past Team Preview into active play.
    pub fn battle_started(&self) -> bool {
        self.tracker.battle_started()
    }

    /// The screen type detected on the most recent frame.
    pub fn last_screen(&self) -> Option<ScreenType> {
        self.last.as_ref().map(|l| l.screen)
    }

    /// Records your own team as read from Team Preview / Show Summary.
    pub fn observe_own_preview(&mut self, time: Duration, members: Vec<TeamMember>) {
        if !members.is_empty() {
            if members.len() >= 4 {
                self.set_own_species(members.iter().map(|m| m.species.clone()).collect());
            }
            if members.len() >= 6 {
                self.own_preview_complete = true;
            }
            self.observe(time, Observation::OwnPreview { members });
        }
    }

    pub fn set_fixes(&mut self, fixes: WordFixes) {
        self.fixes = fixes;
    }

    /// Supplies regulation moves and your saved team to the rule checker.
    pub fn set_rules(&mut self, rules: RuleData) {
        self.tracker.set_rules(rules);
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
        if new_shape {
            let beta = if shape.beta { " (beta)" } else { "" };
            self.note(format!("layout  {}{beta}", shape.name));
            self.reader.set_profile(shape);
        }
        if (image.width, image.height) != self.frame_size {
            self.frame_size = (image.width, image.height);
            self.recheck_layout();
            self.messages_seen = 0;
            self.health_seen = 0;
            self.scale_tries = 0;
        }
        self.size_pictures(image);
        // Until the layout settles on this screen, look for its labels now
        // and then, and correct every region from where they are.
        if !self.calibrated && self.frames >= self.next_check {
            self.calibrate(image);
            self.size_pictures(image);
            self.next_check = self.frames + self.check_gap;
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
            let next_phase = phase(now.screen);
            // Entering the choosing screen means any message that was still
            // debouncing in the voter belongs to the turn that just ended.
            if next_phase == Phase::Choosing
                && let Some(voted) = self.voter.flush()
            {
                self.message(voted);
                self.messages_seen += 1;
            }
            let format = now.format.map(format_of);
            self.observe(
                time,
                Observation::Screen {
                    phase: next_phase,
                    format,
                },
            );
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
            self.messages_seen += 1;
        }
        if now.screen == ScreenType::BattleLog
            && let Ok(Some((turn, lines))) = self.reader.read_battle_log(image)
        {
            self.note(format!("{at}  log     turn {turn} ({} lines)", lines.len()));
            self.observe(time, Observation::BattleLog { turn, lines });
        }
        if now.opponents.iter().chain(&now.own).any(Option::is_some) {
            self.health_seen += 1;
        }
        self.check_health_boxes();
        let (opp, own) = (hud(&now.opponents), hud(&now.own));
        if !opp.is_empty() && last.map(|l| hud(&l.opponents)) != Some(opp.clone()) {
            self.note(format!("{at}  them    {opp}"));
        }
        if !own.is_empty() && last.map(|l| hud(&l.own)) != Some(own.clone()) {
            self.note(format!("{at}  you     {own}"));
        }
        for (side, boxes) in [(Side::Opponent, &now.opponents), (Side::Own, &now.own)] {
            for (slot, b) in boxes.iter().enumerate() {
                let Some(b) = b else { continue };
                let hud = Observation::Hud {
                    side,
                    name: b.name.text.clone(),
                    hp: b.hp.text.clone(),
                    confidence: b.name.confidence.min(b.hp.confidence),
                    slot: Some(slot as u8),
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
        if in_preview && now.format.is_some() {
            self.preview_format = now.format;
        }
        if in_preview
            && self.icons.is_some()
            && self.preview_matched.is_none_or(|t| time >= t + ICON_EVERY)
        {
            if self.tracker.battle_started() {
                // Starting a brand-new battle's preview after a previous battle.
                self.reset_preview_votes();
            }
            self.preview_matched = Some(time);
            let profile = self.reader.profile();
            if let Some(matcher) = &self.icons {
                for (slot, votes) in self.preview.iter_mut().enumerate() {
                    if let Ok(region) = profile.region(&format!("opp_icon_{}", slot + 1)) {
                        let crop = image.crop(profile.rect(region, image.width, image.height));
                        votes.add(&matcher.rank(&crop, 5));
                        self.preview_crops[slot] = Some(crop);
                    }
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
            let doubles = now.format.or(self.preview_format) == Some(BattleFormat::Doubles);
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
            self.end_preview(
                time,
                &at,
                now.format
                    .or(last.and_then(|l| l.format))
                    .or(self.preview_format),
            );
        }
        self.last = Some(now);
        Ok(std::mem::take(&mut self.out))
    }

    /// Starts keeping every observation (see `observations`).
    pub fn record_observations(&mut self) {
        self.recorded = Some(Vec::new());
    }

    /// The observations kept so far, and the time of the last frame in ms.
    pub fn observations(&self) -> (Vec<(u64, Observation)>, u64) {
        (
            self.recorded.clone().unwrap_or_default(),
            self.last_time.as_millis() as u64,
        )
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
        if let Some(r) = self.recorded.as_mut() {
            r.push((time.as_millis() as u64, observation.clone()));
        }
        let events = self.tracker.observe(time, observation);
        // If an observation closed a previous battle and opened a new one in
        // the same call (e.g. Preview after an unfinished battle), emit the
        // old battle's Finished before the new battle's first event so the UI
        // never wipes the new battle's Preview.
        let ended_at = events
            .iter()
            .position(|e| matches!(e.kind, EventKind::Ended { .. }));
        if let Some(i) = ended_at {
            let mut iter = events.into_iter();
            for _ in 0..=i {
                if let Some(e) = iter.next() {
                    self.out.push(Output::Event(e));
                }
            }
            self.take_finished();
            self.out.extend(iter.map(Output::Event));
        } else {
            self.out.extend(events.into_iter().map(Output::Event));
            self.take_finished();
        }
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
            self.reset_preview_votes();
            self.out.push(Output::Finished { events, crops });
        }
    }

    fn reset_preview_votes(&mut self) {
        self.preview = Default::default();
        self.preview_crops = Default::default();
        self.picks = Default::default();
        self.trainer_votes.clear();
        self.mode = None;
        self.preview_format = None;
    }

    fn message(&mut self, mut voted: Voted) {
        let mut text = self.fixes.apply(&voted.text);
        let mut confidence = voted.votes as f32 / voted.frames.max(1) as f32;
        // If the top-voted reading breaks a game rule or is unrecognised, check
        // other candidates from the same group, then reread settled frames kept
        // in memory before falling back to marking it unclear.
        if matches!(
            check_message(self.tracker.rules(), self.tracker.state(), &text),
            CheckResult::Unclear(_)
        ) {
            let mut rescued = None;
            for cand in voted.candidates.iter().skip(1) {
                let fixed = self.fixes.apply(cand);
                if matches!(
                    check_message(self.tracker.rules(), self.tracker.state(), &fixed),
                    CheckResult::Valid(_)
                ) {
                    rescued = Some((fixed, confidence.max(0.6)));
                    break;
                }
            }
            if rescued.is_none()
                && let Some(evidence) = self.evidence.as_ref()
            {
                let crops = evidence.crops_in_range(voted.time, voted.last_time);
                for crop in crops {
                    if let Ok(Some(reread)) = self.reader.read_message_crop(&crop) {
                        let fixed = self.fixes.apply(&reread.text);
                        if matches!(
                            check_message(self.tracker.rules(), self.tracker.state(), &fixed),
                            CheckResult::Valid(_)
                        ) {
                            rescued = Some((fixed, reread.confidence));
                            break;
                        }
                    }
                }
            }
            if let Some((fixed, conf)) = rescued {
                voted.text = fixed.clone();
                text = fixed;
                confidence = conf;
            }
        }
        // Take the evidence crop from the settled middle frame (`best_time`),
        // not the sliding-in first frame (`time`), keyed by `time` for lookup.
        if let Some(png) = self
            .evidence
            .as_mut()
            .and_then(|e| e.take_near(voted.best_time))
        {
            self.crops.push((voted.time.as_millis() as u64, png));
        }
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
    /// Messages keep reading in battle but no health box ever has: the
    /// layout puts the boxes in the wrong place. Tries the other scaling,
    /// once each way, and looks for labels again.
    fn check_health_boxes(&mut self) {
        if self.messages_seen < HEALTH_CHECK_MESSAGES
            || self.health_seen > 0
            || self.scale_tries >= 2
        {
            return;
        }
        let by = self.reader.profile().scale_by.other();
        self.scale_tries += 1;
        self.note(format!(
            "layout  {} messages read but no health box: trying menus sized by the screen's {}",
            self.messages_seen,
            scale_name(by)
        ));
        self.reader.set_scale(by);
        self.reader.set_fit(None);
        self.recheck_layout();
        self.messages_seen = 0;
        self.health_seen = 0;
    }

    /// Pictures are matched at the size the game draws them, which follows
    /// the game's scale on this frame (its fitted area, not the whole frame):
    /// rebuilds the matchers when that changes.
    fn size_pictures(&mut self, image: &Image) {
        let scale = self.reader.profile().game_scale(image.width, image.height);
        if (scale - self.icons_scale).abs() < 0.002 {
            return;
        }
        self.icons_scale = scale;
        let profile = self.reader.profile().clone();
        self.icons = self
            .icon_dir
            .as_deref()
            .and_then(|d| load_matcher(d, &self.learned, &profile, scale));
        self.hud_theirs = None;
        self.hud_yours = None;
        self.hud_all = None;
    }

    /// Starts checking the layout again from the beginning.
    fn recheck_layout(&mut self) {
        self.calibrated = false;
        self.agreeing = 0;
        self.check_gap = CALIBRATE_EVERY;
        self.next_check = self.frames;
    }

    fn calibrate(&mut self, image: &Image) {
        // Each check that changes nothing waits longer for the next.
        self.check_gap = (self.check_gap * 2).min(CALIBRATE_MOST);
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
        let profile = self.reader.profile().clone();
        let labels: Vec<String> = profile
            .screens
            .iter()
            .filter_map(|c| {
                let n = |t: &str| t.to_lowercase().replace(' ', "");
                found
                    .iter()
                    .find(|f| n(&f.text).starts_with(&n(&c.text)))
                    .map(|f| format!("{} at {:.0},{:.0}", c.text, f.x, f.y))
            })
            .collect();
        let enough = labels.len() >= 2;
        self.note(format!(
            "layout  {}x{}: {} known labels on screen{}{}",
            image.width,
            image.height,
            labels.len(),
            if labels.is_empty() { "" } else { ": " },
            labels.join(", ")
        ));
        // How far the labels are from where each possible layout puts them.
        let scored: Vec<Scored> = profile
            .layouts(&found, image.width, image.height)
            .into_iter()
            .map(|(by, fit)| {
                let mut p = profile.clone();
                p.scale_by = by;
                p.fit = fit;
                (by, fit, p.label_error(&found, image.width, image.height))
            })
            .collect();
        self.note(format!(
            "layout  labels off by {}",
            scored
                .iter()
                .map(|(by, fit, e)| format!(
                    "{}{}: {}",
                    scale_name(*by),
                    if fit.is_some_and(|f| f.vertical.is_some()) {
                        " in bars"
                    } else {
                        ""
                    },
                    e.map_or("-".into(), |e| format!("{:.1}%", e.0 * 100.))
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let error = |i: usize| scored[i].2.map(|e| e.0);
        // The usual layout (sized by height) unless another fits the labels
        // much better; with too few labels to tell, the current scaling.
        let usual = error(0);
        // Two labels or more that fit much better; or one that fits far
        // better while the usual layout is clearly off.
        let best = (1..scored.len())
            .filter(|&i| match (scored[i].2, usual) {
                (Some((e, n)), Some(u)) => {
                    (n >= 2 && e < u * 0.6) || (e < u * 0.4 && u >= ONE_LABEL_OFF)
                }
                _ => false,
            })
            .min_by(|&a, &b| {
                error(a)
                    .unwrap_or(f32::MAX)
                    .total_cmp(&error(b).unwrap_or(f32::MAX))
            });
        let chosen = match best {
            Some(i) => i,
            None if profile.scale_by == ScaleBy::Width => scored.len() - 1,
            None => 0,
        };
        let (by, fit, _) = scored[chosen];
        // Labels far from every layout (menus that sit elsewhere, such as the
        // switch screen's) or a game area past the frame's edges: a misread,
        // so the layout stays as it is.
        let off = error(chosen).is_some_and(|e| e > LABELS_TOO_FAR);
        let outside = fit.is_some_and(|f| {
            let (w, h) = (image.width as f32, image.height as f32);
            f.left < -w * 0.01
                || f.left + f.width > w * 1.01
                || f.vertical
                    .is_some_and(|(top, ht)| top < -h * 0.01 || top + ht > h * 1.01)
        });
        if off || outside {
            self.note(format!(
                "layout  labels don't fit any layout (off by {:.1}%): keeping this one",
                error(chosen).unwrap_or(0.) * 100.
            ));
            return;
        }
        if by != profile.scale_by {
            self.note(format!(
                "layout  menus sized by the screen's {}: labels off by {:.1}% against {:.1}%",
                scale_name(by),
                error(chosen).unwrap_or(0.) * 100.,
                usual.unwrap_or(0.) * 100.
            ));
            self.reader.set_scale(by);
        }
        if chosen == 0 && usual.is_none() && profile.fit.is_some() {
            // No label to go by: keep the fit found before.
            return;
        }
        match fit {
            None => self.note("layout  fits the whole frame".into()),
            Some(f) => self.note(match f.vertical {
                None => format!(
                    "layout  game area from x {:.0} to {:.0}",
                    f.left,
                    f.left + f.width
                ),
                Some((top, h)) => format!("layout  game area from y {:.0} to {:.0}", top, top + h),
            }),
        }
        let moved = !same_layout(
            (profile.scale_by, profile.fit),
            (by, fit),
            image.width,
            image.height,
        );
        self.reader.set_fit(fit);
        self.agreeing = match (moved, enough) {
            (_, false) => 0,
            (true, true) => 1,
            (false, true) => self.agreeing + 1,
        };
        self.calibrated = self.agreeing >= CALIBRATE_AGREE;
        if moved {
            self.check_gap = CALIBRATE_EVERY;
            // Preview icons cropped where the old layout put them are no use.
            self.preview = Default::default();
            self.preview_crops = Default::default();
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

    /// Reads your own 6 Pokémon and held items off the left side of Team
    /// Preview (or Show Summary's left rail).
    pub fn scan_own_preview(
        &mut self,
        image: &Image,
        species: &[String],
        items: &[String],
    ) -> Result<Vec<(String, Option<String>)>, String> {
        let flipped = self.last.as_ref().is_some_and(|l| l.flipped);
        let upright = if flipped {
            std::borrow::Cow::Owned(image.rotate_180())
        } else {
            std::borrow::Cow::Borrowed(image)
        };
        let crop_rect = duelnote_vision::PixelRect {
            x: 0,
            y: 0,
            width: ((upright.width as f32) * 0.48) as u32,
            height: upright.height,
        };
        let left = upright.crop(crop_rect);
        let lines = self.scan_lines(&left)?;
        Ok(read_team_list(&lines, species, items))
    }

    /// Reads a team member's summary screen and any visible team-list held items.
    /// `species` are the names to look for; when several show (the member list),
    /// the one on the brightest, greenest box is the one chosen.
    pub fn scan_frame_with_items(
        &mut self,
        image: &Image,
        species: &[String],
        items: &[String],
    ) -> Result<ScanRead, String> {
        self.scan_frame_strict(image, species, items, true)
    }

    /// Like `scan_frame_with_items`, but when `allow_move_menu` is `false`
    /// ignores bare in-battle move menus (used in Doubles so a partner's move
    /// menu can't be attributed to the wrong battler).
    pub fn scan_frame_strict(
        &mut self,
        image: &Image,
        species: &[String],
        items: &[String],
        allow_move_menu: bool,
    ) -> Result<ScanRead, String> {
        let lines = self.scan_lines(image)?;
        let mut team_items = read_team_items(&lines, species, items);
        let (team_species, box_items) = self.read_box_rail(image, &lines, species, items);
        for (sp, it) in box_items {
            if !team_items
                .iter()
                .any(|(seen, _)| duelnote_battle::names::same_mon(seen, &sp))
            {
                team_items.push((sp, it));
            }
        }
        let active = if let Some(page) = read_summary_with(&lines, allow_move_menu) {
            let named: Vec<(&Line, String)> = lines
                .iter()
                .filter_map(|l| {
                    duelnote_battle::scan::species_on_line(l, &lines, species).map(|s| (l, s))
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
                .map(|(_, s)| s.clone());
            Some((member, page))
        } else {
            None
        };
        Ok(ScanRead {
            active,
            team_items,
            team_species,
        })
    }

    /// Reads the Box screen's left team rail: returns every detected rail
    /// species (so members without a matched held item still appear in Team
    /// Scan) plus any `(species, held_item)` pairs matched against the local
    /// `<icons>/items/*.png` cache.
    fn read_box_rail(
        &mut self,
        image: &Image,
        lines: &[Line],
        species: &[String],
        items: &[String],
    ) -> (Vec<String>, Vec<(String, String)>) {
        if image.width == 0 || image.height == 0 {
            return (Vec::new(), Vec::new());
        }
        let is_box_screen = lines.iter().any(|l| {
            let t = l.text.trim().to_ascii_lowercase();
            t == "box menu"
                || t == "held items"
                || t == "auto team build"
                || t == "swap pokemon"
                || t == "swap pokémon"
                || t == "train pokemon"
                || t == "train pokémon"
                || t == "check summary"
        });
        if !is_box_screen {
            return (Vec::new(), Vec::new());
        }
        // Species names on the Box left rail sit in the left quarter of the frame.
        let left_limit = (image.width as f32 * 0.25) as u32;
        let mut rail: Vec<(&Line, String)> = lines
            .iter()
            .filter(|l| l.x < left_limit)
            .filter_map(|l| {
                duelnote_battle::scan::species_on_line(l, lines, species).map(|s| (l, s))
            })
            .collect();
        if rail.is_empty() {
            return (Vec::new(), Vec::new());
        }
        rail.sort_by_key(|(l, _)| l.y);
        // Keep one entry per vertical card row (rows are ~0.11 * H apart).
        let min_row_gap = (image.height as f32 * 0.05) as u32;
        let mut rows: Vec<(&Line, String)> = Vec::new();
        for (l, sp) in rail {
            if rows
                .last()
                .is_none_or(|(prev, _)| l.y.saturating_sub(prev.y) >= min_row_gap)
            {
                rows.push((l, sp));
            }
        }
        rows.truncate(6);
        let rail_species: Vec<String> = rows.iter().map(|(_, sp)| sp.clone()).collect();
        let Some(dir) = self.icon_dir.clone() else {
            return (rail_species, Vec::new());
        };
        if items.is_empty() {
            return (rail_species, Vec::new());
        }
        // Estimate vertical row spacing `dy` from consecutive rows, falling back to 0.111 * H.
        let min_dy = image.height as f32 * 0.08;
        let max_dy = image.height as f32 * 0.16;
        let mut gaps: Vec<f32> = rows
            .windows(2)
            .map(|w| (w[1].0.y.saturating_sub(w[0].0.y)) as f32)
            .filter(|&g| g >= min_dy && g <= max_dy)
            .collect();
        gaps.sort_by(|a, b| a.total_cmp(b));
        let dy = if gaps.is_empty() {
            image.height as f32 * 0.111
        } else {
            gaps[gaps.len() / 2]
        };
        // Selected green cards bulge slightly left compared to grey cards; use
        // the rail's median x as a steady horizontal anchor for the item slot.
        let mut xs: Vec<u32> = rows.iter().map(|(l, _)| l.x).collect();
        xs.sort_unstable();
        let anchor_x = xs[xs.len() / 2];
        let dy_key = (dy / 4.0).round() as u32 * 4;
        let item_icons = self.item_icons.get_or_insert_with(|| {
            let mut loaded = Vec::new();
            read_icons_in(&dir.join("items"), false, &mut loaded);
            loaded
        });
        if item_icons.is_empty() {
            return (rail_species, Vec::new());
        }
        let rebuild = self.item_matcher.as_ref().is_none_or(|(k, _)| *k != dy_key);
        if rebuild {
            let sizes = [dy * 0.31, dy * 0.35, dy * 0.40];
            self.item_matcher = Some((dy_key, ItemMatcher::new(item_icons, &sizes, 0.5)));
        }
        let Some((_, matcher)) = self.item_matcher.as_ref() else {
            return (rail_species, Vec::new());
        };
        let mut found = Vec::new();
        for (l, sp) in rows {
            let x0 = anchor_x.saturating_add((dy * 0.96).round() as u32);
            let y0 = l.y.saturating_add((dy * 0.12).round() as u32);
            let w = (dy * 0.84).round() as u32;
            let h = (dy * 0.72).round() as u32;
            if x0 >= image.width || y0 >= image.height {
                continue;
            }
            let rect = PixelRect {
                x: x0,
                y: y0,
                width: w.min(image.width - x0),
                height: h.min(image.height - y0),
            };
            if rect.width < 20 || rect.height < 20 {
                continue;
            }
            let crop = image.crop(rect);
            let ranked = matcher.rank(&crop, 3);
            if is_sure_item(&ranked) {
                let slug = &ranked[0].name;
                let norm_slug = duelnote_battle::names::normalize(slug);
                if let Some(canonical) = items
                    .iter()
                    .find(|it| duelnote_battle::names::normalize(it) == norm_slug)
                {
                    found.push((sp, canonical.clone()));
                }
            }
        }
        (rail_species, found)
    }

    /// Reads a team member's summary screen, and the member it's for.
    pub fn scan_frame(
        &mut self,
        image: &Image,
        species: &[String],
    ) -> Result<Option<(Option<String>, Summary)>, String> {
        Ok(self.scan_frame_with_items(image, species, &[])?.active)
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
                .and_then(|d| load_matcher(d, &self.learned, &profile, self.icons_scale));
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
            self.own_preview_complete = false;
            self.hud_yours = None;
        }
    }

    /// Names the species behind a shown name: the user said so, or it was
    /// remembered from an earlier battle.
    pub fn name_battler(&mut self, time: Duration, side: Side, shown: &str, species: &str) {
        let key = (side, duelnote_battle::names::normalize(shown));
        self.hud_done.insert(key.clone(), species.to_string());
        self.hud_slot_votes.remove(&key);
        self.observe(
            time,
            Observation::Identified {
                side,
                name: shown.to_string(),
                species: species.to_string(),
            },
        );
    }

    /// Notes the preview's icons and hands the sure ones to the tracker.
    /// Votes are kept until the battle actually starts or finishes, so opening
    /// "Show Summary" and returning to team preview keeps accumulating them.
    fn end_preview(&mut self, time: Duration, at: &str, format: Option<BattleFormat>) {
        let mut opponents = Vec::new();
        let mut notes = Vec::new();
        for (slot, votes) in self.preview.iter().enumerate() {
            let ranked = votes.ranked(3);
            let sure = duelnote_vision::is_sure(&ranked);
            if let Some(name) = &self.picks[slot] {
                notes.push(format!("{at}  icon {}  picked  {name}", slot + 1));
                opponents.push(Some(name.clone()));
                continue;
            }
            let list: Vec<String> = ranked
                .iter()
                .map(|m| format!("{} {:.2}", m.name, m.score))
                .collect();
            let label = if sure { "sure" } else { "unsure" };
            notes.push(format!(
                "{at}  icon {}  {label:6}  {}",
                slot + 1,
                list.join(", ")
            ));
            opponents.push(sure.then(|| ranked[0].name.clone()));
        }
        for n in notes {
            self.note(n);
        }
        let format = format
            .or(self.preview_format)
            .map(format_of)
            .unwrap_or(Format::Singles);
        self.hud_preview_complete = opponents.len() >= 6 && opponents.iter().all(Option::is_some);
        self.hud_preview = opponents.iter().flatten().cloned().collect();
        self.hud_theirs = None;
        self.hud_slot_votes.clear();
        self.hud_done.clear();

        self.observe(time, Observation::Preview { format, opponents });
    }

    /// Matches the picture in each health box whose battler isn't known yet,
    /// accumulating scores with `SlotVotes` just like Team Preview. When Team
    /// Preview recognised all 6 species, matching stays locked strictly to that
    /// roster (+ Mega forms) so nicknamed opponents settle in under a second.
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
        let scale = self.icons_scale;
        let sizes: Vec<f32> = [80., 95., 110., 125., 140.]
            .iter()
            .map(|s| s * scale)
            .collect();
        let base = |n: &str| duelnote_battle::names::normalize(duelnote_vision::base_species(n));
        // A short list per side, with Mega forms: a box shows the Mega art
        // once it has Mega Evolved. When `strict_forms` is set (from recognised
        // Team Preview icon names), keep only the previewed form + its Megas so
        // Kanto Ninetales never competes with previewed Ninetales-Alola.
        let short = |names: &[String], strict_forms: bool| -> Vec<IconRgba> {
            let exact: Vec<String> = names
                .iter()
                .map(|n| duelnote_battle::names::normalize(n))
                .collect();
            let bases: Vec<String> = names
                .iter()
                .map(|n| base(&n.to_lowercase().replace(' ', "-")))
                .collect();
            icons
                .iter()
                .filter(|i| {
                    let is_mega = i.name.to_ascii_lowercase().split('-').any(|p| p == "mega");
                    if strict_forms {
                        exact.contains(&duelnote_battle::names::normalize(&i.name))
                            || (is_mega && bases.contains(&base(&i.name)))
                    } else {
                        bases.contains(&base(&i.name))
                    }
                })
                .cloned()
                .collect()
        };
        if self.hud_theirs.is_none() && !self.hud_preview.is_empty() {
            self.hud_theirs = Some(IconMatcher::new_coloured(
                &short(&self.hud_preview, true),
                &sizes,
                0.5,
            ));
        }
        if self.hud_yours.is_none() && !self.own_species.is_empty() {
            self.hud_yours = Some(IconMatcher::new_coloured(
                &short(&self.own_species, false),
                &sizes,
                0.5,
            ));
        }
        // Full-catalog matching is slow and only used when Team Preview was
        // missing or incomplete (e.g. joined mid-battle or wrong own team).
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
            let locked = match side {
                Side::Opponent => self.hud_preview_complete,
                Side::Own => self.own_preview_complete,
            };
            for (reading, region) in readings.iter().zip(regions) {
                let Some(b) = reading else { continue };
                let name = b.name.text.trim().to_string();
                let key = (side, duelnote_battle::names::normalize(&name));
                if key.1.chars().count() < 2 || self.hud_done.contains_key(&key) {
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
                let ranked = if locked {
                    short_list.map(|m| m.rank(&crop, 5)).unwrap_or_default()
                } else {
                    let short_ranked = short_list.map(|m| m.rank(&crop, 5)).unwrap_or_default();
                    let short_sure = duelnote_vision::is_sure(&short_ranked)
                        && short_ranked
                            .first()
                            .is_some_and(|m| m.score >= HUD_SHORT_SCORE);
                    if short_sure {
                        short_ranked
                    } else if try_all {
                        let all = self
                            .hud_all
                            .get_or_insert_with(|| IconMatcher::new(icons, &sizes, 0.5));
                        let all_ranked = all.rank(&crop, 5);
                        if duelnote_vision::is_sure(&all_ranked) {
                            all_ranked
                        } else {
                            continue;
                        }
                    } else {
                        continue;
                    }
                };
                if ranked.is_empty() {
                    continue;
                }
                let entry = self
                    .hud_slot_votes
                    .entry(key.clone())
                    .or_insert_with(|| (SlotVotes::default(), 0));
                entry.0.add(&ranked);
                entry.1 = entry.1.saturating_add(1);
                let voted = entry.0.ranked(5);
                if entry.1 >= 2 && duelnote_vision::is_sure(&voted) {
                    let best = voted[0].name.clone();
                    self.hud_done.insert(key.clone(), best.clone());
                    self.hud_slot_votes.remove(&key);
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

/// A possible layout, with how far off the labels are on it and how many.
type Scored = (ScaleBy, Option<Fit>, Option<(f32, usize)>);

/// Labels further than this (share of the frame's height) from where the best
/// layout puts them are a misread, not a layout to use.
const LABELS_TOO_FAR: f32 = 0.03;

/// How far off (share of the frame's height) the usual layout must be before
/// a single label may switch it.
const ONE_LABEL_OFF: f32 = 0.015;

/// Battle messages read with no health box before the layout is doubted.
const HEALTH_CHECK_MESSAGES: u32 = 15;

/// Whether two layouts put things in the same place, give or take reading
/// error (half a percent of the frame).
fn same_layout(
    a: (ScaleBy, Option<Fit>),
    b: (ScaleBy, Option<Fit>),
    width: u32,
    height: u32,
) -> bool {
    let (w, h) = (width as f32, height as f32);
    let near = |x: f32, y: f32, of: f32| (x - y).abs() <= of * 0.005;
    a.0 == b.0
        && match (a.1, b.1) {
            (None, None) => true,
            (Some(f), Some(g)) => {
                near(f.left, g.left, w)
                    && near(f.width, g.width, w)
                    && match (f.vertical, g.vertical) {
                        (None, None) => true,
                        (Some((ft, fh)), Some((gt, gh))) => near(ft, gt, h) && near(fh, gh, h),
                        _ => false,
                    }
            }
            _ => false,
        }
}

fn scale_name(by: ScaleBy) -> &'static str {
    match by {
        ScaleBy::Height => "height",
        ScaleBy::Width => "width",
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
    scale: f32,
) -> Option<IconMatcher> {
    let mut icons = load_icon_list(dir)?;
    icons.extend(learned.iter().cloned());
    // The profile gives the size on its reference frame.
    Some(IconMatcher::new(&icons, &[profile.icon_size * scale], 0.5))
}

/// Loads the local icon cache, if there is one.
pub fn load_icons(dir: &Path, profile: &Profile) -> Option<IconMatcher> {
    let icons = load_icon_list(dir)?;
    Some(IconMatcher::new(&icons, &[profile.icon_size], 0.5))
}

/// Loads PNG icons from one folder, optionally skipping `-mega` forms.
fn read_icons_in(dir: &Path, skip_mega: bool, out: &mut Vec<IconRgba>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let Some(name) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
            continue;
        };
        if skip_mega && name.contains("-mega") {
            continue;
        }
        if let Some(icon) = std::fs::read(&path)
            .ok()
            .and_then(|b| IconRgba::from_png(&name, &b))
        {
            out.push(icon);
        }
    }
}

/// Every cached species icon (normal and shiny, Mega forms included).
fn load_all_icons(dir: &Path) -> Vec<IconRgba> {
    let mut icons = Vec::new();
    read_icons_in(dir, false, &mut icons);
    read_icons_in(&dir.join("shiny"), false, &mut icons);
    icons
}

/// The cached team-preview icons (normal and shiny). Mega forms never show at
/// team preview, so they are left out.
fn load_icon_list(dir: &Path) -> Option<Vec<IconRgba>> {
    if !dir.is_dir() {
        return None;
    }
    let mut icons = Vec::new();
    read_icons_in(dir, true, &mut icons);
    read_icons_in(&dir.join("shiny"), true, &mut icons);
    (!icons.is_empty()).then_some(icons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use duelnote_battle::{event::EventKind, message::parse};

    #[test]
    fn layouts_a_pixel_apart_are_the_same_layout() {
        let bars = |left: f32| Some(Fit::across(left, 2992.));
        let (w, h) = (3200, 1224);
        assert!(same_layout(
            (ScaleBy::Height, bars(90.)),
            (ScaleBy::Height, bars(91.)),
            w,
            h
        ));
        assert!(!same_layout(
            (ScaleBy::Height, bars(90.)),
            (ScaleBy::Height, bars(140.)),
            w,
            h
        ));
        assert!(!same_layout(
            (ScaleBy::Height, bars(90.)),
            (ScaleBy::Width, bars(90.)),
            w,
            h
        ));
        assert!(!same_layout(
            (ScaleBy::Height, None),
            (ScaleBy::Height, bars(90.)),
            w,
            h
        ));
    }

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
