//! `--vision`: runs the screen reader over the frames and prints what changes.

use std::{
    path::Path,
    time::{Duration, Instant},
};

/// How often preview icons are matched while a preview is up.
const ICON_EVERY: Duration = Duration::from_millis(500);

use duelnote_battle::{
    event::{Event, EventKind, Format, Side},
    state::BattleState,
    storage::Store,
    tracker::{Observation, Phase, Tracker},
};
use duelnote_capture::Frame;
use duelnote_vision::{
    EvidenceKeeper, HudBox, IconMatcher, IconRgba, Image, MessageVoter, PaddleOcr, Profile,
    ScreenReader, ScreenReading, SlotVotes, TextDetector, Voted,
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
    tracker: Tracker,
    last_time: Duration,
    /// In battle mode, finished battles are saved here and read back.
    store: Option<Store>,
    /// Print only the battle log, not every reading.
    battle_only: bool,
    evidence: EvidenceKeeper,
    /// Misread names the user fixed before, from the store.
    fixes: duelnote_battle::fixes::WordFixes,
    /// Crops of messages voted in, by the time they were first read (ms).
    crops: Vec<(u64, Vec<u8>)>,
}

/// Prints a line unless only the battle log was asked for.
macro_rules! note {
    ($self:expr, $($arg:tt)*) => {
        if !$self.battle_only {
            println!($($arg)*);
        }
    };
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
    pub fn new(models: &Path, battle_only: bool) -> Result<Self, String> {
        let ocr = PaddleOcr::load(&models.join("pp-ocrv6-small-rec")).map_err(|e| e.to_string())?;
        let det =
            TextDetector::load(&models.join("pp-ocrv6-small-det")).map_err(|e| e.to_string())?;
        let icon_dir = models.join("../icon-cache");
        let icons = load_icons(&icon_dir, &Profile::phone());
        let mut log = VisionLog {
            icon_dir,
            icons,
            preview: Default::default(),
            preview_matched: None,
            reader: ScreenReader::new(Box::new(ocr), det, Profile::phone()),
            voter: MessageVoter::new(),
            last: None,
            busy: 0.,
            frames: 0,
            tracker: Tracker::new(),
            last_time: Duration::ZERO,
            store: match battle_only {
                true => Some(
                    Store::open(&models.join("../replay-frames/battles.db"))
                        .map_err(|e| e.to_string())?,
                ),
                false => None,
            },
            battle_only,
            evidence: EvidenceKeeper::new(),
            fixes: Default::default(),
            crops: Vec::new(),
        };
        if let Some(store) = &log.store {
            log.fixes = store.word_fixes().map_err(|e| e.to_string())?;
        }
        Ok(log)
    }

    pub fn frame(&mut self, frame: &Frame) -> Result<(), String> {
        let image = Image::new(frame.width, frame.height, frame.rgb.to_vec());
        let shape = Profile::for_frame(frame.width, frame.height);
        if shape.name != self.reader.profile().name {
            let beta = if shape.beta { " (beta)" } else { "" };
            note!(self, "layout  {}{beta}", shape.name);
            self.icons = load_icons(&self.icon_dir, &shape);
            self.reader.set_profile(shape);
        }
        let t = Instant::now();
        let now = self.reader.read(&image).map_err(|e| e.to_string())?;
        self.busy += t.elapsed().as_secs_f64();
        self.frames += 1;
        self.last_time = frame.time;
        let at = format!("{:7.2}s", frame.time.as_secs_f64());
        let previous = self.last.take();
        let last = previous.as_ref();
        if last.map(|l| l.screen) != Some(now.screen)
            || last.map(|l| l.flipped) != Some(now.flipped)
        {
            let flip = if now.flipped { " (upside down)" } else { "" };
            note!(
                self,
                "{at}  screen  {:?}{flip}{}",
                now.screen,
                now.format.map(|f| format!(" {f:?}")).unwrap_or_default()
            );
            let phase = phase(now.screen);
            let format = now.format.map(format_of);
            self.observe(frame.time, Observation::Screen { phase, format });
        }
        if self.battle_only {
            self.evidence.frame(
                frame.time,
                &image,
                self.reader.profile(),
                now.message.as_ref().map(|r| r.text.as_str()),
                now.flipped,
            );
        }
        if let Some(voted) = self.voter.push(frame.time, now.message.as_ref()) {
            self.message(&voted);
        }
        let (opp, own) = (hud(&now.opponents), hud(&now.own));
        if !opp.is_empty() && last.map(|l| hud(&l.opponents)) != Some(opp.clone()) {
            note!(self, "{at}  them    {opp}");
        }
        if !own.is_empty() && last.map(|l| hud(&l.own)) != Some(own.clone()) {
            note!(self, "{at}  you     {own}");
        }
        for (side, boxes) in [(Side::Opponent, &now.opponents), (Side::Own, &now.own)] {
            for b in boxes.iter().flatten() {
                let hud = Observation::Hud {
                    side,
                    name: b.name.text.clone(),
                    hp: b.hp.text.clone(),
                    confidence: b.name.confidence.min(b.hp.confidence),
                };
                self.observe(frame.time, hud);
            }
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
            self.end_preview(frame.time, &at, now.format.or(last.and_then(|l| l.format)));
        }
        self.last = Some(now);
        Ok(())
    }

    fn observe(&mut self, time: Duration, observation: Observation) {
        for event in self.tracker.observe(time, observation) {
            if self.battle_only {
                print_event(&event);
            }
        }
        self.save_finished();
    }

    fn save_finished(&mut self) {
        for battle in self.tracker.take_finished() {
            print_battle(&battle);
            if let Some(store) = self.store.as_mut() {
                let saved = store
                    .save(now_ms(), "replay", &battle)
                    .and_then(|id| Ok((id, store.events(id)?)));
                let checks = duelnote_battle::replay::checks(&battle);
                let mut kept = 0;
                if let Ok((id, _)) = &saved {
                    for (i, e) in battle.iter().enumerate().filter(|(i, _)| checks[*i]) {
                        let crop = self.crops.iter().find(|(t, _)| *t == e.time_ms);
                        if let Some((_, png)) = crop
                            && store.save_crop(*id, i, png, now_ms()).is_ok()
                        {
                            kept += 1;
                        }
                    }
                }
                self.crops.clear();
                let flagged = checks.iter().filter(|c| **c).count();
                println!("    {flagged} readings to check, {kept} with a crop kept");
                match saved {
                    Ok((id, back)) if back == battle => {
                        println!("    saved as battle {id}, read back intact")
                    }
                    Ok((id, _)) => println!("    saved as battle {id}, but it read back DIFFERENT"),
                    Err(e) => println!("    not saved: {e}"),
                }
            }
        }
    }

    fn message(&mut self, voted: &Voted) {
        if !self.battle_only {
            print_message(voted);
        }
        if let Some(png) = self.evidence.take(voted.time) {
            self.crops.push((voted.time.as_millis() as u64, png));
        }
        let confidence = voted.votes as f32 / voted.frames.max(1) as f32;
        let text = self.fixes.apply(&voted.text);
        self.observe(voted.time, Observation::Message { text, confidence });
    }

    /// Reports the preview's icons and hands the sure ones to the tracker.
    fn end_preview(
        &mut self,
        time: Duration,
        at: &str,
        format: Option<duelnote_vision::BattleFormat>,
    ) {
        let mut opponents = Vec::new();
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
            note!(
                self,
                "{at}  icon {}  {sure:6}  {}",
                slot + 1,
                list.join(", ")
            );
            opponents.push(duelnote_vision::is_sure(&ranked).then(|| ranked[0].name.clone()));
        }
        let format = format.map(format_of).unwrap_or(Format::Singles);
        self.observe(time, Observation::Preview { format, opponents });
    }

    pub fn summary(&mut self) -> String {
        let end = self.last_time;
        if self.preview_matched.take().is_some() {
            let format = self.last.as_ref().and_then(|l| l.format);
            self.end_preview(end, "    end ", format);
        }
        if let Some(voted) = self.voter.flush() {
            self.message(&voted);
        }
        for event in self.tracker.finish(end) {
            if self.battle_only {
                print_event(&event);
            }
        }
        self.save_finished();
        format!(
            "vision: {} frames, {:.0} ms a frame on average",
            self.frames,
            self.busy * 1e3 / self.frames.max(1) as f64
        )
    }
}

