//! The window's view of the store: history, review and fixes, teams and settings.

use std::{
    cell::RefCell,
    fs,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering, mpsc},
    thread,
};

use duelnote_battle::{
    event::{EventKind, Format, Outcome},
    message::parse,
    state::BattleState,
    storage::{Edit, Store, StoreError},
    team::{Gender, TeamMember, draft, parse_team, write_team},
};
use duelnote_calc::Calculator;
use duelnote_data::{
    dex::Dex,
    icons::{IconCache, IconError, IconManifest},
    packs::{self, Kind, Packs},
};
use duelnote_infer::{SetBook, learnsets::Learnsets, usage::UsageBook};
use duelnote_ui::model::{
    Backend, BuilderCatalog, BuilderMember, DeviceRow, DexAbilityInfo, DexItemInfo, DexMoveInfo,
    DexSpeciesInfo, HistoryEntry, Link, LiveUpdate, NewerData, PasteCheck, PopularSpreadInfo,
    PracticeData, Quality, ReviewAction, ReviewData, SampleSetInfo, ScanData, SettingAction,
    SettingsData, SourceKind, SpeciesBuilderExtras, StatsData, StatsFilter, TeamAction, TeamsData,
    TypeChartData, ViewerState, WaitingData, WindowChoice, dex_id,
};
use jiff::{Timestamp, tz::TimeZone};

use crate::{
    bridge::{better_moves, calc_moments, history_entry, review_data},
    live::{Paths, Pick, Status, flag, keys, pack_source, skip},
    scan::Scan,
    teams::{Played, default_name, members, teams_data},
};

/// Evidence crops are deleted after this many days.
const CROP_DAYS: i64 = 30;

/// The calculator and the sets, shared once started.
type Engine = Rc<(Calculator, SetBook)>;

/// Downloads running in the background, for the Settings page.
#[derive(Default)]
struct Jobs {
    data_busy: bool,
    data_error: Option<String>,
    pictures: Option<(usize, usize)>,
    pictures_error: Option<String>,
    adb_busy: bool,
    adb_error: Option<String>,
}

/// Cached Champions dex, learnsets, sets and usage for the Visual Team Builder.
#[derive(Default)]
struct BuilderCache {
    catalog: Rc<BuilderCatalog>,
    learnsets: Learnsets,
    sets: SetBook,
    usage_singles: UsageBook,
    usage_doubles: UsageBook,
}

pub struct StoreBackend {
    store: RefCell<Store>,
    /// The calculator and sets for replay steps, loaded on first use.
    calc: RefCell<Option<Option<Engine>>>,
    /// Visual Team Builder catalog and pack helpers, loaded on first use.
    builder: RefCell<Option<Rc<BuilderCache>>>,
    status: Status,
    /// Scan from game, shared with the watcher.
    scan: Scan,
    /// Hands preview picks to the watcher.
    picks: RefCell<Option<mpsc::Sender<Pick>>>,
    jobs: Arc<Mutex<Jobs>>,
    /// The store's file, for the watcher's own connection.
    path: Option<PathBuf>,
    /// Crops written out for the review screen to show.
    crops: PathBuf,
    /// The local species picture cache folder.
    icons: IconCache,
    /// The store on disk is from a newer Duelnote, so the app asks for an update.
    newer: Option<NewerData>,
    /// Devices seen lately; started with the watcher.
    seen: RefCell<Option<crate::devices::Seen>>,
    /// The phone screen viewer, while it's open.
    viewer: RefCell<Option<std::process::Child>>,
    /// The capture card's pictures for Duelnote's own viewer window.
    tap: duelnote_capture::PictureTap,
    /// Stop and start from the top bar, and a recording's progress.
    control: crate::live::Controls,
}

impl StoreBackend {
    pub fn new(store: Store, crops: PathBuf) -> Self {
        Self {
            store: RefCell::new(store),
            calc: RefCell::new(None),
            builder: RefCell::new(None),
            status: Status::default(),
            picks: RefCell::new(None),
            scan: Scan::default(),
            jobs: Arc::default(),
            path: None,
            crops,
            icons: IconCache::new(Paths::find(None).icon_dir),
            newer: None,
            seen: RefCell::new(None),
            viewer: RefCell::new(None),
            tap: Default::default(),
            control: Default::default(),
        }
    }

    /// The battle store in the user's data folder, or an in-memory one when
    /// that can't be opened, so the window still comes up.
    pub fn open_default() -> Self {
        // DUELNOTE_DB points at another store, for trying out stored battles.
        let path = std::env::var_os("DUELNOTE_DB")
            .map(PathBuf::from)
            .or_else(|| {
                let dir = dirs::data_dir()?.join("duelnote");
                fs::create_dir_all(&dir).ok()?;
                Some(dir.join("battles.db"))
            });
        let mut newer = None;
        let store = path.as_ref().and_then(|path| match Store::open(path) {
            Ok(mut store) => {
                if let Err(e) = store.mark_written_by(env!("CARGO_PKG_VERSION")) {
                    crate::diag::warn(&format!("couldn't record this version in the store: {e}"));
                }
                Some(store)
            }
            Err(StoreError::TooNew { schema, written_by }) => {
                crate::diag::warn(&format!(
                    "the store is from a newer Duelnote (schema {schema}, {}); asking for an update",
                    written_by.as_deref().unwrap_or("version not recorded")
                ));
                newer = Some(NewerData {
                    this_version: env!("CARGO_PKG_VERSION").into(),
                    written_by,
                    releases: format!("{}/releases/latest", env!("CARGO_PKG_REPOSITORY")),
                });
                None
            }
            Err(e) => {
                crate::diag::warn(&format!("couldn't open {}: {e}", path.display()));
                None
            }
        });
        let crops = dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("duelnote")
            .join("crops");
        let mut store = store.unwrap_or_else(|| Store::in_memory().expect("in-memory store"));
        let cutoff = now_ms() - CROP_DAYS * 24 * 60 * 60 * 1000;
        if let Err(e) = store.prune_crops(cutoff) {
            crate::diag::warn(&format!("couldn't delete old evidence crops: {e}"));
        }
        // Crops written out for showing are only a cache of what the store holds.
        let _ = fs::remove_dir_all(&crops);
        let mut backend = Self::new(store, crops);
        // A newer store is never touched again, not even by the watcher.
        backend.path = if newer.is_some() { None } else { path };
        backend.newer = newer;
        backend
    }

    fn crop_file(&self, id: i64, seq: usize) -> Option<PathBuf> {
        let path = self.crops.join(format!("{id}-{seq}.png"));
        if path.exists() {
            return Some(path);
        }
        let png = self.store.borrow().crop(id, seq).ok().flatten()?;
        fs::create_dir_all(&self.crops).ok()?;
        fs::write(&path, png).ok()?;
        Some(path)
    }
}

impl StoreBackend {
    /// The phones seen lately.
    fn phones(&self) -> Vec<crate::devices::Phone> {
        self.seen
            .borrow()
            .as_ref()
            .and_then(|s| s.phones.lock().ok().map(|p| p.clone()))
            .unwrap_or_default()
    }

