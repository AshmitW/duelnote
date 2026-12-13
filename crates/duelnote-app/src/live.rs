//! Watches the phone for battles: frames go through the reading pipeline, the
//! battle so far goes to the live screen, and finished battles are saved.
//! Runs on its own thread; the window only sees `LiveUpdate`s.

use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use duelnote_battle::{
    event::{Event, EventKind, Format, Side},
    rules::RuleData,
    state::BattleState,
    storage::{Store, StoredTeam},
    team::{TeamMember, parse_team},
};
use duelnote_calc::Calculator;
use duelnote_capture::{
    CHOOSES_WINDOW, CardOptions, DEFAULT_FPS, FileOptions, FrameStream, Pace, PhoneOptions,
    PictureTap, ServerFile, SourceEvent, VideoFile, WindowOptions, find_window, list_windows,
    play_file, start_card, start_phone, start_window,
};
use duelnote_data::{
    icons::{IconCache, IconManifest},
    packs::{Kind, Packs, Shard, Source},
};
use duelnote_infer::{
    SetBook,
    advisor::{Advice, advise},
    panel::panel,
    speed::{live_speed_order, speed_cue, speed_tiers},
    usage::UsageBook,
};
use duelnote_pipeline::{Config, Output, Pipeline, save};
use duelnote_ui::model::{LastTimeData, LiveData, LivePanel, LiveUpdate, SpeedRow};
use duelnote_vision::Image;
use jiff::Timestamp;

use crate::{
    bridge::{apply_advice, live_data_with, live_panel, live_speed_rows, preview_data, speed_rows},
    history::last_time,
    scan::Scan,
    teams::{best_team, matched_team_options, matching_teams_for_preview},
};

/// How long to wait before trying the phone again.
const RETRY: Duration = Duration::from_secs(5);
/// Failed frames in a row before the status says reading has stopped working
/// (about a second of frames).
const FAILURES_SHOWN: u32 = 10;

/// Setting keys in the store, with their defaults.
pub mod keys {
    /// "phone", "card", "window" or "recording".
    pub const SOURCE: &str = "source";
    pub const SMOGON: &str = "smogon";
    pub const KEEP_CROPS: &str = "keep_crops";
    pub const REDUCED_MOTION: &str = "reduced_motion";
    /// Linux window capture: the portal's token for the window picked last.
    pub const WINDOW_TOKEN: &str = "window_token";
    /// The recorded video read when the source is "recording".
    pub const RECORDING: &str = "recording";
    pub const SETUP_DONE: &str = "setup_done";
    pub const DIAGNOSTIC_LOG: &str = "diagnostic_log";
    /// The phone's wireless adb address, kept to reconnect after adb restarts.
    pub const PHONE_ADDRESS: &str = "phone_address";
    /// Windows and macOS: the window to read, by its app and title.
    pub const WINDOW_APP: &str = "window_app";
    pub const WINDOW_TITLE: &str = "window_title";
    /// The device to watch: a phone's adb serial, or "card:N".
    pub const DEVICE: &str = "device";
    /// The phone screen viewer's quality per connection, "size,fps,mbps".
    pub const VIEWER_USB: &str = "viewer_usb";
    pub const VIEWER_WIRELESS: &str = "viewer_wireless";
}

/// A yes/no setting, "on" or "off" in the store.
pub fn flag(store: &Store, key: &str, default: bool) -> bool {
    match store.setting(key).ok().flatten().as_deref() {
        Some("on") => true,
        Some("off") => false,
        _ => default,
    }
}

/// A preview slot the user named: (slot, species).
/// Something the user named: a preview slot, or a battler shown by a name
/// whose species couldn't be told.
pub enum Pick {
    Preview(usize, String),
    Battler {
        theirs: bool,
        shown: String,
        species: String,
    },
    /// User chose one of the ambiguous saved teams matching at Team Preview.
    Team(i64),
}

/// The saved team you most likely brought: the one from your last battle,
/// else a favourite, else the newest. Returns it with a note saying which.
fn likely_team(store: &Store) -> Option<(String, Vec<TeamMember>)> {
    let teams = store.teams().ok()?;
    let last = store
        .battle_teams()
        .ok()?
        .into_iter()
        .rev()
        .find_map(|l| l.team_id)
        .and_then(|id| teams.iter().find(|t| t.id == id));
    let (team, why) = match last {
        Some(t) => (t, "last used"),
        None => match teams.iter().find(|t| t.favourite) {
            Some(t) => (t, "favourite"),
            None => (teams.last()?, "newest"),
        },
    };
    Some((
        format!("{}, {why}", team.name),
        parse_team(&team.paste).ok()?,
    ))
}

/// The watcher's latest status, shared with the Settings page.
pub type Status = Arc<Mutex<Option<(bool, String)>>>;

/// Stop and start from the interface, and how far a recording has been read.
#[derive(Debug, Default)]
pub struct Control {
    /// Window and recording sources: stopped until started again, or until
    /// another source or file is chosen.
    pub stopped: AtomicBool,
    /// Counts "Read again" presses: a finished recording is read once more.
    pub again: AtomicU64,
    pub progress: Mutex<Option<Progress>>,
}

pub type Controls = Arc<Control>;

/// A recording being read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub done: Duration,
    pub total: Option<Duration>,
    pub finished: bool,
}

/// Where the watcher finds its files. Each can be overridden for development.
pub struct Paths {
    pub store: Option<PathBuf>,
    pub models: Option<PathBuf>,
    /// The species pictures, where they are or will be downloaded.
    pub icon_dir: PathBuf,
    pub packs: PathBuf,
    /// The folder holding the bundled scrcpy server.
    pub server: Option<PathBuf>,
    /// Where Duelnote keeps the adb it downloads.
    pub adb_dir: PathBuf,
}

impl Paths {
    pub fn find(store: Option<PathBuf>) -> Self {
        let data = dirs::data_dir().map(|d| d.join("duelnote"));
        let exe_dir = env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf));
        // Packages put bundled files next to the program (Windows), in
        // ../lib/duelnote (Linux) or ../Resources (macOS); a source build
        // finds them in target.
        let bases: Vec<PathBuf> = exe_dir
            .into_iter()
            .flat_map(|d| {
                [
                    d.clone(),
                    d.join("../lib/duelnote"),
                    d.join("../Resources"),
                    d.join(".."),
                ]
            })
            .collect();
        let models = env::var_os("DUELNOTE_MODELS")
            .map(PathBuf::from)
            .into_iter()
            .chain(bases.iter().map(|b| b.join("models")))
            .chain(data.as_ref().map(|d| d.join("models")))
            .find(|d| d.join("pp-ocrv6-small-rec").exists());
        let server = bases
            .iter()
            .map(|b| b.join("scrcpy-server"))
            .find(|d| d.join("scrcpy-server").is_file());
        let data = data.unwrap_or_else(env::temp_dir);
        Self {
            store,
            models,
            icon_dir: env::var_os("DUELNOTE_ICONS")
                .map(PathBuf::from)
                .unwrap_or_else(|| data.join("icons")),
            packs: data.join("packs"),
            server,
            adb_dir: data.join("platform-tools"),
        }
    }

    /// The adb to use: one the user installed, else Duelnote's own copy. An
    /// installed one comes first, since two adb versions fight over the same
    /// background server.
    pub fn adb(&self) -> Option<PathBuf> {
        duelnote_capture::find_adb().or_else(|| duelnote_data::adb::installed(&self.adb_dir))
    }

    /// scrcpy's program, the phone screen viewer: the bundled one, else one
    /// installed on the system.
    pub fn viewer(&self) -> Option<PathBuf> {
        let name = if cfg!(windows) {
            "scrcpy.exe"
        } else {
            "scrcpy"
        };
        let exe_dir = env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf));
        let bundled = exe_dir.into_iter().flat_map(|d| {
            [
                d.join("scrcpy"),
                d.join("../lib/duelnote/scrcpy"),
                d.join("../Resources/scrcpy"),
                d.join("../scrcpy"),
            ]
        });
        bundled
            .map(|d| d.join(name))
            .find(|p| p.is_file())
            .or_else(|| {
                env::var_os("PATH").and_then(|paths| {
                    env::split_paths(&paths)
                        .map(|d| d.join(name))
                        .find(|p| p.is_file())
                })
            })
    }

    /// The pictures folder, when there is one.
    fn icons(&self) -> Option<PathBuf> {
        self.icon_dir.is_dir().then(|| self.icon_dir.clone())
    }
}

