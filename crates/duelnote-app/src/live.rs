//! Watches the phone for battles: frames go through the reading pipeline, the
//! battle so far goes to the live screen, and finished battles are saved.
//! Runs on its own thread; the window only sees `LiveUpdate`s.

use std::{
    env,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

use duelnote_battle::{
    event::Event,
    state::BattleState,
    storage::{Store, StoredTeam},
    team::{TeamMember, parse_team},
};
use duelnote_calc::Calculator;
use duelnote_capture::{
    FileOptions, Pace, PhoneOptions, ServerFile, SourceEvent, play_file, start_phone,
};
use duelnote_data::packs::{Kind, Packs, Source};
use duelnote_infer::{SetBook, panel::panel};
use duelnote_pipeline::{Config, Output, Pipeline, save};
use duelnote_ui::model::{LivePanel, LiveUpdate};
use duelnote_vision::Image;
use jiff::Timestamp;

use crate::{
    bridge::{live_data, live_panel},
    teams::best_team,
};

/// How long to wait before trying the phone again.
const RETRY: Duration = Duration::from_secs(5);

/// Where the watcher finds its files. Each can be overridden for development.
pub struct Paths {
    pub store: Option<PathBuf>,
    pub models: Option<PathBuf>,
    pub icons: Option<PathBuf>,
    pub packs: PathBuf,
}

impl Paths {
    pub fn find(store: Option<PathBuf>) -> Self {
        let data = dirs::data_dir().map(|d| d.join("duelnote"));
        let exe_dir = env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf));
        let models = env::var_os("DUELNOTE_MODELS")
            .map(PathBuf::from)
            .into_iter()
            .chain(exe_dir.map(|d| d.join("models")))
            .chain(data.as_ref().map(|d| d.join("models")))
            .find(|d| d.join("pp-ocrv6-small-rec").exists());
        let icons = env::var_os("DUELNOTE_ICONS")
            .map(PathBuf::from)
            .or_else(|| data.as_ref().map(|d| d.join("icons")))
            .filter(|d| d.is_dir());
        Self {
            store,
            models,
            icons,
            packs: data.clone().unwrap_or_else(env::temp_dir).join("packs"),
        }
    }
}

/// The calculator and sets, when both are there.
struct Calc {
    calc: Calculator,
    book: SetBook,
}

/// The pack source: the official one, or a local one for development
/// (`DUELNOTE_PACKS` names a manifest, `DUELNOTE_PACKS_KEY` its key).
fn pack_source() -> Source {
    let mut source = Source::official();
    if let (Ok(manifest), Ok(key)) = (env::var("DUELNOTE_PACKS"), env::var("DUELNOTE_PACKS_KEY")) {
        source.name = "local".into();
        source.manifest = manifest;
        source.key = key;
    }
    source
}

fn load_book(paths: &Paths, tell: &dyn Fn(bool, String)) -> Option<(Packs, SetBook)> {
    let source = pack_source();
    if let Err(e) = duelnote_data::packs::update(&source, &paths.packs, &|_| false) {
        tell(false, format!("Couldn't update data: {e}"));
    }
    let packs = Packs::open(&source, &paths.packs).ok()?;
    let sets = packs.first(Kind::Sets).and_then(|s| packs.read(s))?;
    let book = SetBook::from_published(&sets).ok()?;
    Some((packs, book))
}

fn load_calc(packs: &Packs, book: SetBook) -> Option<Calc> {
    let bundle = packs.first(Kind::Calc).and_then(|s| packs.read(s))?;
    let calc = Calculator::start(bundle).ok()?;
    Some(Calc { calc, book })
}

/// Your saved teams, read again at the start of each battle.
fn saved_teams(store: Option<&Store>) -> Vec<StoredTeam> {
    store.and_then(|s| s.teams().ok()).unwrap_or_default()
}

/// The saved team this battle is being played with, once enough is seen.
fn playing(teams: &[StoredTeam], state: &BattleState) -> Option<(i64, Vec<TeamMember>)> {
    let id = best_team(teams, state)?;
    let team = teams.iter().find(|t| t.id == id)?;
    Some((id, parse_team(&team.paste).ok()?))
}

/// Starts watching. Updates arrive on the returned channel until the window
/// drops it.
pub fn start(paths: Paths) -> Receiver<LiveUpdate> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("duelnote-watch".into())
        .spawn(move || run(paths, tx))
        .expect("watcher thread");
    rx
}

fn now_ms() -> i64 {
    Timestamp::now().as_millisecond()
}