    /// The devices the source can watch, the chosen one marked.
    fn device_rows(&self, store: &Store, source: SourceKind) -> Vec<DeviceRow> {
        let seen = self.seen.borrow();
        if let Some(s) = seen.as_ref()
            && let Ok(mut w) = s.cards_wanted.lock()
        {
            *w = source == SourceKind::Card;
        }
        let setting = |key| store.setting(key).ok().flatten();
        match source {
            SourceKind::Phone => {
                let phones = self.phones();
                let chosen = crate::devices::chosen_phone(
                    &phones,
                    setting(keys::DEVICE).as_deref(),
                    setting(keys::PHONE_ADDRESS).as_deref(),
                )
                .map(|p| p.serial.clone());
                phones
                    .iter()
                    .map(|p| p.row(chosen.as_deref() == Some(p.serial.as_str())))
                    .collect()
            }
            SourceKind::Card => {
                let cards = seen
                    .as_ref()
                    .and_then(|s| s.cards.lock().ok().map(|c| c.clone()))
                    .unwrap_or_default();
                let want = crate::devices::chosen_card(Some(store));
                let chosen = cards
                    .iter()
                    .find(|c| c.0 == want)
                    .or(cards.first())
                    .map(|c| c.0);
                cards
                    .into_iter()
                    .map(|(index, name)| DeviceRow {
                        id: format!("card:{index}"),
                        name,
                        detail: format!("Capture card, input {index}"),
                        link: Link::Card,
                        chosen: Some(index) == chosen,
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The calculator and sets from the cached packs, started once.
    fn calculator(&self) -> Option<Engine> {
        if let Some(loaded) = self.calc.borrow().as_ref() {
            return loaded.clone();
        }
        let packs = Packs::open(&pack_source(), &Paths::find(self.path.clone()).packs).ok();
        let loaded = packs.and_then(|p| {
            let sets = p.first(Kind::Sets).and_then(|s| p.read(s))?;
            let bundle = p.first(Kind::Calc).and_then(|s| p.read(s))?;
            let book = SetBook::from_published(&sets).ok()?;
            let calc = Calculator::start(bundle).ok()?;
            Some(Rc::new((calc, book)))
        });
        *self.calc.borrow_mut() = Some(loaded.clone());
        loaded
    }

    /// Loads the Visual Team Builder catalog and helper books once from cached packs.
    fn builder_cache(&self) -> Rc<BuilderCache> {
        if let Some(loaded) = self.builder.borrow().as_ref() {
            return loaded.clone();
        }
        let packs = Packs::open(&pack_source(), &Paths::find(self.path.clone()).packs).ok();
        let cache = match packs {
            Some(p) => build_cache(&p),
            None => BuilderCache::default(),
        };
        let rc = Rc::new(cache);
        if !rc.catalog.species.is_empty() {
            *self.builder.borrow_mut() = Some(rc.clone());
        }
        rc
    }

    fn validate_team_paste(&self, paste: &str) -> Result<Vec<TeamMember>, String> {
        validate_team_with_cache(paste, &self.builder_cache())
    }

    fn check_data(&self) {
        crate::diag::line("data: checking for new packs");
        let paths = Paths::find(self.path.clone());
        let smogon = flag(&self.store.borrow(), keys::SMOGON, true);
        let jobs = self.jobs.clone();
        if let Ok(mut j) = jobs.lock() {
            if j.data_busy {
                return;
            }
            j.data_busy = true;
            j.data_error = None;
        }
        thread::spawn(move || {
            let result = packs::update(&pack_source(), &paths.packs, &skip(smogon));
            crate::diag::line(&match &result {
                Ok(r) => format!("data: update done: {r:?}"),
                Err(e) => format!("problem: data update failed: {e}"),
            });
            if let Ok(mut j) = jobs.lock() {
                j.data_busy = false;
                j.data_error = result.err().map(|e| match e {
                    packs::PackError::Fetch { .. } => OFFLINE.to_string(),
                    e => format!("Couldn't update: {e}"),
                });
            }
        });
    }

    fn get_adb(&self) {
        crate::diag::line("adb: download asked for");
        let dir = Paths::find(self.path.clone()).adb_dir;
        let jobs = self.jobs.clone();
        if let Ok(mut j) = jobs.lock() {
            if j.adb_busy {
                return;
            }
            j.adb_busy = true;
            j.adb_error = None;
        }
        thread::spawn(move || {
            let result = duelnote_data::adb::download(&dir);
            crate::diag::line(&match &result {
                Ok(_) => "adb: downloaded".to_string(),
                Err(e) => format!("problem: adb download failed: {e}"),
            });
            if let Ok(mut j) = jobs.lock() {
                j.adb_busy = false;
                j.adb_error = result.err().map(|e| e.to_string());
            }
        });
    }

    fn download_pictures(&self) {
        crate::diag::line("pictures: download asked for");
        let dir = Paths::find(self.path.clone()).icon_dir;
        let jobs = self.jobs.clone();
        if let Ok(mut j) = jobs.lock() {
            if j.pictures.is_some() {
                return;
            }
            j.pictures = Some((0, 0));
            j.pictures_error = None;
        }
        thread::spawn(move || {
            let progress_jobs = jobs.clone();
            let result = IconCache::new(dir).download(&IconManifest::builtin(), |done, total| {
                if let Ok(mut j) = progress_jobs.lock() {
                    j.pictures = Some((done, total));
                }
            });
            crate::diag::line(&match &result {
                Ok(_) => "pictures: downloaded".to_string(),
                Err(e) => format!("problem: picture download failed: {e}"),
            });
            if let Ok(mut j) = jobs.lock() {
                j.pictures = None;
                j.pictures_error = result.err().map(|e| match e {
                    IconError::Download { .. } => OFFLINE.to_string(),
                    e => format!("Couldn't download: {e}"),
                });
            }
        });
    }
}

/// "2:31", or "1:02:31" past an hour.
fn clock(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn source_of(store: &Store) -> SourceKind {
    match store.setting(keys::SOURCE).ok().flatten().as_deref() {
        Some("card") => SourceKind::Card,
        Some("window") => SourceKind::Window,
        Some("recording") => SourceKind::Recording,
        _ => SourceKind::Phone,
    }
}

/// A failed fetch, said plainly; the details go to the diagnostic log.
const OFFLINE: &str = "Couldn't reach the data source. Check your internet connection.";

/// A setting change for the log, without paths or window titles, which can
/// carry the user's name.
fn setting_note(action: &SettingAction) -> String {
    match action {
        SettingAction::Recording(path) => format!(
            "recording chosen ({})",
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("no extension")
        ),
        SettingAction::Window(w) => format!("window chosen from {}", w.app),
        SettingAction::Device(id) if id.starts_with("card:") => format!("capture card {id} chosen"),
        SettingAction::Device(_) => "phone chosen".into(),
        other => format!("{other:?}"),
    }
}

fn now_ms() -> i64 {
    Timestamp::now().as_millisecond()
}

impl Backend for StoreBackend {
    fn log(&self, text: &str) {
        match text.strip_prefix("problem: ") {
            Some(problem) => crate::diag::warn(problem),
            None => crate::diag::line(text),
        }
    }

    fn viewer_state(&self) -> ViewerState {
        let store = self.store.borrow();
        let source = source_of(&store);
        let rows = self.device_rows(&store, source);
        let chosen = rows.iter().find(|r| r.chosen);
        match source {
            SourceKind::Window => {
                let stopped = self.control.stopped.load(Ordering::Relaxed);
                ViewerState {
                    link: Link::Window,
                    connected: !stopped,
                    name: Some(
                        store
                            .setting(keys::WINDOW_TITLE)
                            .ok()
                            .flatten()
                            .unwrap_or_else(|| "The window you shared".into()),
                    ),
                    detail: if stopped { "Stopped" } else { "A window" }.into(),
                    stoppable: true,
                    stopped,
                    ..Default::default()
                }
            }
            SourceKind::Recording => {
                let stopped = self.control.stopped.load(Ordering::Relaxed);
                let progress = self.control.progress.lock().ok().and_then(|p| *p);
                let name = store.setting(keys::RECORDING).ok().flatten().map(|p| {
                    PathBuf::from(&p)
                        .file_name()
                        .map_or(p.clone(), |n| n.to_string_lossy().into_owned())
                });
                let finished = progress.is_some_and(|p| p.finished);
                let detail = match (name.is_some(), stopped, progress) {
                    (false, _, _) => "No recording picked yet".to_string(),
                    (true, true, _) => "Stopped".into(),
                    (true, false, Some(p)) if p.finished => "Finished reading".into(),
                    (true, false, Some(p)) => match p.total {
                        Some(total) => format!("{} of {}", clock(p.done), clock(total)),
                        None => format!("{} read", clock(p.done)),
                    },
                    (true, false, None) => "Starting".into(),
                };
                ViewerState {
                    link: Link::Recording,
                    connected: name.is_some() && !stopped && !finished,
                    progress: progress.filter(|_| !stopped).and_then(|p| {
                        if p.finished {
                            return Some(1.);
                        }
                        p.total
                            .map(|t| (p.done.as_secs_f32() / t.as_secs_f32().max(0.001)).min(1.))
                    }),
                    name,
                    detail,
                    stoppable: true,
                    stopped,
                    finished,
                    ..Default::default()
                }
            }
            SourceKind::Phone | SourceKind::Card => match chosen {
                Some(row) => ViewerState {
                    link: row.link,
                    connected: true,
                    name: Some(row.name.clone()),
                    detail: row.detail.clone(),
                    quality: match row.link {
                        Link::Usb => Some(crate::devices::quality(&store, false)),
                        Link::Wireless => Some(crate::devices::quality(&store, true)),
                        _ => None,
                    },
                    can_view: true,
                    ..Default::default()
                },
                None => ViewerState {
                    link: if source == SourceKind::Card {
                        Link::Card
                    } else {
                        Link::None
                    },
                    connected: false,
                    detail: if source == SourceKind::Card {
                        "No capture card found".into()
                    } else {
                        "No phone connected".into()
                    },
                    ..Default::default()
                },
            },
        }
    }

    fn set_watching(&self, on: bool) {
        crate::diag::line(if on {
            "watching: started from the top bar"
        } else {
            "watching: stopped from the top bar"
        });
        self.control.stopped.store(!on, Ordering::Relaxed);
        if on {
            self.control.again.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn open_viewer(&self) -> Result<(), String> {
        let paths = Paths::find(self.path.clone());
        let store = self.store.borrow();
        let adb = paths.adb().ok_or("adb wasn't found: get it in Settings")?;
        let phones = self.phones();
        let setting = |key| store.setting(key).ok().flatten();
        let phone = crate::devices::chosen_phone(
            &phones,
            setting(keys::DEVICE).as_deref(),
            setting(keys::PHONE_ADDRESS).as_deref(),
        )
        .ok_or("No phone connected")?;
        let q = crate::devices::quality(&store, phone.wireless);
        crate::diag::line(&format!(
            "viewer: opening over {} at {}, {} fps, {} Mbps",
            if phone.wireless { "wireless" } else { "USB" },
            Quality::size_label(q.size),
            q.fps,
            q.mbps
        ));
        let result =
            crate::devices::open_viewer(&paths, &adb, phone, q, &mut self.viewer.borrow_mut());
        if let Err(e) = &result {
            crate::diag::warn(&format!("viewer: {e}"));
        }
        result
    }

    fn latest_picture(&self) -> Option<(u32, u32, std::sync::Arc<Vec<u8>>)> {
        self.tap.latest.lock().ok()?.clone()
    }

    fn want_pictures(&self, on: bool) {
        crate::diag::line(&format!(
            "viewer: capture card window {}",
            if on { "opened" } else { "closed" }
        ));
        self.tap
            .wanted
            .store(on, std::sync::atomic::Ordering::Relaxed);
        if !on && let Ok(mut l) = self.tap.latest.lock() {
            *l = None;
        }
    }

    fn newer_data(&self) -> Option<NewerData> {
        self.newer.clone()
    }

    fn watch(&self) -> Option<std::sync::mpsc::Receiver<LiveUpdate>> {
        if self.newer.is_some() {
            return None;
        }
        // DUELNOTE_WATCH=off opens the window without touching the phone.
        if std::env::var("DUELNOTE_WATCH").is_ok_and(|v| v == "off") {
            return None;
        }
        crate::diag::set(flag(&self.store.borrow(), keys::DIAGNOSTIC_LOG, true));
        // New data comes in the background; the watcher starts with what's cached.
        self.check_data();
        *self.seen.borrow_mut() = Some(crate::devices::Seen::start(Paths::find(self.path.clone())));
        let (picks, received) = mpsc::channel();
        *self.picks.borrow_mut() = Some(picks);
        Some(crate::live::start(
            Paths::find(self.path.clone()),
            self.status.clone(),
            received,
            self.scan.clone(),
            self.tap.clone(),
            self.control.clone(),
        ))
    }

    fn history(&self) -> Vec<HistoryEntry> {
        let store = self.store.borrow();
        let now = Timestamp::now();
        let tz = TimeZone::system();
        store
            .list()
            .unwrap_or_default()
            .iter()
            .filter_map(|b| {
                let events = store.events(b.id).ok()?;
                Some(history_entry(b, &events, now, &tz))
            })
            .collect()
    }

    fn review(&self, id: i64) -> Option<ReviewData> {
        crate::diag::line(&format!("review: opened battle {id}"));
        let (summary, events, can_undo, team) = {
            let store = self.store.borrow();
            let team_id = store
                .battle_teams()
                .ok()?
                .into_iter()
                .find(|l| l.battle_id == id)
                .and_then(|l| l.team_id);
            let team = team_id
                .and_then(|t| store.team(t).ok().flatten())
                .and_then(|t| parse_team(&t.paste).ok());
            (
                store.summary(id).ok()??,
                store.events(id).ok()?,
                !store.edits(id).ok()?.is_empty(),
                team,
            )
        };
        let (moments, better) = match (team, self.calculator()) {
            (Some(team), Some(c)) => (
                calc_moments(&events, &team, &c.1, &c.0),
                better_moves(&events, &team, &c.1, &c.0),
            ),
            _ => (Vec::new(), Vec::new()),
        };
        Some(review_data(
            &summary,
            &events,
            |seq| self.crop_file(id, seq),
            can_undo,
            &moments,
            &better,
        ))
    }

    fn teams(&self) -> TeamsData {
        let store = self.store.borrow();
        let now = Timestamp::now();
        let summaries = store.list().unwrap_or_default();
        let links = store.battle_teams().unwrap_or_default();
        let events: Vec<Vec<duelnote_battle::event::Event>> = summaries
            .iter()
            .map(|b| store.events(b.id).unwrap_or_default())
            .collect();
        let played: Vec<Played> = summaries
            .iter()
            .zip(&events)
            .filter_map(|(summary, events)| {
                let link = *links.iter().find(|l| l.battle_id == summary.id)?;
                Some(Played {
                    summary,
                    events,
                    link,
                })
            })
            .collect();
        teams_data(
            &store.teams().unwrap_or_default(),
            &played,
            &store.tags().unwrap_or_default(),
            &store.team_tag_ids().unwrap_or_default(),
            now,
            &TimeZone::system(),
        )
    }

    fn team_action(&self, action: TeamAction) -> Result<TeamsData, String> {
        crate::diag::line(&format!("teams: {}", crate::diag::kind(&action)));
        {
            let mut store = self.store.borrow_mut();
            let fail = |e: duelnote_battle::storage::StoreError| e.to_string();
            match action {
                TeamAction::Create {
                    name,
                    doubles,
                    paste,
                    tag_ids,
                } => {
                    let team = self.validate_team_paste(&paste)?;
                    let name = if name.trim().is_empty() {
                        default_name(&team)
                    } else {
                        name.trim().to_string()
                    };
                    let id = store
                        .save_team(&name, doubles, &write_team(&team), now_ms())
                        .map_err(fail)?;
                    if !tag_ids.is_empty() {
                        store.set_team_tags(id, &tag_ids).map_err(fail)?;
                    }
                }
                TeamAction::Update {
                    id,
                    name,
                    doubles,
                    paste,
                    tag_ids,
                } => {
                    let team = self.validate_team_paste(&paste)?;
                    let name = if name.trim().is_empty() {
                        default_name(&team)
                    } else {
                        name.trim().to_string()
                    };
                    store
                        .update_team(id, &name, doubles, &write_team(&team))
                        .map_err(fail)?;
                    store.set_team_tags(id, &tag_ids).map_err(fail)?;
                }
                TeamAction::Favourite { id, on } => {
                    store.set_favourite(id, on).map_err(fail)?;
                }
                TeamAction::Duplicate(id) => {
                    let t = store.team(id).map_err(fail)?.ok_or("That team is gone")?;
                    let new_id = store
                        .save_team(&format!("{} copy", t.name), t.doubles, &t.paste, now_ms())
                        .map_err(fail)?;
                    let copy_tags: Vec<i64> = store
                        .team_tag_ids()
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|(tid, tag)| (tid == id).then_some(tag))
                        .collect();
                    if !copy_tags.is_empty() {
                        let _ = store.set_team_tags(new_id, &copy_tags);
                    }
                }
                TeamAction::Delete(id) => {
                    store.delete_team(id).map_err(fail)?;
                }
                TeamAction::SaveUnsaved(battle) => {
                    let events = store.events(battle).map_err(fail)?;
                    let state = BattleState::from_events(&events);
                    let team = draft(&state.own);
                    if team.is_empty() {
                        return Err("Nothing of your team was seen in that battle".into());
                    }
                    let doubles = state.format == Some(Format::Doubles);
                    let id = store
                        .save_team(&default_name(&team), doubles, &write_team(&team), now_ms())
                        .map_err(fail)?;
                    store.set_battle_team(battle, Some(id)).map_err(fail)?;
                }
                TeamAction::Dismiss(battle) => {
                    store.dismiss_battle_team(battle).map_err(fail)?;
                }
                TeamAction::CreateTag { name, color } => {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err("Enter a tag name".into());
                    }
                    store
                        .create_tag(trimmed, &color)
                        .map_err(|_| format!("A tag named \"{trimmed}\" already exists"))?;
                }
                TeamAction::UpdateTag { id, name, color } => {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err("Enter a tag name".into());
                    }
                    store
                        .update_tag(id, trimmed, &color)
                        .map_err(|_| format!("A tag named \"{trimmed}\" already exists"))?;
                }
                TeamAction::DeleteTag(id) => {
                    store.delete_tag(id).map_err(fail)?;
                }
                TeamAction::SetTeamTags { id, tag_ids } => {
                    store.set_team_tags(id, &tag_ids).map_err(fail)?;
                }
            }
        }
        Ok(self.teams())
    }

    fn check_paste(&self, paste: &str) -> PasteCheck {
        self.validate_team_paste(paste).map(|team| members(&team))
    }

    fn settings(&self) -> SettingsData {
        let store = self.store.borrow();
        let paths = Paths::find(self.path.clone());
        let jobs = self.jobs.lock().map(|j| {
            (
                j.data_busy,
                j.data_error.clone(),
                j.pictures,
                j.pictures_error.clone(),
            )
        });
        let (data_busy, data_error, pictures, pictures_error) =
            jobs.unwrap_or((false, None, None, None));
        let source = source_of(&store);
        let recording = store.setting(keys::RECORDING).ok().flatten().map(|p| {
            PathBuf::from(&p)
                .file_name()
                .map_or(p.clone(), |n| n.to_string_lossy().into_owned())
        });
        let data_ready = Packs::open(&pack_source(), &paths.packs).is_ok();
        let (data_error_out, pictures_error_out) = (data_error.clone(), pictures_error.clone());
        let data_line = match (data_error, Packs::open(&pack_source(), &paths.packs)) {
            (Some(e), _) => e,
            (None, Ok(packs)) => {
                let size: u64 = packs.manifest.shards.iter().map(|s| s.size).sum();
                let built = packs.manifest.built_at.get(..10).unwrap_or("").to_string();
                let m = &packs.manifest;
                let usage = match (&m.usage_regulation, &m.regulation) {
                    (Some(old), Some(now)) => {
                        format!(". Usage is from {old} until {now}'s is published")
                    }
                    _ => String::new(),
                };
                format!("Built {built}, {:.1} MB{usage}", size as f64 / 1e6)
            }
            (None, Err(_)) => "Not downloaded yet".into(),
        };
        let manifest = IconManifest::builtin();
        let cache = IconCache::new(&paths.icon_dir).status(&manifest);
        let pictures_line = match (pictures, pictures_error) {
            (Some((done, total)), _) => format!("Downloading, {done} of {total}"),
            (None, Some(e)) => e,
            (None, None) if cache.complete() => {
                format!("{} pictures, on this computer only", cache.present)
            }
            (None, None) => format!(
                "{} of {} pictures; needed to recognise species. Saved on this computer only",
                cache.present, cache.total
            ),
        };
        let window = store
            .setting(keys::WINDOW_TITLE)
            .ok()
            .flatten()
            .map(|title| WindowChoice {
                app: store
                    .setting(keys::WINDOW_APP)
                    .ok()
                    .flatten()
                    .unwrap_or_default(),
                title,
            });
        let (adb_busy, adb_error) = self
            .jobs
            .lock()
            .map(|j| (j.adb_busy, j.adb_error.clone()))
            .unwrap_or((false, None));
        let adb = paths.adb().map(|p| {
            if p.starts_with(&paths.adb_dir) {
                format!(
                    "Duelnote's copy, platform-tools {}",
                    duelnote_data::adb::VERSION
                )
            } else {
                p.display().to_string()
            }
        });
        let adb_size = duelnote_data::adb::archive()
            .map(|a| format!("{} MB", (a.size as f64 / 1e6).round()))
            .unwrap_or_default();
        SettingsData {
            adb,
            adb_busy,
            adb_error,
            adb_size,
            adb_terms: duelnote_data::adb::TERMS.into(),
            setup_done: flag(&store, keys::SETUP_DONE, false),
            source,
            recording,
            window,
            chooses_window: duelnote_capture::CHOOSES_WINDOW,
            status: self.status.lock().ok().and_then(|s| s.clone()),
            data_line,
            data_busy,
            smogon: flag(&store, keys::SMOGON, true),
            sources_line: "Duelnote's own data source".into(),
            pictures_line,
            pictures_complete: cache.complete(),
            pictures_busy: pictures.is_some(),
            pictures_progress: pictures,
            pictures_present: cache.present,
            pictures_total: cache.total,
            pictures_left: cache.missing_bytes,
            data_ready,
            data_error: data_error_out,
            pictures_error: pictures_error_out,
            keep_crops: flag(&store, keys::KEEP_CROPS, true),
            crop_days: CROP_DAYS as u32,
            store_path: self
                .path
                .as_ref()
                .map_or("In memory only".into(), |p| p.display().to_string()),
            reduced_motion: flag(&store, keys::REDUCED_MOTION, false),
            diagnostic_log: flag(&store, keys::DIAGNOSTIC_LOG, true),
            log_folder: crate::diag::folder().display().to_string(),
            devices: self.device_rows(&store, source),
            viewer_usb: crate::devices::quality(&store, false),
            viewer_wireless: crate::devices::quality(&store, true),
        }
    }

    fn setting_action(&self, action: SettingAction) -> SettingsData {
        crate::diag::line(&format!("settings: {}", setting_note(&action)));
        let on = |b: bool| if b { "on" } else { "off" };
        let saved = {
            let mut store = self.store.borrow_mut();
            match &action {
                SettingAction::Source(kind) => store.set_setting(
                    keys::SOURCE,
                    match kind {
                        SourceKind::Phone => "phone",
                        SourceKind::Card => "card",
                        SourceKind::Window => "window",
                        SourceKind::Recording => "recording",
                    },
                ),
                SettingAction::Recording(path) => store
                    .set_setting(keys::RECORDING, &path.display().to_string())
                    .and_then(|_| store.set_setting(keys::SOURCE, "recording")),
                SettingAction::FinishSetup => store.set_setting(keys::SETUP_DONE, "on"),
                SettingAction::Window(w) => store
                    .set_setting(keys::WINDOW_APP, &w.app)
                    .and_then(|_| store.set_setting(keys::WINDOW_TITLE, &w.title))
                    .and_then(|_| store.set_setting(keys::SOURCE, "window")),
                SettingAction::Smogon(b) => store.set_setting(keys::SMOGON, on(*b)),
                SettingAction::KeepCrops(b) => store.set_setting(keys::KEEP_CROPS, on(*b)),
                SettingAction::ReducedMotion(b) => store.set_setting(keys::REDUCED_MOTION, on(*b)),
                SettingAction::DiagnosticLog(b) => {
                    crate::diag::set(*b);
                    store.set_setting(keys::DIAGNOSTIC_LOG, on(*b))
                }
                SettingAction::Device(id) => store.set_setting(keys::DEVICE, id),
                SettingAction::Viewer { wireless, quality } => store.set_setting(
                    if *wireless {
                        keys::VIEWER_WIRELESS
                    } else {
                        keys::VIEWER_USB
                    },
                    &crate::devices::quality_value(*quality),
                ),
                SettingAction::ResetViewer => store
                    .set_setting(
                        keys::VIEWER_USB,
                        &crate::devices::quality_value(Quality::USB),
                    )
                    .and_then(|_| {
                        store.set_setting(
                            keys::VIEWER_WIRELESS,
                            &crate::devices::quality_value(Quality::WIRELESS),
                        )
                    }),
                SettingAction::CheckData
                | SettingAction::DownloadPictures
                | SettingAction::GetAdb => Ok(()),
            }
        };
        if let Err(e) = saved {
            crate::diag::warn(&format!("couldn't save the setting: {e}"));
        }
        // A new source or file starts being read straight away.
        if matches!(
            action,
            SettingAction::Source(_) | SettingAction::Recording(_) | SettingAction::Window(_)
        ) {
            self.control
                .stopped
                .store(false, std::sync::atomic::Ordering::Relaxed);
        }
        match action {
            SettingAction::CheckData => self.check_data(),
            SettingAction::DownloadPictures => self.download_pictures(),
            SettingAction::GetAdb => self.get_adb(),
            _ => {}
        }
        self.settings()
    }

    fn scan(&self, on: bool) -> ScanData {
        crate::diag::line(&format!(
            "team scan: {}",
            if on { "started" } else { "stopped" }
        ));
        let Ok(mut s) = self.scan.lock() else {
            return ScanData::default();
        };
        if on && !s.active {
            *s = crate::scan::ScanState::default();
        }
        s.active = on;
        s.data()
    }

    fn scan_state(&self) -> ScanData {
        self.scan.lock().map(|s| s.data()).unwrap_or_default()
    }

    fn scan_remove(&self, species: &str) -> ScanData {
        let Ok(mut s) = self.scan.lock() else {
            return ScanData::default();
        };
        s.remove(species);
        s.data()
    }

    fn scan_clear(&self) -> ScanData {
        let Ok(mut s) = self.scan.lock() else {
            return ScanData::default();
        };
        s.clear();
        s.data()
    }

    fn practice(&self, id: i64) -> Option<PracticeData> {
        crate::diag::line(&format!("practice: opened battle {id}"));
        let (summary, events, team) = {
            let store = self.store.borrow();
            let team_id = store
                .battle_teams()
                .ok()?
                .into_iter()
                .find(|l| l.battle_id == id)
                .and_then(|l| l.team_id)?;
            let team = parse_team(&store.team(team_id).ok()??.paste).ok()?;
            (store.summary(id).ok()??, store.events(id).ok()?, team)
        };
        let c = self.calculator()?;
        Some(PracticeData {
            id,
            opponent: summary.opponent.clone().unwrap_or_default(),
            doubles: summary.format == Some(Format::Doubles),
            turns: crate::bridge::practice_turns(&events, &team, &c.1, &c.0),
        })
    }

    fn stats(&self, filter: &StatsFilter) -> StatsData {
        let store = self.store.borrow();
        let summaries = store.list().unwrap_or_default();
        let events: Vec<Vec<duelnote_battle::event::Event>> = summaries
            .iter()
            .map(|s| store.events(s.id).unwrap_or_default())
            .collect();
        let teams = store.teams().unwrap_or_default();
        let links = store.battle_teams().unwrap_or_default();
        let team_of = |id: i64| {
            links
                .iter()
                .find(|l| l.battle_id == id)
                .and_then(|l| l.team_id)
                .and_then(|t| teams.iter().find(|x| x.id == t))
                .map(|t| t.name.as_str())
        };
        let played: Vec<crate::stats::Played> = summaries
            .iter()
            .zip(&events)
            .map(|(summary, events)| crate::stats::Played {
                summary,
                events,
                team: team_of(summary.id),
            })
            .collect();
        let regulation = Packs::open(&pack_source(), &Paths::find(self.path.clone()).packs)
            .ok()
            .and_then(|p| p.manifest.regulation);
        crate::stats::stats(&played, filter, regulation.as_deref())
    }

    fn windows(&self) -> Vec<WindowChoice> {
        duelnote_capture::list_windows()
            .into_iter()
            .filter(|w| !w.title.is_empty())
            .map(|w| WindowChoice {
                app: w.app,
                title: w.title,
            })
            .collect()
    }

    fn preview_pick(&self, slot: usize, species: &str) {
        crate::diag::line(&format!("preview: slot {} picked as {species}", slot + 1));
        if let Some(tx) = self.picks.borrow().as_ref() {
            let _ = tx.send(crate::live::Pick::Preview(slot, species.to_string()));
        }
    }

    fn pick_team(&self, id: i64) {
        crate::diag::line(&format!("preview: user picked saved team {id}"));
        if let Some(tx) = self.picks.borrow().as_ref() {
            let _ = tx.send(crate::live::Pick::Team(id));
        }
    }

    fn species_list(&self) -> Vec<(String, String)> {
        let Ok(packs) = Packs::open(&pack_source(), &Paths::find(self.path.clone()).packs) else {
            return Vec::new();
        };
        let Some(book) = packs
            .first(Kind::Sets)
            .and_then(|s| packs.read(s))
            .and_then(|sets| SetBook::from_published(&sets).ok())
        else {
            return Vec::new();
        };
        let usage: Vec<duelnote_infer::usage::UsageBook> = ["singles", "doubles"]
            .iter()
            .filter_map(|f| packs.usage(f, 1500).and_then(|s| packs.read(s)))
            .filter_map(|t| duelnote_infer::usage::UsageBook::from_json(&t).ok())
            .collect();
        let used = |name: &str| {
            usage
                .iter()
                .filter_map(|u| u.usage(name))
                .fold(0., f64::max)
        };
        let mut all = book.species();
        all.sort();
        all.sort_by(|a, b| used(b).total_cmp(&used(a)));
        all.into_iter().map(|n| (n.clone(), n)).collect()
    }

    fn name_battler(&self, theirs: bool, shown: &str, species: &str) {
        let _ = shown;
        let side = if theirs { "their" } else { "your" };
        crate::diag::line(&format!("battle: {side} <nickname> named as {species}"));
        if let Some(tx) = self.picks.borrow().as_ref() {
            let _ = tx.send(crate::live::Pick::Battler {
                theirs,
                shown: shown.to_string(),
                species: species.to_string(),
            });
        }
    }

    fn waiting(&self) -> WaitingData {
        let settings = self.settings();
        let store = self.store.borrow();
        let latest = store.list().ok().and_then(|l| l.into_iter().next());
        let last_id = latest.as_ref().map(|b| b.id);
        let last = latest.map(|b| {
            let against = b
                .opponent
                .as_deref()
                .map(|o| format!(" {o}"))
                .unwrap_or_default();
            match b.outcome {
                Some(Outcome::Won) => format!("Last: won against{against}"),
                Some(Outcome::Lost) => format!("Last: lost to{against}"),
                _ => format!("Last: unfinished, against{against}"),
            }
        });
        WaitingData {
            adb_missing: settings.source == SourceKind::Phone && settings.adb.is_none(),
            source: settings.source,
            last,
            last_id,
            has_team: store.teams().is_ok_and(|t| !t.is_empty()),
        }
    }

    fn probe(&self, kind: SourceKind) -> (bool, String) {
        match kind {
            SourceKind::Phone => {
                let Some(adb) = Paths::find(self.path.clone()).adb() else {
                    return (false, "adb isn't on this computer yet".into());
                };
                let mut cmd = std::process::Command::new(adb);
                duelnote_capture::quiet(&mut cmd);
                let Ok(out) = cmd.arg("devices").output() else {
                    return (false, "adb wouldn't start".into());
                };
                let found = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .skip(1)
                    .find(|l| l.ends_with("\tdevice"))
                    .map(|l| l.split('\t').next().unwrap_or("").to_string());
                match found {
                    Some(serial) if serial.contains(':') => {
                        (true, "Phone found over wireless adb".into())
                    }
                    Some(_) => (true, "Phone found over USB".into()),
                    None => (
                        false,
                        "No phone found: turn on USB or wireless debugging".into(),
                    ),
                }
            }
            SourceKind::Card => match duelnote_capture::list_cards() {
                Ok(cards) if !cards.is_empty() => {
                    (true, format!("{} capture card found", cards.len()))
                }
                _ => (false, "No capture card found".into()),
            },
            SourceKind::Window if duelnote_capture::CHOOSES_WINDOW => {
                match self.settings().window {
                    Some(w) => (true, w.title),
                    None => (false, "Choose the window below".into()),
                }
            }
            SourceKind::Window => (true, "You pick the window when watching starts".into()),
            SourceKind::Recording => match self.settings().recording {
                Some(name) => (true, name),
                None => (false, "Pick a recording to read".into()),
            },
        }
    }

    fn apply(&self, id: i64, action: ReviewAction) -> Option<ReviewData> {
        crate::diag::line(&format!(
            "review: battle {id}, {}",
            crate::diag::kind(&action)
        ));
        {
            let mut store = self.store.borrow_mut();
            let events = store.events(id).ok()?;
            let edit = match action {
                ReviewAction::Keep { index } => {
                    let mut event = events.get(index)?.clone();
                    event.confidence = duelnote_battle::replay::CONFIRMED;
                    Some(Edit::Replace { at: index, event })
                }
                ReviewAction::Remove { index } => Some(Edit::Remove { at: index }),
                ReviewAction::Replace { index, text } => {
                    let mut event = events.get(index)?.clone();
                    if let Some(read) = &event.raw
                        && let Err(e) = store.learn_fix(read, &text, now_ms())
                    {
                        crate::diag::warn(&format!("couldn't remember the fix: {e}"));
                    }
                    event.kind = EventKind::Message(parse(&text));
                    event.raw = Some(text);
                    event.confidence = duelnote_battle::replay::CONFIRMED;
                    Some(Edit::Replace { at: index, event })
                }
                ReviewAction::Undo => None,
            };
            let done = match edit {
                Some(edit) => store.edit(id, &edit, now_ms()),
                None => store.undo(id).map(|_| ()),
            };
            if let Err(e) = done {
                crate::diag::warn(&format!("couldn't save the fix: {e}"));
            }
        }
        self.review(id)
    }

    fn species_picture(&self, species: &str) -> Option<PathBuf> {
        self.icons.path(species)
    }

    fn builder_catalog(&self) -> Rc<BuilderCatalog> {
        self.builder_cache().catalog.clone()
    }

    fn species_extras(&self, species: &str, doubles: bool) -> SpeciesBuilderExtras {
        let cache = self.builder_cache();
        let learnset = cache.learnsets.moves_of(species);
        let usage = if doubles {
            &cache.usage_doubles
        } else {
            &cache.usage_singles
        };
        let popular_moves = usage
            .popular_moves(species, 20)
            .into_iter()
            .map(|(m, s)| (dex_id(&m), s))
            .collect();
        let popular_items = usage
            .popular_items(species, 12)
            .into_iter()
            .map(|(i, s)| (dex_id(&i), s))
            .collect();
        let popular_spreads = usage
            .popular_spreads(species, 8)
            .into_iter()
            .filter_map(|(raw, share)| parse_usage_spread(&raw, share))
            .collect();
        let mut sample_sets: Vec<SampleSetInfo> = cache
            .sets
            .candidates(species)
            .iter()
            .map(|c| {
                let (format_tag, set_doubles) = match c.format {
                    Some(Format::Doubles) => ("VGC".to_string(), Some(true)),
                    Some(Format::Singles) => ("BSS".to_string(), Some(false)),
                    None => {
                        let tag = c
                            .label
                            .split_whitespace()
                            .next()
                            .unwrap_or("Smogon")
                            .to_string();
                        (tag, None)
                    }
                };
                let mega_badge = c
                    .item
                    .as_deref()
                    .and_then(|it| cache.catalog.mega_form_for_item(species, it))
                    .map(|f| {
                        let suffix = f.name.strip_prefix(species).unwrap_or(&f.name);
                        suffix.trim_start_matches('-').replace('-', " ")
                    });
                SampleSetInfo {
                    label: c.label.clone(),
                    format_tag,
                    doubles: set_doubles,
                    ability: c.ability.clone(),
                    item: c.item.clone(),
                    nature: c.nature.clone(),
                    sps: c.sps,
                    moves: c.moves.clone(),
                    mega_badge,
                }
            })
            .collect();
        // Order Smogon sets consistently: VGC first, then BSS, then other tiers.
        let _ = doubles;
        sample_sets.sort_by_key(|s| match s.doubles {
            Some(true) => 0u8,
            Some(false) => 1u8,
            None => 2u8,
        });
        SpeciesBuilderExtras {
            learnset,
            popular_moves,
            popular_items,
            popular_spreads,
            sample_sets,
        }
    }

    fn parse_builder_team(&self, paste: &str) -> Result<Vec<BuilderMember>, String> {
        let team = parse_team(paste).map_err(|e| e.to_string())?;
        Ok(team
            .into_iter()
            .map(|m| BuilderMember {
                species: m.species,
                nickname: m.nickname,
                gender: m.gender.map(|g| g == Gender::Male),
                item: m.item,
                ability: m.ability,
                nature: m.nature,
                sps: m.sps,
                moves: m.moves,
            })
            .collect())
    }

    fn format_builder_team(&self, members: &[BuilderMember]) -> String {
        let team: Vec<TeamMember> = members
            .iter()
            .map(|m| TeamMember {
                species: m.species.clone(),
                nickname: m.nickname.clone().filter(|s| !s.trim().is_empty()),
                gender: m
                    .gender
                    .map(|male| if male { Gender::Male } else { Gender::Female }),
                item: m.item.clone().filter(|s| !s.trim().is_empty()),
                ability: m.ability.clone().filter(|s| !s.trim().is_empty()),
                nature: m.nature.clone().filter(|s| !s.trim().is_empty()),
                sps: m.sps,
                moves: m
                    .moves
                    .iter()
                    .filter(|mv| !mv.trim().is_empty())
                    .cloned()
                    .collect(),
            })
            .collect();
        write_team(&team)
    }
}

fn team_member_to_builder(m: TeamMember) -> BuilderMember {
    BuilderMember {
        species: m.species,
        nickname: m.nickname,
        gender: m.gender.map(|g| g == Gender::Male),
        item: m.item,
        ability: m.ability,
        nature: m.nature,
        sps: m.sps,
        moves: m.moves,
    }
}

fn builder_to_team_member(m: BuilderMember) -> TeamMember {
    TeamMember {
        species: m.species,
        nickname: m.nickname.filter(|s| !s.trim().is_empty()),
        gender: m
            .gender
            .map(|male| if male { Gender::Male } else { Gender::Female }),
        item: m.item.filter(|s| !s.trim().is_empty()),
        ability: m.ability.filter(|s| !s.trim().is_empty()),
        nature: m.nature.filter(|s| !s.trim().is_empty()),
        sps: m.sps,
        moves: m
            .moves
            .into_iter()
            .filter(|mv| !mv.trim().is_empty())
            .collect(),
    }
}

fn validate_team_with_cache(paste: &str, cache: &BuilderCache) -> Result<Vec<TeamMember>, String> {
    let parsed = parse_team(paste).map_err(|e| e.to_string())?;
    if cache.catalog.species.is_empty() {
        return Ok(parsed);
    }
    let mut validated = Vec::with_capacity(parsed.len());
    for raw in parsed {
        let canonical_sp = cache
            .catalog
            .base_species(&raw.species)
            .map(|b| b.name.as_str())
            .unwrap_or(raw.species.as_str());
        let learnset = cache.learnsets.moves_of(canonical_sp);
        let checked = duelnote_ui::model::validate_builder_member(
            team_member_to_builder(raw),
            &cache.catalog,
            &learnset,
        )?;
        validated.push(builder_to_team_member(checked));
    }
    Ok(validated)
}

fn parse_usage_spread(raw: &str, share: f64) -> Option<PopularSpreadInfo> {
    let (nature, nums) = raw.split_once(':')?;
    let parts: Vec<u16> = nums.split('/').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 6 {
        return None;
    }
    let mut sps = [0u16; 6];
    let is_ev = parts.iter().any(|&v| v > 32) || parts.iter().sum::<u16>() > 66;
    for (i, &v) in parts.iter().enumerate() {
        sps[i] = if is_ev {
            if v == 0 { 0 } else { ((v + 4) / 8).min(32) }
        } else {
            v.min(32)
        };
    }
    if sps.iter().sum::<u16>() > 66 {
        return None;
    }
    Some(PopularSpreadInfo {
        nature: nature.trim().to_string(),
        sps,
        share,
    })
}

fn build_cache(packs: &Packs) -> BuilderCache {
    let learnsets = packs
        .first(Kind::Learnsets)
        .and_then(|s| packs.read(s))
        .and_then(|t| Learnsets::from_json(&t).ok())
        .unwrap_or_default();
    let sets = packs
        .first(Kind::Sets)
        .and_then(|s| packs.read(s))
        .and_then(|t| SetBook::from_published(&t).ok())
        .unwrap_or_default();
    let usage_singles = packs
        .usage("singles", 1500)
        .and_then(|s| packs.read(s))
        .and_then(|t| UsageBook::from_json(&t).ok())
        .unwrap_or_default();
    let usage_doubles = packs
        .usage("doubles", 1500)
        .and_then(|s| packs.read(s))
        .and_then(|t| UsageBook::from_json(&t).ok())
        .unwrap_or_default();
    let dex = packs
        .first(Kind::Dex)
        .and_then(|s| packs.read(s))
        .and_then(|t| Dex::from_json(&t).ok());
    let catalog = match dex {
        Some(dex) => build_catalog(&dex, &usage_singles, &usage_doubles),
        None => BuilderCatalog::default(),
    };
    BuilderCache {
        catalog: Rc::new(catalog),
        learnsets,
        sets,
        usage_singles,
        usage_doubles,
    }
}

fn build_catalog(dex: &Dex, singles: &UsageBook, doubles: &UsageBook) -> BuilderCatalog {
    let used = |name: &str| {
        singles
            .usage(name)
            .unwrap_or(0.)
            .max(doubles.usage(name).unwrap_or(0.))
    };
    let mut species: Vec<DexSpeciesInfo> = dex
        .species
        .iter()
        .map(|(id, s)| {
            let forms = dex.battle_forms(&s.name);
            let battle_forms: Vec<String> = forms.iter().map(|f| f.name.clone()).collect();
            let mega_count = forms.iter().filter(|f| f.required_item.is_some()).count();
            DexSpeciesInfo {
                id: id.clone(),
                name: s.name.clone(),
                num: s.num,
                types: s.types.clone(),
                base_stats: s.base_stats.as_array(),
                abilities: s.ordered_abilities(),
                battle_forms,
                required_item: s.required_item.clone(),
                battle_only: s.battle_only,
                mega_count,
            }
        })
        .collect();
    species.sort_by(|a, b| {
        used(&b.name)
            .total_cmp(&used(&a.name))
            .then_with(|| a.name.cmp(&b.name))
    });
    let species_by_id = species
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.clone(), i))
        .collect();

    let mut moves: Vec<DexMoveInfo> = dex
        .moves
        .iter()
        .map(|(id, m)| DexMoveInfo {
            id: id.clone(),
            name: m.name.clone(),
            move_type: m.move_type.clone(),
            category: m.category.clone(),
            base_power: m.base_power,
            accuracy: m.accuracy,
            pp: m.pp,
            short_desc: m.short_desc.clone(),
        })
        .collect();
    moves.sort_by(|a, b| a.name.cmp(&b.name));
    let moves_by_id = moves
        .iter()
        .enumerate()
        .map(|(i, m)| (m.id.clone(), i))
        .collect();

    let mut items: Vec<DexItemInfo> = dex
        .items
        .iter()
        .map(|(id, it)| DexItemInfo {
            id: id.clone(),
            name: it.name.clone(),
            short_desc: it.short_desc.clone(),
            mega_for: it
                .mega_stone
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        })
        .collect();
    items.sort_by(|a, b| a.name.cmp(&b.name));
    let items_by_id = items
        .iter()
        .enumerate()
        .map(|(i, it)| (it.id.clone(), i))
        .collect();

    let abilities = dex
        .abilities
        .iter()
        .map(|(id, a)| {
            (
                id.clone(),
                DexAbilityInfo {
                    id: id.clone(),
                    name: a.name.clone(),
                    short_desc: a.short_desc.clone(),
                },
            )
        })
        .collect();

    let types = dex.typechart.types.clone();
    let matrix: Vec<Vec<f32>> = types
        .iter()
        .map(|atk| {
            types
                .iter()
                .map(|def| dex.typechart.effectiveness(atk, def))
                .collect()
        })
        .collect();
    let typechart = TypeChartData { types, matrix };

    BuilderCatalog {
        species,
        species_by_id,
        moves,
        moves_by_id,
        items,
        items_by_id,
        abilities,
        typechart,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duelnote_battle::event::Event;

    fn ev(turn: u16, text: &str, confidence: f32) -> Event {
        Event {
            turn,
            time_ms: 0,
            side: None,
            kind: EventKind::Message(parse(text)),
            raw: Some(text.into()),
            confidence,
            hp_before: None,
            hp_after: None,
        }
    }

    #[test]
    fn settings_are_kept() {
        let backend = StoreBackend::new(
            Store::in_memory().unwrap(),
            std::env::temp_dir().join("duelnote-test-crops"),
        );
        let first = backend.settings();
        assert!(first.keep_crops && first.smogon && !first.reduced_motion);
        assert_eq!(first.source, SourceKind::Phone);
        backend.setting_action(SettingAction::KeepCrops(false));
        backend.setting_action(SettingAction::ReducedMotion(true));
        let after = backend.setting_action(SettingAction::Source(SourceKind::Window));
        assert!(!after.keep_crops && after.reduced_motion);
        assert_eq!(after.source, SourceKind::Window);
    }

    #[test]
    fn fixes_are_stored_and_undone() {
        let mut store = Store::in_memory().unwrap();
        let id = store
            .save(
                0,
                "test",
                &[
                    ev(0, "Go! Latias!", 1.),
                    ev(1, "Latias used Psychic!", 0.4),
                    ev(1, "Latias used Psychic!", 0.4),
                ],
            )
            .unwrap();
        let backend = StoreBackend::new(store, std::env::temp_dir().join("duelnote-test-crops"));
        let checks = |d: &ReviewData| {
            d.turns
                .iter()
                .flat_map(|t| &t.lines)
                .filter(|l| l.check)
                .count()
        };
        assert_eq!(checks(&backend.review(id).unwrap()), 2);

        let data = backend
            .apply(
                id,
                ReviewAction::Replace {
                    index: 1,
                    text: "Latias used Draco Meteor!".into(),
                },
            )
            .unwrap();
        assert_eq!(checks(&data), 1);
        assert!(data.can_undo);
        let data = backend
            .apply(id, ReviewAction::Remove { index: 2 })
            .unwrap();
        assert_eq!(checks(&data), 0);
        let lines: Vec<_> = data
            .turns
            .iter()
            .flat_map(|t| &t.lines)
            .map(|l| l.text.clone())
            .collect();
        assert_eq!(lines, ["Go! Latias!", "Latias used Draco Meteor!"]);

        backend.apply(id, ReviewAction::Undo).unwrap();
        let data = backend.apply(id, ReviewAction::Undo).unwrap();
        assert_eq!(checks(&data), 2);
        assert!(!data.can_undo);
        assert_eq!(backend.history()[0].to_check, 2);
        // A changed move is not a misread name: nothing is learned from it.
        assert!(backend.store.borrow().word_fixes().unwrap().is_empty());

        // Keeping an Unknown reading must clear it from `checks`, and Undo restores it.
        let mut store2 = Store::in_memory().unwrap();
        let id2 = store2
            .save(
                2,
                "phone",
                &[
                    ev(0, "Go! Latias!", 1.),
                    ev(1, "Some completely unrecognized battle line!", 1.),
                ],
            )
            .unwrap();
        let backend2 = StoreBackend::new(store2, std::env::temp_dir().join("duelnote-test-crops"));
        assert_eq!(checks(&backend2.review(id2).unwrap()), 1);
        let kept = backend2
            .apply(id2, ReviewAction::Keep { index: 1 })
            .unwrap();
        assert_eq!(checks(&kept), 0);
        assert_eq!(backend2.history()[0].to_check, 0);
        let undone = backend2.apply(id2, ReviewAction::Undo).unwrap();
        assert_eq!(checks(&undone), 1);
    }

    #[test]
    fn full_team_paste_validates_against_champions_catalog() {
        let mut catalog = BuilderCatalog {
            species: vec![
                DexSpeciesInfo {
                    id: "garchomp".into(),
                    name: "Garchomp".into(),
                    num: 445,
                    types: vec!["Dragon".into(), "Ground".into()],
                    base_stats: [108, 130, 95, 80, 85, 102],
                    abilities: vec![("Sand Veil".into(), false), ("Rough Skin".into(), true)],
                    battle_forms: vec!["Garchomp-Mega-Z".into()],
                    required_item: None,
                    battle_only: false,
                    mega_count: 1,
                },
                DexSpeciesInfo {
                    id: "garchompmegaz".into(),
                    name: "Garchomp-Mega-Z".into(),
                    num: 445,
                    types: vec!["Dragon".into()],
                    base_stats: [108, 130, 85, 141, 85, 151],
                    abilities: vec![("Levitate".into(), false)],
                    battle_forms: Vec::new(),
                    required_item: Some("Garchompite Z".into()),
                    battle_only: true,
                    mega_count: 0,
                },
            ],
            moves: vec![
                DexMoveInfo {
                    id: "earthquake".into(),
                    name: "Earthquake".into(),
                    move_type: "Ground".into(),
                    category: "Physical".into(),
                    base_power: 100,
                    accuracy: Some(100),
                    pp: Some(10),
                    short_desc: String::new(),
                },
                DexMoveInfo {
                    id: "spore".into(),
                    name: "Spore".into(),
                    move_type: "Grass".into(),
                    category: "Status".into(),
                    base_power: 0,
                    accuracy: Some(100),
                    pp: Some(15),
                    short_desc: String::new(),
                },
            ],
            items: vec![DexItemInfo {
                id: "garchompitez".into(),
                name: "Garchompite Z".into(),
                short_desc: String::new(),
                mega_for: vec![("Garchomp".into(), "Garchomp-Mega-Z".into())],
            }],
            ..BuilderCatalog::default()
        };
        for (i, s) in catalog.species.iter().enumerate() {
            catalog.species_by_id.insert(s.id.clone(), i);
        }
        for (i, m) in catalog.moves.iter().enumerate() {
            catalog.moves_by_id.insert(m.id.clone(), i);
        }
        for (i, it) in catalog.items.iter().enumerate() {
            catalog.items_by_id.insert(it.id.clone(), i);
        }
        let learnsets = Learnsets::from_json(r#"{"garchomp": ["earthquake"]}"#).unwrap();
        let cache = BuilderCache {
            catalog: Rc::new(catalog),
            learnsets,
            ..BuilderCache::default()
        };

        let valid = "garchomp @ garchompite z\nAbility: rough skin\nSPs: 2 HP / 32 Atk / 32 Spe\njolly Nature\n- earthquake\n";
        let team = validate_team_with_cache(valid, &cache).unwrap();
        assert_eq!(team[0].species, "Garchomp");
        assert_eq!(team[0].item.as_deref(), Some("Garchompite Z"));
        assert_eq!(team[0].ability.as_deref(), Some("Rough Skin"));
        assert_eq!(team[0].nature.as_deref(), Some("Jolly"));
        assert_eq!(team[0].moves, ["Earthquake"]);

        // Rejects non-Champions item
        let bad_item = "Garchomp @ Loaded Dice\n- Earthquake\n";
        assert!(validate_team_with_cache(bad_item, &cache).is_err());

        // Rejects illegal learnset move
        let bad_move = "Garchomp @ Garchompite Z\n- Spore\n";
        assert!(validate_team_with_cache(bad_move, &cache).is_err());

        // Rejects unknown species
        let bad_species = "Zacian\n- Earthquake\n";
        assert!(validate_team_with_cache(bad_species, &cache).is_err());
    }
}