/// Both required downloads are complete: the data packs open and every
/// species picture is on disk. Nothing is read until they are.
pub fn downloads_ready(paths: &Paths) -> bool {
    Packs::open(&pack_source(), &paths.packs).is_ok()
        && IconCache::new(&paths.icon_dir)
            .status(&IconManifest::builtin())
            .complete()
}

/// The calculator and sets, when both are there.
struct Calc {
    calc: Calculator,
    book: SetBook,
    /// Usage statistics for singles and doubles, when the packs carry them.
    usage: [Option<UsageBook>; 2],
    /// Champions dex shard for validating scanned moves, abilities and items.
    dex: Option<duelnote_data::dex::Dex>,
    learnsets: Option<duelnote_infer::learnsets::Learnsets>,
    /// The species a team scan can name.
    scan_names: Vec<String>,
    /// Known Champions held items for team-list / summary scanning.
    item_names: Vec<String>,
    /// Canonical Champions move names for the rule-based game checker.
    move_names: Vec<String>,
}

/// The pack source: the official one, or a local one for development
/// (`DUELNOTE_PACKS` names a manifest, `DUELNOTE_PACKS_KEY` its key).
pub fn pack_source() -> Source {
    let mut source = Source::official();
    if let (Ok(manifest), Ok(key)) = (env::var("DUELNOTE_PACKS"), env::var("DUELNOTE_PACKS_KEY")) {
        source.name = "local".into();
        source.manifest = manifest;
        source.key = key;
        source.flat = false;
    }
    source
}

/// Which shards to leave out: usage statistics when the user turned them off.
pub fn skip(smogon: bool) -> impl Fn(&Shard) -> bool {
    move |s: &Shard| !smogon && s.kind == Kind::Usage
}

/// The cached packs. Updating them is the backend's job, in the background,
/// so watching never waits on the network.
fn load_book(paths: &Paths) -> Option<(Packs, SetBook)> {
    let packs = Packs::open(&pack_source(), &paths.packs).ok()?;
    let sets = packs.first(Kind::Sets).and_then(|s| packs.read(s))?;
    let book = SetBook::from_published(&sets).ok()?;
    Some((packs, book))
}

/// The ladder cutoff whose usage stands for "most players".
const USAGE_CUTOFF: u32 = 1500;

fn load_calc(packs: &Packs, book: SetBook) -> Option<Calc> {
    let bundle = packs.first(Kind::Calc).and_then(|s| packs.read(s))?;
    let calc = Calculator::start(bundle).ok()?;
    let usage = ["singles", "doubles"].map(|format| {
        packs
            .usage(format, USAGE_CUTOFF)
            .and_then(|s| packs.read(s))
            .and_then(|text| UsageBook::from_json(&text).ok())
    });
    // Which preview icon a nickname is: learnsets rule a species out for
    // sure; without them, a move nobody runs on it in either format counts.
    let learnsets = packs
        .first(Kind::Learnsets)
        .and_then(|s| packs.read(s))
        .and_then(|t| duelnote_infer::learnsets::Learnsets::from_json(&t).ok());
    let dex = packs
        .first(Kind::Dex)
        .and_then(|s| packs.read(s))
        .and_then(|t| duelnote_data::dex::Dex::from_json(&t).ok());
    let mut scan_names = scan_names_for(&book, learnsets.as_ref());
    if let Some(d) = &dex {
        let mut seen: std::collections::HashSet<String> = scan_names
            .iter()
            .map(|n| duelnote_battle::names::normalize(n))
            .collect();
        for sp in d.species.values().filter(|s| !s.battle_only) {
            if seen.insert(duelnote_battle::names::normalize(&sp.name)) {
                scan_names.push(sp.name.clone());
            }
        }
    }
    let item_names: Vec<String> = dex
        .as_ref()
        .map(|d| d.items.values().map(|it| it.name.clone()).collect())
        .unwrap_or_default();
    let move_names: Vec<String> = dex
        .as_ref()
        .map(|d| d.moves.values().map(|mv| mv.name.clone()).collect())
        .unwrap_or_default();
    if let Ok(mut known) = KNOWN_MOVES.write() {
        *known = (learnsets.clone(), usage.iter().flatten().cloned().collect());
    }
    duelnote_battle::names::set_move_check(Box::new(|species, mv| {
        let known = KNOWN_MOVES.read().ok()?;
        if let Some(answer) = known.0.as_ref().and_then(|l| l.could_know(species, mv)) {
            return Some(answer);
        }
        let answers: Vec<bool> = known
            .1
            .iter()
            .filter_map(|b| b.could_know(species, mv))
            .collect();
        (!answers.is_empty()).then(|| answers.contains(&true))
    }));
    Some(Calc {
        calc,
        book,
        usage,
        dex,
        learnsets,
        scan_names,
        item_names,
        move_names,
    })
}

/// The species a team scan can name: those with sets, and every species in
/// the game, so one nobody runs sets for still scans.
fn scan_names_for(
    book: &SetBook,
    learnsets: Option<&duelnote_infer::learnsets::Learnsets>,
) -> Vec<String> {
    let mut names = book.species();
    let mut seen: std::collections::HashSet<String> = names
        .iter()
        .map(|n| duelnote_battle::names::normalize(n))
        .collect();
    for id in learnsets.into_iter().flat_map(|l| l.species()) {
        if let Some(name) = duelnote_battle::names::species(id)
            && seen.insert(duelnote_battle::names::normalize(name))
        {
            names.push(name.to_string());
        }
    }
    names
}

/// What the nickname move check reads: learnsets, then usage.
type KnownMoves = (Option<duelnote_infer::learnsets::Learnsets>, Vec<UsageBook>);
static KNOWN_MOVES: std::sync::RwLock<KnownMoves> = std::sync::RwLock::new((None, Vec::new()));

/// Your saved teams, read again at the start of each battle.
fn saved_teams(store: Option<&Store>) -> Vec<StoredTeam> {
    store.and_then(|s| s.teams().ok()).unwrap_or_default()
}

/// Whose battler it is, for remembering nicknames: their trainer's name,
/// or empty for your own side. None until their name has been read.
fn trainer_of(state: &BattleState, side: Side) -> Option<String> {
    match side {
        Side::Own => Some(String::new()),
        Side::Opponent => state.opponent.trainer.clone(),
    }
}

/// Battlers shown by a name that isn't settled yet, which were named in an
/// earlier battle: (side, shown name, species). Each name is looked up once.
fn remembered(
    store: &Store,
    state: &BattleState,
    looked_up: &mut std::collections::HashSet<(Side, String)>,
) -> Vec<(Side, String, String)> {
    let mut found = Vec::new();
    for side in [Side::Own, Side::Opponent] {
        let Some(trainer) = trainer_of(state, side) else {
            continue;
        };
        for m in &state.side(side).team {
            // Settled: named by its picture or earlier, or a species name.
            let unsure = m.pending
                || (side == Side::Own
                    && m.nickname.is_none()
                    && duelnote_battle::names::species(&m.name).is_none());
            if !m.seen || !unsure || !looked_up.insert((side, m.name.clone())) {
                continue;
            }
            if let Ok(Some(species)) = store.nickname(side, &trainer, &m.name) {
                found.push((side, m.name.clone(), species));
            }
        }
    }
    found
}