fn phase(screen: duelnote_vision::ScreenType) -> Phase {
    use duelnote_vision::ScreenType as S;
    match screen {
        S::TeamPreview => Phase::Preview,
        S::BattleIdle | S::MoveMenu | S::TargetPanel => Phase::Choosing,
        S::Results => Phase::Results,
        _ => Phase::Other,
    }
}

fn format_of(format: duelnote_vision::BattleFormat) -> Format {
    match format {
        duelnote_vision::BattleFormat::Singles => Format::Singles,
        duelnote_vision::BattleFormat::Doubles => Format::Doubles,
    }
}

fn print_event(e: &Event) {
    let side = match e.side {
        Some(Side::Own) => "you ",
        Some(Side::Opponent) => "them",
        None => "    ",
    };
    let what = match &e.kind {
        EventKind::Preview { format, opponents } => {
            let names: Vec<&str> = opponents
                .iter()
                .map(|o| o.as_deref().unwrap_or("?"))
                .collect();
            format!("preview {format:?}: {}", names.join(", "))
        }
        EventKind::TurnStarted => format!("--- turn {}", e.turn),
        EventKind::Message(m) => format!("{m:?}"),
        EventKind::Hp { mon, hp } => format!("{mon} HP {:?} -> {hp:?}", e.hp_before),
        EventKind::Ended { outcome } => {
            format!("ended: {}", outcome.map(|o| o.label()).unwrap_or("unknown"))
        }
    };
    println!(
        "{:7.2}s  t{:<2} {side}  {what}",
        e.time_ms as f64 / 1e3,
        e.turn
    );
}

fn print_battle(events: &[Event]) {
    let state = BattleState::from_events(events);
    let outcome = state.outcome.map(|o| o.label()).unwrap_or("unknown");
    println!(
        "=== battle: {:?}, {} turns, {outcome} against {}",
        state.format,
        state.turn,
        state.opponent.trainer.as_deref().unwrap_or("?")
    );
    for (label, side) in [("you ", &state.own), ("them", &state.opponent)] {
        for m in &side.team {
            let hp =
                m.hp.map(|h| format!("{:.0}%", h.fraction() * 100.))
                    .unwrap_or("?".into());
            let fainted = if m.fainted { " fainted" } else { "" };
            println!(
                "    {label}  {:<12} {hp:>5}{fainted}  moves: {}",
                m.name,
                m.moves.join(", ")
            );
        }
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

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
