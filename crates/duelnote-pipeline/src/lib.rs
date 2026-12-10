//! From frames to battles: reads each frame, votes on messages, matches
//! preview icons, feeds the tracker and hands back finished battles with
//! their evidence crops. The app and the replay tool both run this.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use duelnote_battle::{
    event::{Event, Format, Side},
    fixes::WordFixes,
    replay::checks,
    state::BattleState,
    storage::{Store, StoreError},
    tracker::{Observation, Phase, Tracker},
};
use duelnote_vision::{
    BattleFormat, EvidenceKeeper, HudBox, IconMatcher, IconRgba, Image, MessageVoter, PaddleOcr,
    Profile, ScreenReader, ScreenReading, ScreenType, SlotVotes, TextDetector, Voted,
};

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
}

/// What a frame produced.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// A diagnostic line (screen changes, HUD reads, icon matches).
    Note(String),
    /// A message the voter settled on, before it is parsed.
    Message(Voted),
    Event(Event),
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
        let icons = config
            .icons
            .as_deref()
            .and_then(|dir| load_icons(dir, &Profile::phone()));
        Ok(Self {
            reader: ScreenReader::new(Box::new(ocr), det, Profile::phone()),
            icon_dir: config.icons,
            icons,
            preview: Default::default(),
            preview_matched: None,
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
        if shape.name != self.reader.profile().name {
            let beta = if shape.beta { " (beta)" } else { "" };
            self.note(format!("layout  {}{beta}", shape.name));
            self.icons = self.icon_dir.as_deref().and_then(|d| load_icons(d, &shape));
            self.reader.set_profile(shape);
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
                }
            }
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

    /// Notes the preview's icons and hands the sure ones to the tracker.
    fn end_preview(&mut self, time: Duration, at: &str, format: Option<BattleFormat>) {
        let mut opponents = Vec::new();
        for (slot, votes) in std::mem::take(&mut self.preview).iter().enumerate() {
            let ranked = votes.ranked(3);
            let sure = duelnote_vision::is_sure(&ranked);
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
        self.observe(time, Observation::Preview { format, opponents });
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

/// Loads the local icon cache, if there is one. Mega forms never show at
/// team preview, so they are left out.
pub fn load_icons(dir: &Path, profile: &Profile) -> Option<IconMatcher> {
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