/// How many species a question offers when nothing narrowed it down.
const LIKELY_CHOICES: usize = 6;

/// Fills the questions that have no choices, because team preview wasn't
/// recognised: your saved team first on your side, then the format's most
/// used species, leaving out those already on that side and any that can't
/// know a move it has used.
fn offer_likely(data: &mut LiveData, state: &BattleState, calc: Option<&Calc>, own: &[String]) {
    let usage = calc.and_then(|c| match state.format {
        Some(Format::Doubles) => c.usage[1].as_ref(),
        _ => c.usage[0].as_ref(),
    });
    let mut popular: Option<Vec<String>> = None;
    for (side, side_data) in [(Side::Own, &mut data.you), (Side::Opponent, &mut data.them)] {
        for b in &mut side_data.active {
            let Some(ask) = b.ask.as_mut().filter(|a| a.choices.is_empty()) else {
                continue;
            };
            let popular = popular.get_or_insert_with(|| {
                let (Some(c), Some(u)) = (calc, usage) else {
                    return Vec::new();
                };
                let mut all = c.book.species();
                all.retain(|n| u.usage(n).is_some());
                all.sort_by(|a, b| {
                    u.usage(b)
                        .unwrap_or(0.)
                        .total_cmp(&u.usage(a).unwrap_or(0.))
                });
                all
            });
            let mine = if side == Side::Own { own } else { &[] };
            ask.choices = likely_choices(state, side, &ask.shown, mine, popular);
        }
    }
}

/// Up to `LIKELY_CHOICES` species for a battler shown as `shown`, from
/// `mine` then `popular`, as (species, label).
fn likely_choices(
    state: &BattleState,
    side: Side,
    shown: &str,
    mine: &[String],
    popular: &[String],
) -> Vec<(String, String)> {
    use duelnote_battle::names::{could_know, display, same_mon};
    let moves = state
        .mon(side, shown)
        .map(|m| m.moves.clone())
        .unwrap_or_default();
    let team = &state.side(side).team;
    let mut picked: Vec<&String> = Vec::new();
    for name in mine.iter().chain(popular) {
        let taken = team.iter().any(|m| !m.pending && same_mon(&m.name, name));
        if taken
            || picked.iter().any(|p| same_mon(p, name))
            || !moves.iter().all(|mv| could_know(name, mv))
        {
            continue;
        }
        picked.push(name);
        if picked.len() == LIKELY_CHOICES {
            break;
        }
    }
    picked
        .into_iter()
        .map(|n| (n.clone(), display(n)))
        .collect()
}

/// Every species in your saved teams.
fn saved_species(teams: &[StoredTeam]) -> Vec<String> {
    teams
        .iter()
        .filter_map(|t| parse_team(&t.paste).ok())
        .flatten()
        .map(|m| m.species)
        .collect()
}

/// The saved team this battle is being played with, once enough is seen.
fn playing(teams: &[StoredTeam], state: &BattleState) -> Option<(i64, Vec<TeamMember>)> {
    let id = best_team(teams, state)?;
    let team = teams.iter().find(|t| t.id == id)?;
    Some((id, parse_team(&team.paste).ok()?))
}

/// Starts watching. Updates arrive on the returned channel until the window
/// drops it.
pub fn start(
    paths: Paths,
    status: Status,
    picks: Receiver<Pick>,
    scan: Scan,
    tap: PictureTap,
    control: Controls,
) -> Receiver<LiveUpdate> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("duelnote-watch".into())
        .spawn(move || run(paths, tx, status, picks, scan, tap, control))
        .expect("watcher thread");
    rx
}

fn now_ms() -> i64 {
    Timestamp::now().as_millisecond()
}

/// Starts the source the user picked. Phone needs scrcpy's server.
/// The phones adb can see now, by serial ("192.168.1.7:5555" when wireless).
fn adb_devices(adb: &Path) -> Vec<String> {
    let mut cmd = std::process::Command::new(adb);
    duelnote_capture::quiet(&mut cmd);
    let Ok(out) = cmd.arg("devices").output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .skip(1)
        .filter_map(|l| l.strip_suffix("\tdevice").map(str::to_string))
        .collect()
}

/// The source, recording and device chosen, as one string to compare.
fn wanted_source(store: Option<&Store>) -> String {
    let setting = |key| {
        store
            .and_then(|s| s.setting(key).ok().flatten())
            .unwrap_or_default()
    };
    format!(
        "{}|{}|{}",
        source_setting(store),
        setting(keys::RECORDING),
        setting(keys::DEVICE)
    )
}

fn source_setting(store: Option<&Store>) -> String {
    store
        .and_then(|s| s.setting(keys::SOURCE).ok().flatten())
        .unwrap_or_else(|| "phone".into())
}

fn open_source(
    store: Option<&Store>,
    paths: &Paths,
    tap: &PictureTap,
) -> Result<(FrameStream, &'static str), String> {
    if let Some(path) = env::var_os("DUELNOTE_FILE") {
        // Plays a recording as if it were live, for development.
        let mut options = FileOptions::new(path);
        options.pace = match env::var("DUELNOTE_FILE_PACE").as_deref() {
            Ok("fast") => Pace::Fastest,
            _ => Pace::RealTime,
        };
        // DUELNOTE_FILE_START skips to a point in the recording, in seconds.
        if let Some(secs) = env::var("DUELNOTE_FILE_START")
            .ok()
            .and_then(|s| s.parse().ok())
        {
            options.start = Duration::from_secs_f64(secs);
        }
        return Ok((play_file(options), "recording"));
    }
    let kind = source_setting(store);
    match kind.as_str() {
        "recording" => {
            let path = store
                .and_then(|s| s.setting(keys::RECORDING).ok().flatten())
                .ok_or("No recording picked yet")?;
            let mut options = FileOptions::new(path);
            options.pace = Pace::Fastest;
            Ok((play_file(options), "recording"))
        }
        "card" => Ok((
            start_card(CardOptions {
                index: crate::devices::chosen_card(store),
                sample_fps: DEFAULT_FPS,
                tap: Some(tap.clone()),
            }),
            "capture card",
        )),
        "window" => {
            let setting = |key| store.and_then(|s| s.setting(key).ok().flatten());
            let window_id = if CHOOSES_WINDOW {
                let app = setting(keys::WINDOW_APP).unwrap_or_default();
                let title = setting(keys::WINDOW_TITLE)
                    .ok_or("No window chosen yet: choose one in Settings")?;
                Some(
                    find_window(&list_windows(), &app, &title)
                        .ok_or_else(|| format!("\"{title}\" isn't open"))?,
                )
            } else {
                None
            };
            Ok((
                start_window(WindowOptions {
                    restore_token: setting(keys::WINDOW_TOKEN),
                    window_id,
                    sample_fps: DEFAULT_FPS,
                }),
                "window",
            ))
        }
        _ => {
            let server = paths
                .server
                .as_deref()
                .and_then(ServerFile::bundled)
                .or_else(ServerFile::system)
                .ok_or("Duelnote's phone helper is missing: reinstall Duelnote")?;
            let adb = paths.adb().ok_or("adb wasn't found: get it in Settings")?;
            // Wireless adb forgets the phone when adb restarts; reconnect to
            // the address that worked last time.
            if adb_devices(&adb).is_empty()
                && let Some(address) =
                    store.and_then(|s| s.setting(keys::PHONE_ADDRESS).ok().flatten())
            {
                let mut cmd = std::process::Command::new(&adb);
                duelnote_capture::quiet(&mut cmd);
                let _ = cmd.args(["connect", &address]).output();
                if adb_devices(&adb).is_empty() {
                    return Err(format!(
                        "No phone found. Couldn't reconnect to {address}: check wireless debugging is on"
                    ));
                }
            }
            let mut options = PhoneOptions::new(server);
            options.adb = Some(adb);
            // The phone chosen in Settings while it's connected. adb also
            // refuses unnamed commands when it sees more than one device, as
            // when one phone is on both USB and wireless, so one is always named.
            options.serial = env::var("DUELNOTE_PHONE").ok().or_else(|| {
                let devices = adb_devices(options.adb.as_deref()?);
                let setting = |key| store.and_then(|s| s.setting(key).ok().flatten());
                let (chosen, saved) = (setting(keys::DEVICE), setting(keys::PHONE_ADDRESS));
                [chosen, saved]
                    .into_iter()
                    .flatten()
                    .find(|a| devices.contains(a))
                    .or_else(|| (devices.len() > 1).then(|| devices[0].clone()))
            });
            options.display_id = env::var("DUELNOTE_PHONE_DISPLAY")
                .ok()
                .and_then(|d| d.parse().ok());
            Ok((start_phone(options), "phone"))
        }
    }
}