fn run(paths: Paths, tx: Sender<LiveUpdate>) {
    let tell = |ok: bool, text: String| {
        eprintln!("watch: {text}");
        let _ = tx.send(LiveUpdate::Status { ok, text });
    };
    let Some(models) = paths.models.clone() else {
        tell(false, "The reading models are missing".into());
        return;
    };
    let mut store = paths.store.as_deref().and_then(|p| Store::open(p).ok());
    let fixes = store
        .as_ref()
        .and_then(|s| s.word_fixes().ok())
        .unwrap_or_default();
    let mut pipeline = match Pipeline::new(Config {
        models,
        icons: paths.icons.clone(),
        keep_crops: true,
        fixes,
    }) {
        Ok(p) => p,
        Err(e) => {
            tell(false, format!("Couldn't load the reading models: {e}"));
            return;
        }
    };
    let (packs, book) = match load_book(&paths, &tell) {
        Some((packs, book)) => (Some(packs), Some(book)),
        None => (None, None),
    };
    let calc = packs
        .as_ref()
        .zip(book.clone())
        .and_then(|(p, b)| load_calc(p, b));
    let mut teams = saved_teams(store.as_ref());
    let Some(server) = ServerFile::system() else {
        tell(false, "scrcpy isn't installed".into());
        return;
    };
    let mut events: Vec<Event> = Vec::new();
    let mut started_at = now_ms();
    loop {
        let stream = match env::var_os("DUELNOTE_FILE") {
            // Plays a recording as if it were the phone, for development.
            Some(path) => {
                let mut options = FileOptions::new(path);
                options.pace = match env::var("DUELNOTE_FILE_PACE").as_deref() {
                    Ok("fast") => Pace::Fastest,
                    _ => Pace::RealTime,
                };
                play_file(options)
            }
            None => {
                let mut options = PhoneOptions::new(server.clone());
                options.serial = env::var("DUELNOTE_PHONE").ok();
                options.display_id = env::var("DUELNOTE_PHONE_DISPLAY")
                    .ok()
                    .and_then(|d| d.parse().ok());
                start_phone(options)
            }
        };
        let mut connected = false;
        while let Some(event) = stream.recv() {
            let frame = match event {
                SourceEvent::Frame(frame) => frame,
                SourceEvent::Failed(e) => {
                    tell(false, format!("Can't reach the phone: {e}"));
                    break;
                }
                SourceEvent::Ended => {
                    if env::var_os("DUELNOTE_FILE").is_some() {
                        tell(true, "Recording finished".into());
                        return;
                    }
                    break;
                }
                SourceEvent::RestoreToken(_) => continue,
            };
            if !connected {
                connected = true;
                let what = if env::var_os("DUELNOTE_FILE").is_some() {
                    "Playing a recording"
                } else {
                    "Phone connected"
                };
                tell(true, what.into());
            }
            let image = Image::new(frame.width, frame.height, frame.rgb.to_vec());
            let outputs = match pipeline.frame(frame.time, &image) {
                Ok(o) => o,
                Err(e) => {
                    tell(false, format!("Reading failed: {e}"));
                    continue;
                }
            };
            let mut changed = false;
            for out in outputs {
                match out {
                    Output::Event(e) => {
                        if events.is_empty() {
                            started_at = now_ms();
                            teams = saved_teams(store.as_ref());
                        }
                        events.push(e);
                        changed = true;
                    }
                    Output::Finished {
                        events: done,
                        crops,
                    } => {
                        let _ = tx.send(LiveUpdate::Battle(Box::new(live_data(
                            &done,
                            None,
                            book.as_ref(),
                        ))));
                        let team = playing(&teams, &BattleState::from_events(&done)).map(|t| t.0);
                        if let Some(store) = store.as_mut() {
                            match save(store, started_at, "phone", &done, &crops) {
                                Ok(id) => {
                                    if let Err(e) = store.set_battle_team(id, team) {
                                        tell(
                                            false,
                                            format!("Couldn't link the battle to its team: {e}"),
                                        );
                                    }
                                    eprintln!("watch: saved battle {id}");
                                    let _ = tx.send(LiveUpdate::Saved(id));
                                }
                                Err(e) => tell(false, format!("Couldn't save the battle: {e}")),
                            }
                        }
                        events.clear();
                        changed = false;
                    }
                    Output::Note(_) | Output::Message(_) => {}
                }
            }
            if changed {
                let team = playing(&teams, pipeline.state());
                let panel = calc
                    .as_ref()
                    .zip(team.as_ref())
                    .and_then(|(c, (_, t))| panel_for(c, t, &pipeline));
                let data = live_data(&events, panel, book.as_ref());
                if tx.send(LiveUpdate::Battle(Box::new(data))).is_err() {
                    return;
                }
            }
        }
        if !connected {
            tell(false, "Can't reach the phone".into());
        }
        thread::sleep(RETRY);
    }
}

fn panel_for(c: &Calc, team: &[TeamMember], pipeline: &Pipeline) -> Option<LivePanel> {
    let p = panel(pipeline.state(), team, &c.book, &c.calc, 0).ok()?;
    (!p.options.is_empty() || !p.threats.is_empty()).then(|| live_panel(&p))
}
