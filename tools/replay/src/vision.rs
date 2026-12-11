//! `--vision`: runs the screen reader over the frames and prints what changes.

use std::path::Path;

use duelnote_battle::{
    event::{Event, EventKind, Side},
    state::BattleState,
    storage::Store,
};
use duelnote_capture::Frame;
use duelnote_pipeline::{Config, Output, Pipeline};
use duelnote_vision::{Image, Voted};

pub struct VisionLog {
    pub pipeline: Pipeline,
    /// In battle mode, finished battles are saved here and read back.
    store: Option<Store>,
    /// Print only the battle log, not every reading.
    battle_only: bool,
    hud: Option<crate::hudicons::HudIcons>,
}

impl VisionLog {
    pub fn new(models: &Path, battle_only: bool, db: &Path) -> Result<Self, String> {
        let store = match battle_only {
            true => Some(Store::open(db).map_err(|e| e.to_string())?),
            false => None,
        };
        let fixes = match &store {
            Some(store) => store.word_fixes().map_err(|e| e.to_string())?,
            None => Default::default(),
        };
        let learned = match &store {
            Some(store) => store.learned_icons().map_err(|e| e.to_string())?,
            None => Vec::new(),
        };
        let pipeline = Pipeline::new(Config {
            models: models.to_path_buf(),
            icons: Some(models.join("../icon-cache")),
            keep_crops: battle_only,
            fixes,
            learned,
        })?;
        let mut pipeline = pipeline;
        if battle_only {
            pipeline.record_observations();
        }
        Ok(VisionLog {
            pipeline,
            store,
            battle_only,
            hud: None,
        })
    }

    pub fn frame(&mut self, frame: &Frame) -> Result<(), String> {
        let image = Image::new(frame.width, frame.height, frame.rgb.to_vec());
        let out = self.pipeline.frame(frame.time, &image)?;
        if let Some(h) = self.hud.as_mut() {
            h.frame(frame.time, &image, &mut self.pipeline, &out);
            return Ok(());
        }
        self.report(out);
        Ok(())
    }

    fn report(&mut self, out: Vec<Output>) {
        for o in out {
            match o {
                Output::Note(line) if !self.battle_only => println!("{line}"),
                Output::Message(voted) if !self.battle_only => print_message(&voted),
                Output::Event(e) if self.battle_only => print_event(&e),
                Output::Finished { events, crops } => self.save(&events, &crops),
                _ => {}
            }
        }
    }

    fn save(&mut self, battle: &[Event], crops: &[(usize, Vec<u8>)]) {
        print_battle(battle);
        let Some(store) = self.store.as_mut() else {
            return;
        };
        save_battle(store, battle, crops);
    }

    /// Writes this run's observations to `path`, to replay the battle logic
    /// later (see `replay_saved`).
    pub fn save_observations(&self, path: &Path) -> Result<(), String> {
        let (observations, end) = self.pipeline.observations();
        let text =
            serde_json::to_string(&Saved { observations, end }).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    }
}

/// A run's observations and the time its last frame was at, in ms.
#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    observations: Vec<(u64, duelnote_battle::tracker::Observation)>,
    end: u64,
}

/// Rebuilds the battles from saved observations, without the video: for
/// changes to the battle logic only. Prints and stores them like `--battle`.
pub fn replay_saved(path: &Path, db: &Path) -> Result<(), String> {
    use std::time::Duration;
    let text = std::fs::read_to_string(path)
        .map_err(|_| format!("{} is missing: run with --battle first", path.display()))?;
    let saved: Saved = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut store = Store::open(db).map_err(|e| e.to_string())?;
    let mut tracker = duelnote_battle::tracker::Tracker::new();
    for (ms, o) in saved.observations {
        tracker.observe(Duration::from_millis(ms), o);
    }
    tracker.finish(Duration::from_millis(saved.end));
    for battle in tracker.take_finished() {
        print_battle(&battle);
        save_battle(&mut store, &battle, &[]);
    }
    Ok(())
}

fn save_battle(store: &mut Store, battle: &[Event], crops: &[(usize, Vec<u8>)]) {
    let flagged = duelnote_battle::replay::checks(battle)
        .iter()
        .filter(|c| **c)
        .count();
    println!(
        "    {flagged} readings to check, {} with a crop kept",
        crops.len()
    );
    let saved = duelnote_pipeline::save(store, now_ms(), "replay", battle, crops)
        .and_then(|id| Ok((id, store.events(id)?)));
    match saved {
        Ok((id, back)) if back == battle => {
            println!("    saved as battle {id}, read back intact")
        }
        Ok((id, _)) => println!("    saved as battle {id}, but it read back DIFFERENT"),
        Err(e) => println!("    not saved: {e}"),
    }
}

impl VisionLog {
    /// Checks health-box pictures instead of printing readings.
    pub fn check_hud_icons(&mut self, cache: &Path) {
        self.hud = Some(crate::hudicons::HudIcons::new(cache));
    }

    pub fn summary(&mut self) -> String {
        if let Some(h) = &self.hud {
            return h.summary();
        }
        let out = self.pipeline.finish();
        self.report(out);
        let (frames, ms) = self.pipeline.stats();
        format!("vision: {frames} frames, {ms:.0} ms a frame on average")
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
        EventKind::Identified { mon, species } => format!("{mon} is {species}, by its picture"),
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

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