fn run(
    paths: Paths,
    tx: Sender<LiveUpdate>,
    status: Status,
    picks: Receiver<Pick>,
    scan: Scan,
    tap: PictureTap,
    control: Controls,
) {
    let tell = |ok: bool, text: String| {
        eprintln!("watch: {text}");
        crate::diag::line(&format!("status: {text}"));
        if let Ok(mut s) = status.lock() {
            *s = Some((ok, text.clone()));
        }
        let _ = tx.send(LiveUpdate::Status { ok, text });
    };
    let Some(models) = paths.models.clone() else {
        tell(false, "The reading models are missing".into());
        return;
    };
    // The pictures are loaded once, below, so the reader waits for them too.
    if !downloads_ready(&paths) {
        tell(false, "Waiting for the data and species pictures".into());
        while !downloads_ready(&paths) {
            thread::sleep(Duration::from_secs(1));
        }
    }
    let mut store = paths.store.as_deref().and_then(|p| Store::open(p).ok());
    let fixes = store
        .as_ref()
        .and_then(|s| s.word_fixes().ok())
        .unwrap_or_default();
    let keep_crops = store
        .as_ref()
        .is_none_or(|s| flag(s, keys::KEEP_CROPS, true));
    let mut pipeline = match Pipeline::new(Config {
        models,
        icons: paths.icons(),
        keep_crops,
        fixes,
        learned: store
            .as_ref()
            .and_then(|s| s.learned_icons().ok())
            .unwrap_or_default(),
    }) {
        Ok(p) => p,
        Err(e) => {
            tell(false, format!("Couldn't load the reading models: {e}"));
            return;
        }
    };
    let load = || match load_book(&paths) {
        Some((packs, book)) => {
            let calc = load_calc(&packs, book.clone());
            crate::diag::line(&format!(
                "data: packs built {}, regulation {}, {} species with sets, calculator {}, usage {}, learnsets {}",
                packs.manifest.built_at,
                packs.manifest.regulation.as_deref().unwrap_or("unknown"),
                book.species().len(),
                if calc.is_some() { "loaded" } else { "missing" },
                calc.as_ref().map_or("none".to_string(), |c| {
                    format!("{}/2 formats", c.usage.iter().flatten().count())
                }),
                if packs.first(Kind::Learnsets).is_some() {
                    "present"
                } else {
                    "missing"
                },
            ));
            (Some(book), calc)
        }
        None => {
            crate::diag::line("data: no packs cached yet");
            (None, None)
        }
    };
    let (mut book, mut calc) = load();
    let mut teams = saved_teams(store.as_ref());
    crate::diag::line(&format!(
        "start: Korean reader {}, {} saved teams, {} downloaded pictures",
        if paths.models.as_ref().is_some_and(|m| m
            .join("korean-pp-ocrv5-mobile-rec/inference.onnx")
            .is_file())
        {
            "bundled"
        } else {
            "missing"
        },
        teams.len(),
        paths
            .icons()
            .and_then(|d| std::fs::read_dir(d).ok())
            .map_or(0, |d| d.count())
    ));
    pipeline.set_own_species(saved_species(&teams));
    pipeline.set_rules(RuleData {
        own_team: Vec::new(),
        own_team_matched: false,
        known_moves: calc
            .as_ref()
            .map(|c| c.move_names.clone())
            .unwrap_or_default(),
    });
    type PreviewKey = (Vec<String>, Option<String>);
    let mut preview_cache: Option<(PreviewKey, Vec<SpeedRow>, Advice)> = None;
    let mut history_cache: Option<(String, Option<LastTimeData>)> = None;
    // Casual or Ranked, from the preview, kept until the battle is saved.
    let mut battle_mode: Option<String> = None;
    let mut tally = Tally::default();
    // Shown names already looked up in the remembered nicknames this battle.
    let mut looked_up: std::collections::HashSet<(Side, String)> = Default::default();
    // Your team as read off info screens during battles.
    let live_scan = Scan::default();
    let mut picked_team: Option<i64> = None;
    let mut ambiguous_team = false;
    let mut ambiguous_ids_live: Vec<i64> = Vec::new();
    let mut events: Vec<Event> = Vec::new();
    let mut started_at = now_ms();
    // A recording is read once; after that the watcher waits for a new choice.
    let mut finished: Option<String> = None;
    let mut read_again = 0;
    let mut told_stopped = false;
    loop {
        if control.stopped.load(Ordering::Relaxed) {
            if !told_stopped {
                tell(false, "Stopped".into());
                told_stopped = true;
            }
            thread::sleep(Duration::from_millis(300));
            continue;
        }
        told_stopped = false;
        let again = control.again.load(Ordering::Relaxed);
        if again != read_again {
            read_again = again;
            finished = None;
        }
        let wanted = wanted_source(store.as_ref());
        if finished.as_ref() == Some(&wanted) {
            thread::sleep(Duration::from_millis(300));
            continue;
        }
        finished = None;
        let (stream, what) = match open_source(store.as_ref(), &paths, &tap) {
            Ok(opened) => opened,
            Err(e) => {
                tell(false, e);
                thread::sleep(RETRY);
                continue;
            }
        };
        tell(true, format!("Connecting to the {what}"));
        let reading = what == "recording" && env::var_os("DUELNOTE_FILE").is_none();
        if let Ok(mut p) = control.progress.lock() {
            *p = reading.then(|| Progress {
                total: store
                    .as_ref()
                    .and_then(|s| s.setting(keys::RECORDING).ok().flatten())
                    .and_then(|path| VideoFile::open(Path::new(&path)).ok())
                    .and_then(|v| v.duration),
                ..Progress::default()
            });
        }
        let mut connected = false;
        let mut frames: u64 = 0;
        // Frames in a row that couldn't be read.
        let mut failures: u32 = 0;
        while let Some(event) = stream.recv() {
            let frame = match event {
                SourceEvent::Frame(frame) => frame,
                SourceEvent::Failed(e) => {
                    tell(false, format!("Can't read the {what}: {e}"));
                    break;
                }
                SourceEvent::Ended => {
                    if env::var_os("DUELNOTE_FILE").is_some() {
                        tell(true, "Recording finished".into());
                        return;
                    }
                    if what == "recording" {
                        tell(true, "Recording finished".into());
                        finished = Some(wanted.clone());
                        if let Ok(mut p) = control.progress.lock()
                            && let Some(p) = p.as_mut()
                        {
                            p.finished = true;
                        }
                    }
                    break;
                }
                SourceEvent::RestoreToken(token) => {
                    if let Some(store) = store.as_mut() {
                        let _ = store.set_setting(keys::WINDOW_TOKEN, &token);
                    }
                    continue;
                }
            };
            frames += 1;
            if control.stopped.load(Ordering::Relaxed) {
                break;
            }
            if reading
                && let Ok(mut p) = control.progress.lock()
                && let Some(p) = p.as_mut()
            {
                p.done = frame.time;
            }
            // Every few seconds, notice a new choice of source or device in Settings.
            if frames.is_multiple_of(40) && wanted_source(store.as_ref()) != wanted {
                tell(true, "Switching source".into());
                break;
            }
            if !connected {
                connected = true;
                // Remember a wireless phone's address for reconnecting later.
                if what == "phone"
                    && let Some(adb) = paths.adb()
                    && let Some(address) = adb_devices(&adb).into_iter().find(|d| d.contains(':'))
                    && let Some(store) = store.as_mut()
                {
                    let _ = store.set_setting(keys::PHONE_ADDRESS, &address);
                }
                let text = match what {
                    "recording" => "Playing a recording".to_string(),
                    "phone" => "Phone connected".to_string(),
                    other => format!("Reading the {other}"),
                };
                tell(true, text);
            }
            let mut team_just_picked = false;
            while let Ok(pick) = picks.try_recv() {
                match pick {
                    Pick::Preview(slot, species) => {
                        if let Some(png) = pipeline.pick(slot, &species)
                            && let Some(store) = store.as_mut()
                            && let Err(e) = store.learn_icon(&species, &png, now_ms())
                        {
                            tell(false, format!("Couldn't keep the picture: {e}"));
                        }
                    }
                    Pick::Battler {
                        theirs,
                        shown,
                        species,
                    } => {
                        let side = if theirs { Side::Opponent } else { Side::Own };
                        // Its event comes out with this frame's readings.
                        pipeline.name_battler(frame.time, side, &shown, &species);
                        if let Some(trainer) = trainer_of(pipeline.state(), side)
                            && let Some(store) = store.as_mut()
                            && let Err(e) =
                                store.learn_nickname(side, &trainer, &shown, &species, now_ms())
                        {
                            tell(false, format!("Couldn't remember the nickname: {e}"));
                        }
                    }
                    Pick::Team(id) => {
                        picked_team = Some(id);
                        ambiguous_team = false;
                        ambiguous_ids_live.clear();
                        preview_cache = None;
                        team_just_picked = true;
                    }
                }
            }
            // Nicknames named in an earlier battle, for this trainer.
            if let Some(store) = store.as_ref() {
                for (side, shown, species) in remembered(store, pipeline.state(), &mut looked_up) {
                    pipeline.name_battler(frame.time, side, &shown, &species);
                }
            }
            let image = Image::new(frame.width, frame.height, frame.rgb.to_vec());
            let read_started = std::time::Instant::now();
            if frames.is_multiple_of(SCAN_EVERY) && scan.lock().is_ok_and(|s| s.active) {
                scan_frame(&mut pipeline, &image, calc.as_ref(), &scan);
            }
            // Pre-battle Show Summary or in-battle info screens: read your
            // team's moves, ability, item and stats when no saved team is
            // already matched. In Doubles, never read bare MoveMenu frames
            // (HUD greenness can't tell which partner's moves are open).
            let mut seen_more = false;
            let in_battle = !events.is_empty() && pipeline.battle_started();
            let pre_battle_summary = !events.is_empty()
                && !pipeline.battle_started()
                && pipeline.last_screen() != Some(duelnote_vision::ScreenType::TeamPreview);
            if frames.is_multiple_of(LIVE_SCAN_EVERY)
                && (pre_battle_summary
                    || (in_battle && playing(&teams, pipeline.state()).is_none()))
            {
                let before = live_scan.lock().map(|s| s.members.len()).unwrap_or(0);
                if let Some(c) = calc.as_ref() {
                    if pre_battle_summary {
                        // Show Summary opened from Team Preview: any Champions species can appear.
                        scan_names(
                            &mut pipeline,
                            &image,
                            c,
                            &live_scan,
                            &c.scan_names,
                            true,
                            true,
                        );
                        let scanned = live_scan.lock().map(|s| s.team()).unwrap_or_default();
                        if !scanned.is_empty() {
                            pipeline.observe_own_preview(frame.time, scanned);
                        }
                    } else {
                        // Only your own side's names, so their battlers on the same
                        // screen can't take your moves.
                        let yours: Vec<String> = pipeline
                            .state()
                            .own
                            .team
                            .iter()
                            .map(|m| m.name.clone())
                            .collect();
                        if !yours.is_empty() {
                            let allow_move_menu = pipeline.state().format != Some(Format::Doubles);
                            scan_names(
                                &mut pipeline,
                                &image,
                                c,
                                &live_scan,
                                &yours,
                                false,
                                allow_move_menu,
                            );
                        }
                    }
                }
                seen_more = live_scan
                    .lock()
                    .is_ok_and(|s| s.members.len() != before || s.last.is_some());
            }
            let outputs = match pipeline.frame(frame.time, &image) {
                Ok(o) => {
                    if failures >= FAILURES_SHOWN {
                        tell(true, format!("Reading the {what} again"));
                    }
                    failures = 0;
                    o
                }
                // One lost frame changes nothing the user sees; the log gets
                // the details, and the status only says so if it keeps happening.
                Err(e) => {
                    failures += 1;
                    if failures == 1 || failures.is_multiple_of(100) {
                        crate::diag::warn(&format!(
                            "a {}x{} frame couldn't be read ({failures} in a row): {e}",
                            frame.width, frame.height
                        ));
                    }
                    if failures == FAILURES_SHOWN {
                        tell(false, format!("Can't read the {what}: {e}"));
                    }
                    continue;
                }
            };
            tally.frames += 1;
            tally.ms += read_started.elapsed().as_millis();
            tally.size = (frame.width, frame.height);
            for out in &outputs {
                match out {
                    Output::Message(_) => tally.messages += 1,
                    Output::Event(e)
                        if matches!(e.kind, duelnote_battle::event::EventKind::Hp { .. }) =>
                    {
                        tally.health += 1
                    }
                    Output::Event(_) => tally.events += 1,
                    Output::Preview { slots, .. } => {
                        tally.previews += 1;
                        tally.recognised = slots
                            .iter()
                            .filter(|s| s.sure || s.picked.is_some())
                            .count();
                    }
                    _ => {}
                }
            }
            if tally.since.elapsed() >= DIAG_EVERY {
                if store
                    .as_ref()
                    .is_none_or(|s| flag(s, keys::DIAGNOSTIC_LOG, true))
                {
                    crate::diag::set(true);
                    crate::diag::line(&tally.summary(what));
                } else {
                    crate::diag::set(false);
                }
                tally = Tally::default();
            }
            let mut changed = false;
            for out in outputs {
                match out {
                    Output::Event(e) => {
                        crate::diag::line(&format!("battle: {}", crate::diag::event(&e)));
                        if events.is_empty() {
                            started_at = now_ms();
                            teams = saved_teams(store.as_ref());
                            pipeline.set_own_species(saved_species(&teams));
                            // Data that arrived since starting (first run).
                            if book.is_none() {
                                (book, calc) = load();
                            }
                            pipeline.set_rules(RuleData {
                                own_team: Vec::new(),
                                own_team_matched: false,
                                known_moves: calc
                                    .as_ref()
                                    .map(|c| c.move_names.clone())
                                    .unwrap_or_default(),
                            });
                        }
                        if matches!(e.kind, EventKind::Preview { .. })
                            && events.len() == 1
                            && matches!(events[0].kind, EventKind::Preview { .. })
                        {
                            events[0] = e;
                        } else {
                            events = pipeline.events().to_vec();
                        }
                        changed = true;
                    }
                    Output::Finished {
                        events: done,
                        crops,
                    } => {
                        if duelnote_battle::storage::is_preview_only(&done) {
                            events.clear();
                            looked_up.clear();
                            picked_team = None;
                            ambiguous_team = false;
                            ambiguous_ids_live.clear();
                            if let Ok(mut s) = live_scan.lock() {
                                s.clear();
                            }
                            changed = false;
                            continue;
                        }
                        let done_state = BattleState::from_events(&done);
                        let matched = picked_team
                            .and_then(|id| {
                                let t = teams.iter().find(|x| x.id == id)?;
                                Some((id, parse_team(&t.paste).ok()?))
                            })
                            .or_else(|| {
                                (!ambiguous_team)
                                    .then(|| playing(&teams, &done_state))
                                    .flatten()
                            });
                        let team_for_ui = matched.clone().or_else(|| {
                            let read = live_scan.lock().ok()?.team();
                            (!read.is_empty()).then_some((0, read))
                        });
                        let panels = calc
                            .as_ref()
                            .zip(team_for_ui.as_ref())
                            .map(|(c, (_, t))| panels_for_state(c, t, &done_state))
                            .unwrap_or_default();
                        let mut final_data = live_data_with(
                            &done,
                            panels,
                            book.as_ref(),
                            team_for_ui.as_ref().map(|(_, t)| t.as_slice()),
                        );
                        fill_slot_moves(
                            &mut final_data,
                            team_for_ui.as_ref().map(|(_, t)| t.as_slice()),
                            &live_scan,
                        );
                        let _ = tx.send(LiveUpdate::Battle(Box::new(final_data)));
                        let team = matched.map(|t| t.0);
                        if let Some(store) = store.as_mut() {
                            match save(store, started_at, what, &done, &crops) {
                                Ok(id) => {
                                    let regulation = Packs::open(&pack_source(), &paths.packs)
                                        .ok()
                                        .and_then(|p| p.manifest.regulation);
                                    let _ = store.set_battle_meta(
                                        id,
                                        battle_mode.take().as_deref(),
                                        regulation.as_deref(),
                                    );
                                    if let Err(e) = store.set_battle_team(id, team) {
                                        tell(
                                            false,
                                            format!("Couldn't link the battle to its team: {e}"),
                                        );
                                    }
                                    eprintln!("watch: saved battle {id}");
                                    crate::diag::line(&format!("battle: saved as battle {id}"));
                                    let _ = tx.send(LiveUpdate::Saved(id));
                                }
                                Err(e) => tell(false, format!("Couldn't save the battle: {e}")),
                            }
                        }
                        events.clear();
                        looked_up.clear();
                        picked_team = None;
                        ambiguous_team = false;
                        ambiguous_ids_live.clear();
                        if let Ok(mut s) = live_scan.lock() {
                            s.clear();
                        }
                        changed = false;
                    }
                    Output::Preview {
                        doubles,
                        slots,
                        trainer,
                        mode,
                    } => {
                        if mode.is_some() {
                            battle_mode = mode;
                        }
                        teams = saved_teams(store.as_ref());
                        // Point 5: scan your own 6 species + held items from
                        // the left side of Team Preview.
                        if let Some(c) = calc.as_ref()
                            && let Ok(own_rows) =
                                pipeline.scan_own_preview(&image, &c.scan_names, &c.item_names)
                            && !own_rows.is_empty()
                        {
                            if let Ok(mut s) = live_scan.lock() {
                                for (sp, item) in own_rows {
                                    s.set_preview_member(&sp, item);
                                }
                            }
                            let scanned = live_scan.lock().map(|s| s.team()).unwrap_or_default();
                            if !scanned.is_empty() {
                                pipeline.observe_own_preview(frame.time, scanned);
                            }
                        }
                        let scanned_team = live_scan.lock().map(|s| s.team()).unwrap_or_default();
                        let mut ambiguous_ids: Vec<i64> = Vec::new();
                        let team = if let Some(id) = picked_team {
                            teams.iter().find(|t| t.id == id).and_then(|t| {
                                Some((format!("{}, chosen", t.name), parse_team(&t.paste).ok()?))
                            })
                        } else if !scanned_team.is_empty() {
                            let matches = matching_teams_for_preview(&teams, &scanned_team);
                            if matches.len() >= 2 {
                                ambiguous_team = true;
                                ambiguous_ids = matches.clone();
                                ambiguous_ids_live = matches;
                                None
                            } else if let Some(&id) = matches.first() {
                                ambiguous_team = false;
                                ambiguous_ids_live.clear();
                                teams.iter().find(|t| t.id == id).and_then(|t| {
                                    Some((
                                        format!("{}, matched from preview", t.name),
                                        parse_team(&t.paste).ok()?,
                                    ))
                                })
                            } else {
                                ambiguous_team = false;
                                let label = if teams.is_empty() {
                                    "Read from team preview".to_string()
                                } else {
                                    "New team from preview".to_string()
                                };
                                Some((label, scanned_team))
                            }
                        } else {
                            ambiguous_team = false;
                            store.as_ref().and_then(likely_team)
                        };
                        let mut data = preview_data(
                            doubles,
                            &slots,
                            team.as_ref().map(|(n, t)| (n.as_str(), t.as_slice())),
                            book.as_ref(),
                        );
                        if !ambiguous_ids.is_empty()
                            && let Some(s) = store.as_ref()
                        {
                            data.ambiguous_teams = matched_team_options(
                                &ambiguous_ids,
                                &teams,
                                &s.list().unwrap_or_default(),
                                &s.battle_teams().unwrap_or_default(),
                                &s.tags().unwrap_or_default(),
                                &s.team_tag_ids().unwrap_or_default(),
                                Timestamp::now(),
                                &jiff::tz::TimeZone::system(),
                            );
                        }
                        // Speed tiers and advice change only when a slot is
                        // named, so they are worked out again only then.
                        let names: Vec<String> =
                            data.theirs.iter().filter_map(|s| s.name.clone()).collect();
                        let key = (
                            names.clone(),
                            team.as_ref().map(|(n, t)| {
                                format!(
                                    "{n}:{}",
                                    t.iter()
                                        .map(|m| format!(
                                            "{}@{}",
                                            m.species,
                                            m.item.as_deref().unwrap_or("")
                                        ))
                                        .collect::<Vec<_>>()
                                        .join(",")
                                )
                            }),
                        );
                        if preview_cache.as_ref().map(|c| &c.0) != Some(&key) {
                            let yours = team.as_ref().map_or(&[][..], |t| t.1.as_slice());
                            let worked = calc.as_ref().and_then(|c| {
                                let speed = speed_tiers(yours, &names, &c.book, &c.calc).ok()?;
                                let format = if doubles {
                                    Format::Doubles
                                } else {
                                    Format::Singles
                                };
                                let usage = c.usage[usize::from(doubles)].as_ref();
                                let advice =
                                    advise(yours, &names, format, &c.book, usage, &speed, &c.calc)
                                        .unwrap_or_default();
                                Some((speed_rows(&speed), advice))
                            });
                            let (rows, advice) = worked.unwrap_or_default();
                            preview_cache = Some((key, rows, advice));
                        }
                        if let Some((_, rows, advice)) = &preview_cache {
                            data.speed = rows.clone();
                            apply_advice(&mut data, advice);
                        }
                        if let Some(name) = &trainer {
                            if history_cache.as_ref().map(|c| &c.0) != Some(name) {
                                let last = store.as_ref().and_then(|s| met_before(s, name));
                                history_cache = Some((name.clone(), last));
                            }
                            data.last_time = history_cache.as_ref().and_then(|c| c.1.clone());
                        }
                        data.trainer = trainer;
                        let _ = tx.send(LiveUpdate::Preview(Box::new(data)));
                    }
                    Output::Note(n) => {
                        let n = n.trim();
                        if let Some((_, labels)) = n.split_once("known labels on screen") {
                            // Checked every few frames until it settles: summed up
                            // in the periodic line instead.
                            tally.layout_checks += 1;
                            let labels = labels.trim_start_matches(':').trim();
                            if labels.split(", ").count() > tally.best_labels.split(", ").count()
                                || tally.best_labels.is_empty()
                            {
                                tally.best_labels = labels.to_string();
                            }
                        } else if n.starts_with("layout") {
                            crate::diag::changed("layout", n);
                        } else if n.contains("  icon ") {
                            crate::diag::line(n);
                        } else if let Some((_, species)) = n.split_once(" is ")
                            && n.contains("  picture ")
                        {
                            crate::diag::line(&format!("picture: a battler's box shows {species}"));
                        }
                    }
                    Output::Message(_) => {}
                }
            }
            if changed || seen_more || team_just_picked {
                // A saved team (explicitly picked if ambiguous, else auto-matched),
                // or else what the info screens have shown (held back while ambiguous).
                let team = picked_team
                    .and_then(|id| {
                        let t = teams.iter().find(|x| x.id == id)?;
                        Some((id, parse_team(&t.paste).ok()?))
                    })
                    .or_else(|| {
                        if ambiguous_team {
                            None
                        } else {
                            playing(&teams, pipeline.state()).or_else(|| {
                                let read = live_scan.lock().ok()?.team();
                                (!read.is_empty()).then_some((0, read))
                            })
                        }
                    });
                if let Some((id, t)) = &team {
                    pipeline.set_own_species(t.iter().map(|m| m.species.clone()).collect());
                    pipeline.set_rules(RuleData {
                        own_team: t.clone(),
                        own_team_matched: *id != 0,
                        known_moves: calc
                            .as_ref()
                            .map(|c| c.move_names.clone())
                            .unwrap_or_default(),
                    });
                }
                if !duelnote_battle::storage::is_preview_only(&events) {
                    let panels = calc
                        .as_ref()
                        .zip(team.as_ref())
                        .map(|(c, (_, t))| panels_for(c, t, &pipeline))
                        .unwrap_or_default();
                    let mut data = live_data_with(
                        &events,
                        panels,
                        book.as_ref(),
                        team.as_ref().map(|(_, t)| t.as_slice()),
                    );
                    let own = team
                        .as_ref()
                        .map(|(_, t)| t.iter().map(|m| m.species.clone()).collect())
                        .unwrap_or_else(|| saved_species(&teams));
                    offer_likely(&mut data, pipeline.state(), calc.as_ref(), &own);
                    fill_slot_moves(
                        &mut data,
                        team.as_ref().map(|(_, t)| t.as_slice()),
                        &live_scan,
                    );
                    data.speed_cue = calc
                        .as_ref()
                        .zip(team.as_ref())
                        .and_then(|(c, (_, t))| speed_cue(pipeline.state(), t, &c.book, &c.calc));
                    data.speed_order = calc
                        .as_ref()
                        .map(|c| {
                            let own_slice = team.as_ref().map_or(&[][..], |(_, t)| t.as_slice());
                            let order =
                                live_speed_order(pipeline.state(), own_slice, &c.book, &c.calc);
                            live_speed_rows(&order)
                        })
                        .unwrap_or_default();
                    if ambiguous_team
                        && !ambiguous_ids_live.is_empty()
                        && let Some(s) = store.as_ref()
                    {
                        data.ambiguous_teams = matched_team_options(
                            &ambiguous_ids_live,
                            &teams,
                            &s.list().unwrap_or_default(),
                            &s.battle_teams().unwrap_or_default(),
                            &s.tags().unwrap_or_default(),
                            &s.team_tag_ids().unwrap_or_default(),
                            Timestamp::now(),
                            &jiff::tz::TimeZone::system(),
                        );
                    }
                    if tx.send(LiveUpdate::Battle(Box::new(data))).is_err() {
                        return;
                    }
                }
            }
        }
        if !connected && finished.is_none() {
            tell(false, format!("Can't reach the {what}"));
        }
        if finished.is_none() {
            thread::sleep(RETRY);
        }
    }
}

/// The last time you met this trainer, from the battles stored against them.
fn met_before(store: &Store, trainer: &str) -> Option<LastTimeData> {
    let key = duelnote_battle::names::normalize(trainer);
    let battles: Vec<_> = store
        .list()
        .ok()?
        .into_iter()
        .filter(|s| {
            s.opponent
                .as_deref()
                .is_some_and(|o| duelnote_battle::names::normalize(o) == key)
        })
        .filter_map(|s| {
            let events = store.events(s.id).ok()?;
            Some((s, events))
        })
        .collect();
    last_time(
        trainer,
        &battles,
        Timestamp::now(),
        &jiff::tz::TimeZone::system(),
    )
}

/// During a battle, the whole screen is read this often (in frames), to
/// pick up info screens.
const LIVE_SCAN_EVERY: u64 = 12;

/// How often the diagnostic log gets a summary.
const DIAG_EVERY: Duration = Duration::from_secs(10);

/// What the reader did since the last summary: counts only, no text.
struct Tally {
    since: std::time::Instant,
    frames: u64,
    ms: u128,
    size: (u32, u32),
    messages: u64,
    health: u64,
    events: u64,
    previews: u64,
    recognised: usize,
    /// Layout checks against the screen's labels, and the most labels one found.
    layout_checks: u64,
    best_labels: String,
}

impl Default for Tally {
    fn default() -> Self {
        Self {
            since: std::time::Instant::now(),
            frames: 0,
            ms: 0,
            size: (0, 0),
            messages: 0,
            health: 0,
            events: 0,
            previews: 0,
            recognised: 0,
            layout_checks: 0,
            best_labels: String::new(),
        }
    }
}

impl Tally {
    fn summary(&self, source: &str) -> String {
        let per_frame = self.ms / u128::from(self.frames.max(1));
        format!(
            "{source} {}x{}: {} frames, {per_frame} ms each; {} messages, {} health readings, {} other events; team preview seen {} times ({} of 6 recognised); {} layout checks{}",
            self.size.0,
            self.size.1,
            self.frames,
            self.messages,
            self.health,
            self.events,
            self.previews,
            self.recognised,
            self.layout_checks,
            if self.best_labels.is_empty() {
                String::new()
            } else {
                format!(", most labels found: {}", self.best_labels)
            }
        )
    }
}

/// What a team scan made of one frame, for the log: no names but species.
fn scan_note(read: &Result<duelnote_pipeline::ScanRead, String>) -> String {
    match read {
        Err(e) => format!("problem: team scan couldn't read the frame: {e}"),
        Ok(r) => match &r.active {
            None if !r.team_items.is_empty() => format!(
                "team scan: team list with {} held items",
                r.team_items.len()
            ),
            None => "team scan: not a summary screen".into(),
            Some((None, _)) => {
                "team scan: a summary screen, but no known species name on it".into()
            }
            Some((Some(species), p)) => format!(
                "team scan: {species}: {} moves, ability {}, item {}, nature {}, stats {}, stat points {}, list items {}",
                p.moves.len(),
                p.ability.as_deref().unwrap_or("not read"),
                p.item.as_deref().unwrap_or("not read"),
                p.nature.as_deref().unwrap_or("not read"),
                p.stats.iter().filter(|v| v.is_some()).count(),
                p.sps.iter().filter(|v| v.is_some()).count(),
                r.team_items.len(),
            ),
        },
    }
}

/// While scanning, a summary page is read about this often (in frames).
const SCAN_EVERY: u64 = 8;

/// Reads a team member's summary page into the scan.
fn scan_frame(pipeline: &mut Pipeline, image: &Image, calc: Option<&Calc>, scan: &Scan) {
    let Some(c) = calc else {
        crate::diag::changed(
            "scan",
            "team scan: can't read yet, the game data isn't loaded",
        );
        return;
    };
    scan_names(pipeline, image, c, scan, &c.scan_names, true, true);
}

/// Reads a summary and any visible team-list held items into `scan`, for
/// members named in `names`.
fn scan_names(
    pipeline: &mut Pipeline,
    image: &Image,
    c: &Calc,
    scan: &Scan,
    names: &[String],
    create_items: bool,
    allow_move_menu: bool,
) {
    let read = pipeline.scan_frame_strict(image, names, &c.item_names, allow_move_menu);
    crate::diag::changed("scan", &scan_note(&read));
    let Ok(read) = read else {
        return;
    };
    if (!read.team_species.is_empty() || !read.team_items.is_empty())
        && let Ok(mut s) = scan.lock()
    {
        if create_items {
            for sp in &read.team_species {
                s.ensure_member(sp);
            }
        }
        for (sp, item) in &read.team_items {
            s.set_item(sp, item.clone(), create_items);
        }
    }
    let Some((Some(species), raw_page)) = read.active else {
        return;
    };
    let page =
        crate::scan::sanitize_summary(&species, raw_page, c.dex.as_ref(), c.learnsets.as_ref());
    if !page.has_stats() && !page.has_moves() && page.ability.is_none() && page.item.is_none() {
        return;
    }
    let shown = page
        .has_stats()
        .then_some((page.nature.clone(), page.stats));
    let at = match scan.lock() {
        Ok(mut s) => s.add(&species, page),
        Err(_) => return,
    };
    // Stat points the screen didn't print are worked out from the stats.
    let missing = scan
        .lock()
        .is_ok_and(|s| s.members.get(at).is_some_and(|m| m.sps.is_none()));
    if missing
        && let Some((nature, stats)) = shown
        && let Ok(sps) =
            duelnote_infer::spread::stat_points(&species, nature.as_deref(), &stats, &c.calc)
        && let Ok(mut s) = scan.lock()
        && let Some(m) = s.members.get_mut(at)
    {
        m.sps = Some(sps);
    }
}

/// Populates `your_moves_by_slot` (and `your_moves` for slot 0) for every
/// active battler on your side from the matched saved team or scanned summary.
fn fill_slot_moves(data: &mut LiveData, team: Option<&[TeamMember]>, live_scan: &Scan) {
    let scanned = live_scan.lock().ok().map(|s| s.team()).unwrap_or_default();
    if data.your_moves_by_slot.len() < data.you.active.len() {
        data.your_moves_by_slot
            .resize(data.you.active.len(), Vec::new());
    }
    for (slot, active) in data.you.active.iter().enumerate() {
        let from_team = team
            .and_then(|t| {
                t.iter()
                    .find(|m| duelnote_battle::names::same_mon(&active.name, &m.species))
            })
            .filter(|m| !m.moves.is_empty())
            .map(|m| m.moves.clone());
        let from_scan = scanned
            .iter()
            .find(|m| duelnote_battle::names::same_mon(&active.name, &m.species))
            .filter(|m| !m.moves.is_empty())
            .map(|m| m.moves.clone());
        if let Some(moves) = from_team.or(from_scan)
            && moves.len() >= data.your_moves_by_slot[slot].len()
        {
            data.your_moves_by_slot[slot] = moves;
        }
    }
    if let Some(first) = data.your_moves_by_slot.first() {
        data.your_moves = first.clone();
    }
}

/// A panel for each of your battlers on the field, by slot.
fn panels_for(c: &Calc, team: &[TeamMember], pipeline: &Pipeline) -> Vec<Option<LivePanel>> {
    panels_for_state(c, team, pipeline.state())
}

fn panels_for_state(c: &Calc, team: &[TeamMember], state: &BattleState) -> Vec<Option<LivePanel>> {
    let slots = if state.format == Some(Format::Doubles) {
        2
    } else {
        1
    };
    (0..slots)
        .map(|slot| {
            let p = panel(state, team, &c.book, &c.calc, slot).ok()?;
            (!p.options.is_empty() || !p.threats.is_empty()).then(|| live_panel(&p))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use duelnote_battle::state::MonState;

    fn mon(name: &str, pending: bool) -> MonState {
        MonState {
            name: name.into(),
            seen: true,
            pending,
            ..Default::default()
        }
    }

    #[test]
    fn nicknames_named_before_come_back_once_per_battle() {
        let mut store = Store::in_memory().unwrap();
        store
            .learn_nickname(Side::Opponent, "Teo", "Sparky", "rotom-wash", 1)
            .unwrap();
        store
            .learn_nickname(Side::Own, "", "Sir Bubbles", "primarina", 1)
            .unwrap();
        let mut state = BattleState::default();
        state.opponent.team = vec![mon("Sparky", true), mon("garchomp", false)];
        state.own.team = vec![mon("Sir Bubbles", false), mon("Metagross", false)];
        let mut looked_up = Default::default();

        // Their trainer isn't read yet, so only your own side is looked up.
        let found = remembered(&store, &state, &mut looked_up);
        assert_eq!(
            found,
            [(Side::Own, "Sir Bubbles".into(), "primarina".into())]
        );

        state.opponent.trainer = Some("Teo".into());
        let found = remembered(&store, &state, &mut looked_up);
        assert_eq!(
            found,
            [(Side::Opponent, "Sparky".into(), "rotom-wash".into())]
        );
        assert!(remembered(&store, &state, &mut looked_up).is_empty());

        // Another trainer's Sparky is someone else's.
        let mut looked_up = Default::default();
        state.opponent.trainer = Some("Mira".into());
        let found = remembered(&store, &state, &mut looked_up);
        assert!(found.iter().all(|f| f.0 == Side::Own));
    }

    #[test]
    fn team_scan_names_species_without_sets() {
        let book = SetBook::from_published("var SETDEX_CHAMPIONS = {};").unwrap();
        let learnsets = duelnote_infer::learnsets::Learnsets::from_json(
            r#"{"latias": ["mistball"], "greninja": ["watershuriken"]}"#,
        )
        .unwrap();
        let mut names = scan_names_for(&book, Some(&learnsets));
        names.sort();
        assert_eq!(names, ["Greninja", "Latias"]);
    }

    #[test]
    fn unrecognised_previews_offer_your_team_then_popular_species() {
        let mut state = BattleState::default();
        state.own.team = vec![mon("Sir Bubbles", true), mon("Metagross", false)];
        let mine: Vec<String> = ["Metagross", "Primarina"].map(String::from).into();
        let popular: Vec<String> = ["Incineroar", "Primarina", "Garchomp"]
            .map(String::from)
            .into();
        let names = |c: Vec<(String, String)>| c.into_iter().map(|c| c.0).collect::<Vec<_>>();
        // Metagross is already out; Primarina isn't offered twice.
        assert_eq!(
            names(likely_choices(
                &state,
                Side::Own,
                "Sir Bubbles",
                &mine,
                &popular
            )),
            ["Primarina", "Incineroar", "Garchomp"]
        );
    }

    #[test]
    fn fill_slot_moves_populates_each_doubles_partner_independently() {
        let mut data = live_data_with(&[], Vec::new(), None, None);
        data.doubles = true;
        data.you.active = vec![
            duelnote_ui::model::BattlerData {
                name: "Slowbro".into(),
                health: duelnote_ui::model::HealthData::Unknown,
                previous: None,
                tags: Vec::new(),
                shown: None,
                ask: None,
                revealed_moves: Vec::new(),
            },
            duelnote_ui::model::BattlerData {
                name: "Garchomp".into(),
                health: duelnote_ui::model::HealthData::Unknown,
                previous: None,
                tags: Vec::new(),
                shown: None,
                ask: None,
                revealed_moves: Vec::new(),
            },
        ];
        let team = parse_team(
            "Slowbro\n- Scald\n- Calm Mind\n- Slack Off\n- Grass Knot\n\nGarchomp\n- Earthquake\n- Dragon Claw\n- Rock Slide\n- Poison Jab\n",
        )
        .unwrap();
        let scan = Scan::default();
        fill_slot_moves(&mut data, Some(&team), &scan);
        assert_eq!(
            data.your_moves_by_slot[0],
            ["Scald", "Calm Mind", "Slack Off", "Grass Knot"]
        );
        assert_eq!(
            data.your_moves_by_slot[1],
            ["Earthquake", "Dragon Claw", "Rock Slide", "Poison Jab"]
        );
    }
}
