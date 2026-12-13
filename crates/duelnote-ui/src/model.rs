//! Plain data the core hands to the screens. The UI never calls the core;
//! the app fills these in and passes them over.

/// One of your moves into one target.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetData {
    pub target: String,
    /// Damage as fractions of the target's maximum health.
    pub low: f32,
    pub high: f32,
    /// The target's current health, 0 to 1.
    pub health: Option<f32>,
    pub knocks_out: bool,
    /// Secondary damage range if this un-Mega'd target Mega Evolves.
    pub if_mega: Option<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OptionData {
    pub name: String,
    pub targets: Vec<TargetData>,
    pub verdict: String,
    pub idle: bool,
    pub best: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThreatData {
    pub name: String,
    pub attacker: String,
    pub seen: bool,
    /// How likely they have it, 0 to 1.
    pub chance: f64,
    /// Into your battler, as fractions of its maximum health.
    pub low: f32,
    pub high: f32,
}

/// The live calc panel: your options and what to watch for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LivePanel {
    /// Whose options these are.
    pub name: String,
    pub options: Vec<OptionData>,
    pub threats: Vec<ThreatData>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BattleResult {
    Won,
    Lost,
    Unfinished,
}

/// One past battle in the history list. The export texts come ready-made,
/// so copying them needs nothing from the core.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub id: i64,
    pub result: BattleResult,
    pub doubles: bool,
    pub turns: u16,
    /// Time of day, such as "21:42".
    pub time: String,
    /// The day pill it sits under, such as "Today".
    pub day: String,
    /// Whole days ago, for the time filter.
    pub age_days: u32,
    pub yours: Vec<String>,
    pub opponent: String,
    pub theirs: Vec<String>,
    /// A short note on their side, such as "Ran out of time".
    pub note: Option<String>,
    /// Readings still marked to check.
    pub to_check: u32,
    pub showdown_log: String,
    pub summary: String,
    /// A page that plays the battle in Showdown's replay viewer.
    pub html_replay: String,
    /// What to call the saved page, such as "duelnote-2026-12-10-rin.html".
    pub file_name: String,
}

/// Who a review line is about: you, them, or neither (the field, the game).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineSide {
    You,
    Them,
    Neither,
}

/// One line of a review's log.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewLine {
    /// Where the event sits in the battle's log, for edits.
    pub index: usize,
    pub side: LineSide,
    /// The battler acting on this line, for its picture on the spine.
    pub actor: Option<String>,
    pub text: String,
    /// Read with low confidence: shown in the check colour, with a correction.
    pub check: bool,
    /// The crop of the screen it was read from, when one was kept.
    pub crop: Option<std::path::PathBuf>,
}

/// One battler's health in a snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotRow {
    pub name: String,
    pub fraction: f32,
    /// What to print: "171" for exact health, "64%" for theirs.
    pub label: String,
    pub fainted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReviewTurn {
    pub turn: u16,
    pub lines: Vec<ReviewLine>,
    pub yours: Vec<SnapshotRow>,
    pub theirs: Vec<SnapshotRow>,
    /// The calc for the move you used this turn, when your team is known.
    pub calc: Option<CalcMoment>,
    /// A move that would have done better, when there was one.
    pub better: Option<BetterMove>,
}

/// What the calc said about a move you used, next to what happened.
#[derive(Clone, Debug, PartialEq)]
pub struct CalcMoment {
    /// "Kowtow Cleave into Armarouge".
    pub what: String,
    /// Damage as fractions of the target's maximum health.
    pub low: f32,
    pub high: f32,
    /// "Knocked it out, as expected 94% of the time".
    pub verdict: String,
    pub knocked_out: bool,
}

/// A stored battle, ready to step through.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewData {
    pub id: i64,
    pub result: BattleResult,
    pub doubles: bool,
    pub opponent: String,
    /// Each team's total health after each turn, 0 to 1.
    pub your_curve: Vec<f32>,
    pub their_curve: Vec<f32>,
    pub turns: Vec<ReviewTurn>,
    /// Edits can be undone.
    pub can_undo: bool,
}

/// A fix from the review screen, for the owner of the store to apply.
#[derive(Clone, Debug, PartialEq)]
pub enum ReviewAction {
    /// The reading was right.
    Keep {
        index: usize,
    },
    /// The line wasn't really there.
    Remove {
        index: usize,
    },
    /// The game said this instead.
    Replace {
        index: usize,
        text: String,
    },
    Undo,
}

/// What the window asks of the rest of the app. Lives on the UI thread.
pub trait Backend {
    /// Stored battles, newest first.
    fn history(&self) -> Vec<HistoryEntry>;
    /// Adds a line to the diagnostic log, when it is on.
    fn log(&self, _text: &str) {}
    fn review(&self, id: i64) -> Option<ReviewData>;
    /// Applies a fix and returns the battle as it now reads.
    fn apply(&self, id: i64, action: ReviewAction) -> Option<ReviewData>;
    /// Starts watching for battles. `None` when there is nothing to watch.
    fn watch(&self) -> Option<std::sync::mpsc::Receiver<LiveUpdate>> {
        None
    }
    fn teams(&self) -> TeamsData {
        TeamsData::default()
    }
    /// Applies a change and returns the page as it now reads, or what went wrong.
    fn team_action(&self, action: TeamAction) -> Result<TeamsData, String> {
        let _ = action;
        Err("Teams can't be changed here".into())
    }
    fn check_paste(&self, paste: &str) -> PasteCheck {
        let _ = paste;
        Err("Pastes can't be read here".into())
    }
    fn settings(&self) -> SettingsData {
        SettingsData::default()
    }
    /// Applies a change and returns the settings as they now read. Downloads
    /// carry on in the background; `settings` reports their progress.
    fn setting_action(&self, action: SettingAction) -> SettingsData {
        let _ = action;
        self.settings()
    }
    /// Starts or stops reading your team from the game's summary screens.
    fn scan(&self, on: bool) -> ScanData {
        let _ = on;
        ScanData::default()
    }
    /// Scan from game as it stands.
    fn scan_state(&self) -> ScanData {
        ScanData::default()
    }
    /// Removes one scanned Pokémon from the current team scan.
    fn scan_remove(&self, species: &str) -> ScanData {
        let _ = species;
        self.scan_state()
    }
    /// Clears all scanned Pokémon while keeping the team scan running.
    fn scan_clear(&self) -> ScanData {
        self.scan_state()
    }
    /// A stored battle as turns to practise, when its team is known.
    fn practice(&self, id: i64) -> Option<PracticeData> {
        let _ = id;
        None
    }
    fn stats(&self, filter: &StatsFilter) -> StatsData {
        let _ = filter;
        StatsData::default()
    }
    /// Open windows to read from (empty where the system picks instead).
    fn windows(&self) -> Vec<WindowChoice> {
        Vec::new()
    }
    /// The user named one of their preview slots.
    fn preview_pick(&self, slot: usize, species: &str) {
        let _ = (slot, species);
    }
    /// The user chose which saved team they are playing from the multi-team picker.
    fn pick_team(&self, id: i64) {
        let _ = id;
    }
    /// Every species as (value, label), most used first, for searching.
    fn species_list(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The user said which species a battler shown by `shown` is.
    fn name_battler(&self, theirs: bool, shown: &str, species: &str) {
        let _ = (theirs, shown, species);
    }
    fn waiting(&self) -> WaitingData {
        WaitingData::default()
    }
    /// The source's device and screen viewer, for the top bar.
    fn viewer_state(&self) -> ViewerState {
        ViewerState::default()
    }
    /// Stops or starts watching a window or reading a recording. Starting a
    /// recording again reads it from the beginning.
    fn set_watching(&self, on: bool) {
        let _ = on;
    }
    /// Opens the phone screen viewer (scrcpy) for the watched phone.
    fn open_viewer(&self) -> Result<(), String> {
        Err("There's no screen viewer here".into())
    }
    /// The capture card's latest picture as (width, height, BGRA pixels),
    /// for Duelnote's own viewer window.
    fn latest_picture(&self) -> Option<(u32, u32, std::sync::Arc<Vec<u8>>)> {
        None
    }
    /// Starts or stops keeping every capture card picture for the viewer
    /// window; off unless that window is open.
    fn want_pictures(&self, on: bool) {
        let _ = on;
    }
    /// Set when the battle store was written by a newer Duelnote: the whole
    /// app then asks for an update.
    fn newer_data(&self) -> Option<NewerData> {
        None
    }
    /// Whether the source can be found right now, and a line saying so.
    fn probe(&self, kind: SourceKind) -> (bool, String) {
        let _ = kind;
        (false, String::new())
    }
    /// Path to a species' downloaded picture, when present in the local cache.
    fn species_picture(&self, species: &str) -> Option<std::path::PathBuf> {
        let _ = species;
        None
    }
    /// Champions species, moves, items, abilities and type chart for the Visual Team Builder.
    fn builder_catalog(&self) -> std::rc::Rc<BuilderCatalog> {
        std::rc::Rc::new(BuilderCatalog::default())
    }
    /// Learnset, popular moves/items/spreads and Smogon sample sets for one species.
    fn species_extras(&self, species: &str, doubles: bool) -> SpeciesBuilderExtras {
        let _ = (species, doubles);
        SpeciesBuilderExtras::default()
    }
    /// Parses a Showdown paste into builder members for two-way sync.
    fn parse_builder_team(&self, paste: &str) -> Result<Vec<BuilderMember>, String> {
        let _ = paste;
        Err("Pastes can't be read here".into())
    }
    /// Formats builder members back to Showdown paste text.
    fn format_builder_team(&self, members: &[BuilderMember]) -> String {
        let _ = members;
        String::new()
    }
}

/// How a battler's health is known.
#[derive(Clone, Debug, PartialEq)]
pub enum HealthData {
    /// Your side: the exact numbers.
    Exact { current: u16, max: u16 },
    /// Their side, or yours without a team: a whole percent.
    Percent(u8),
    /// Not shown yet: counts as full.
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TagTone {
    /// Seen in battle.
    #[default]
    Fact,
    /// A guess.
    Maybe,
    /// A drop or a problem.
    Down,
}

/// One move revealed by an active battler, with the turn it was first seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevealedMoveData {
    pub name: String,
    pub turn: u16,
}

/// A battler on the field.
#[derive(Clone, Debug, PartialEq)]
pub struct BattlerData {
    pub name: String,
    pub health: HealthData,
    /// Health before the last hit, 0 to 1, for the drain animation.
    pub previous: Option<f32>,
    pub tags: Vec<(String, TagTone)>,
    /// A small line under the name: "Shown as <nickname>", or that the
    /// species isn't known yet.
    pub shown: Option<String>,
    /// Asks which species a nicknamed battler is.
    pub ask: Option<AskData>,
    /// Moves revealed in battle so far (up to 4), with first-seen turn.
    pub revealed_moves: Vec<RevealedMoveData>,
}

/// "Which one is <nickname>?", with the likely species.
#[derive(Clone, Debug, PartialEq)]
pub struct AskData {
    pub theirs: bool,
    /// The name the game shows.
    pub shown: String,
    /// (species value, label), best guess first. When team preview wasn't
    /// recognised, your saved team or the format's most used species.
    pub choices: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BenchData {
    /// `None` for a member not seen yet.
    pub name: Option<String>,
    pub percent: Option<u8>,
    pub fainted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SideData {
    pub trainer: Option<String>,
    /// One battler in singles, up to two in doubles, by slot.
    pub active: Vec<BattlerData>,
    pub bench: Vec<BenchData>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveLine {
    pub side: LineSide,
    /// The battler acting on this line, for its picture on the spine.
    pub actor: Option<String>,
    pub text: String,
    /// A reading to check later.
    pub check: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveTurn {
    /// 0 for what happened before the first turn.
    pub turn: u16,
    pub lines: Vec<LiveLine>,
}

/// What has been seen of one opposing battler, and what is likely.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownData {
    pub name: String,
    /// Seen lines (`None`) and likely ones with their chance in percent.
    pub lines: Vec<(String, Option<u8>)>,
}

/// One active battler in the live Turn order speed strip (`1st → 4th` in
/// Doubles, `1st → 2nd` in Singles).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveSpeedData {
    pub yours: bool,
    pub name: String,
    pub low: u16,
    pub high: u16,
    pub tags: Vec<String>,
    pub maybe_scarf: bool,
}

/// The battle on the live screen, as read so far.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveData {
    pub doubles: bool,
    pub turn: u16,
    pub you: SideData,
    pub them: SideData,
    /// Weather, terrain and the like, as short tags.
    pub field: Vec<String>,
    /// Oldest turn first.
    pub log: Vec<LiveTurn>,
    pub known: Option<KnownData>,
    /// "So far" panels for every active opponent (two in Doubles, one in Singles).
    pub known_all: Vec<KnownData>,
    /// Your options and their threats, when your team is known: for the
    /// battler you are choosing for (see `panels`).
    pub panel: Option<LivePanel>,
    /// One panel per battler of yours on the field, by slot (two in doubles).
    pub panels: Vec<Option<LivePanel>>,
    /// The slot `panel` is for; the screen sets it from your choice.
    pub chosen: usize,
    /// While Tailwind or Trick Room changes who moves first, a line saying so.
    pub speed_cue: Option<String>,
    /// Live effective turn order for every non-fainted active battler.
    pub speed_order: Vec<LiveSpeedData>,
    /// Moves your battler (the one choosing) has used so far, for the move
    /// slots shown before the calc has anything.
    pub your_moves: Vec<String>,
    /// Per active slot moves (two slots in doubles), so clicking a battler
    /// switches the displayed moves even when no calc panel is present.
    pub your_moves_by_slot: Vec<Vec<String>>,
    /// Set once the battle is over.
    pub result: Option<BattleResult>,
    /// When 2+ saved teams still tie after Team Preview ended without a pick.
    pub ambiguous_teams: Vec<MatchedTeamOption>,
}

/// What the live watcher reports.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveUpdate {
    /// Watching, with a short status ("Phone connected", "Can't reach the phone: ...").
    Status {
        ok: bool,
        text: String,
    },
    Battle(Box<LiveData>),
    /// Team preview is up.
    Preview(Box<PreviewData>),
    /// A finished battle was saved to history.
    Saved(i64),
}

/// A team on the Teams page: saved, or played but not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TeamRef {
    Saved(i64),
    /// Played in this battle, not saved.
    Unsaved(i64),
}

/// One member as the team detail lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemberData {
    /// "Pelipper @ Damp Rock".
    pub title: String,
    /// "Drizzle. Hurricane, Weather Ball, Tailwind, Protect".
    pub line: String,
    /// Structured fields for rich non-truncated detail cards.
    pub species: String,
    pub item: Option<String>,
    pub ability: Option<String>,
    pub spread: Option<String>,
    pub moves: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TeamCardData {
    pub team: TeamRef,
    pub name: String,
    pub doubles: bool,
    /// Species, by slot; `None` for one not seen yet.
    pub members: Vec<Option<String>>,
    pub favourite: bool,
    pub wins: u32,
    pub losses: u32,
    /// "Used today", "Not played yet", "Today, against Rin".
    pub when: String,
    /// "Doubles. Saved 28 Nov, last used today."
    pub about: String,
    pub sets: Vec<MemberData>,
    /// The team as a paste, for copying and editing.
    pub paste: String,
    /// Custom user tags attached to this team.
    pub tags: Vec<TeamTagData>,
}

/// One custom coloured team tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamTagData {
    pub id: i64,
    pub name: String,
    /// One of `"slate"`, `"sky"`, `"mint"`, `"amber"`, `"violet"`, `"rose"`.
    pub color: String,
    /// How many saved teams currently carry this tag.
    pub count: u32,
}

/// The offer to save a team played without one.
#[derive(Clone, Debug, PartialEq)]
pub struct UnsavedBanner {
    pub battle: i64,
    pub text: String,
    pub members: Vec<Option<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TeamsData {
    /// Favourites first, then by last used.
    pub saved: Vec<TeamCardData>,
    /// Teams played lately, saved or not, newest first.
    pub recent: Vec<TeamCardData>,
    pub banner: Option<UnsavedBanner>,
    /// All custom tags defined by the user.
    pub tags: Vec<TeamTagData>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TeamAction {
    Create {
        name: String,
        doubles: bool,
        paste: String,
        tag_ids: Vec<i64>,
    },
    Update {
        id: i64,
        name: String,
        doubles: bool,
        paste: String,
        tag_ids: Vec<i64>,
    },
    Favourite {
        id: i64,
        on: bool,
    },
    Duplicate(i64),
    Delete(i64),
    /// Saves the team played in a battle.
    SaveUnsaved(i64),
    Dismiss(i64),
    CreateTag {
        name: String,
        color: String,
    },
    UpdateTag {
        id: i64,
        name: String,
        color: String,
    },
    DeleteTag(i64),
    SetTeamTags {
        id: i64,
        tag_ids: Vec<i64>,
    },
}

/// What a paste reads as, before saving: one line per member, or what is wrong.
pub type PasteCheck = Result<Vec<MemberData>, String>;

/// Where the game is read from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceKind {
    #[default]
    Phone,
    Card,
    Window,
    /// A recorded video, read once.
    Recording,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsData {
    /// First-run setup has been finished.
    pub setup_done: bool,
    pub source: SourceKind,
    /// The recording's file name, when the source is a recording.
    pub recording: Option<String>,
    /// The window chosen to read.
    pub window: Option<WindowChoice>,
    /// This system needs the app to ask which window (not Linux).
    pub chooses_window: bool,
    /// Which adb is in use ("Duelnote's copy, r37.0.4" or its path); `None`
    /// when there is none.
    pub adb: Option<String>,
    pub adb_busy: bool,
    /// What went wrong with the last adb download.
    pub adb_error: Option<String>,
    /// The download's size, for the button: "8 MB".
    pub adb_size: String,
    /// Google's terms for the download.
    pub adb_terms: String,
    /// The latest status from the watcher, such as "Phone connected".
    pub status: Option<(bool, String)>,
    /// "Updated today, 3.4 MB", or what is wrong.
    pub data_line: String,
    pub data_busy: bool,
    pub smogon: bool,
    /// "Duelnote's own source".
    pub sources_line: String,
    /// "424 pictures on this computer", "Not downloaded" or progress.
    pub pictures_line: String,
    pub pictures_complete: bool,
    pub pictures_busy: bool,
    /// While pictures download: (done, total).
    pub pictures_progress: Option<(usize, usize)>,
    /// Pictures on this computer, of how many.
    pub pictures_present: usize,
    pub pictures_total: usize,
    /// Bytes of pictures still to download.
    pub pictures_left: u64,
    /// The data packs are on this computer and readable.
    pub data_ready: bool,
    /// What went wrong with the last download, if anything.
    pub data_error: Option<String>,
    pub pictures_error: Option<String>,
    pub keep_crops: bool,
    pub crop_days: u32,
    pub store_path: String,
    pub reduced_motion: bool,
    /// The diagnostic log is on, and the folder it writes to.
    pub diagnostic_log: bool,
    pub log_folder: String,
    /// What the chosen source can see right now: phones adb lists, or
    /// capture cards.
    pub devices: Vec<DeviceRow>,
    /// The phone screen viewer's quality on each connection.
    pub viewer_usb: Quality,
    pub viewer_wireless: Quality,
}

/// How the source is connected, which picks the screen viewer button's icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// A phone source with no phone connected.
    #[default]
    None,
    Usb,
    Wireless,
    Card,
    Window,
    Recording,
}

/// One device the source could watch.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceRow {
    /// A phone's adb serial, or a capture card's index.
    pub id: String,
    /// "Razr Ultra 60", or the card's name.
    pub name: String,
    /// "Wireless, 192.168.1.7", "USB" or "Capture card".
    pub detail: String,
    pub link: Link,
    /// This is the one being watched.
    pub chosen: bool,
}

/// The phone screen viewer's quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    /// The longer side in pixels; 0 keeps the phone's own.
    pub size: u32,
    pub fps: u32,
    pub mbps: u32,
}

impl Quality {
    pub const USB: Self = Self {
        size: 0,
        fps: 60,
        mbps: 16,
    };
    pub const WIRELESS: Self = Self {
        size: 1920,
        fps: 30,
        mbps: 8,
    };
    pub const SIZES: [u32; 4] = [0, 1920, 1600, 1280];
    pub const FPS: [u32; 3] = [30, 60, 120];
    pub const MBPS: [u32; 4] = [4, 8, 16, 24];

    /// "1920 px", or "Full" for the phone's own size.
    pub fn size_label(size: u32) -> String {
        if size == 0 {
            "Full".into()
        } else {
            format!("{size} px")
        }
    }
}

impl Default for Quality {
    fn default() -> Self {
        Self::USB
    }
}

/// What the top bar's screen viewer button and the waiting screen show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewerState {
    pub link: Link,
    /// The device is there right now.
    pub connected: bool,
    /// The device being watched, when there is one.
    pub name: Option<String>,
    pub detail: String,
    /// The viewer's quality on this connection; phones only.
    pub quality: Option<Quality>,
    /// There's a screen viewer for this source (phones and capture cards).
    pub can_view: bool,
    /// Can be stopped from the top bar (window and recording sources).
    pub stoppable: bool,
    /// Stopped from the top bar.
    pub stopped: bool,
    /// A recording read to its end.
    pub finished: bool,
    /// How far a recording has been read, 0 to 1.
    pub progress: Option<f32>,
}

impl SettingsData {
    /// The data and every species picture are on this computer. Until they
    /// are, the whole app shows the download-needed screen.
    pub fn downloads_ready(&self) -> bool {
        self.data_ready && self.pictures_complete
    }

    /// A download is running.
    pub fn downloads_busy(&self) -> bool {
        self.data_busy || self.pictures_busy
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingAction {
    Source(SourceKind),
    /// Reads this recorded video.
    Recording(std::path::PathBuf),
    /// Reads this window, found again by its app and title.
    Window(WindowChoice),
    FinishSetup,
    Smogon(bool),
    KeepCrops(bool),
    ReducedMotion(bool),
    /// Checks for new data packs now.
    CheckData,
    /// Downloads the species pictures. Only on the user's click.
    DownloadPictures,
    /// Downloads adb from Google. Only on the user's click.
    GetAdb,
    /// Watches this device: a phone's serial or a card's index.
    Device(String),
    /// Sets the phone viewer's quality on USB or on wireless.
    Viewer {
        wireless: bool,
        quality: Quality,
    },
    /// Puts both connections back to the recommended quality.
    ResetViewer,
    DiagnosticLog(bool),
}

/// The battle store was written by a newer Duelnote than this one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewerData {
    pub this_version: String,
    /// The version that last wrote it, when that was recorded.
    pub written_by: Option<String>,
    /// The latest release's page.
    pub releases: String,
}

/// What the live page shows before a battle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaitingData {
    pub source: SourceKind,
    /// "Last: won against Rin".
    pub last: Option<String>,
    /// Battle id behind `last`, so clicking it opens that battle's Review.
    pub last_id: Option<i64>,
    pub has_team: bool,
    /// Phone is the source and no adb was found.
    pub adb_missing: bool,
}

/// One of their preview slots.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewSlotData {
    pub slot: usize,
    /// The species, when recognised or picked.
    pub name: Option<String>,
    /// "Usually Intimidate, Fake Out", or what is missing.
    pub line: String,
    /// For an unsure slot: (what to send back, what to show), best first.
    pub choices: Vec<(String, String)>,
    /// "Threat to 4 of yours" (red) or "Leads 62%".
    pub tag: Option<(String, bool)>,
}

/// One candidate in the vertical multi-team match picker modal at Team Preview.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchedTeamOption {
    pub id: i64,
    pub name: String,
    pub tags: Vec<TeamTagData>,
    pub wins: u32,
    pub losses: u32,
    pub when: String,
    pub members: Vec<Option<String>>,
}

/// Team preview: your team and theirs, before the battle starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewData {
    pub doubles: bool,
    /// Your team's members, when a saved team is known.
    pub yours: Vec<MemberData>,
    /// Which team that is: "Rain, last used".
    pub your_note: String,
    pub theirs: Vec<PreviewSlotData>,
    /// Everyone in Speed order, fastest first. Empty until the calculator is ready.
    pub speed: Vec<SpeedRow>,
    /// Your members suggested to bring, by index in `yours`, with a reason.
    pub bring: Vec<(usize, String)>,
    /// Their name, once read off the preview screen.
    pub trainer: Option<String>,
    /// The last battle against them, when you've met before.
    pub last_time: Option<LastTimeData>,
    /// When 2+ saved teams match all Pokémon and held items on screen,
    /// the vertical picker modal asks which one is being played.
    pub ambiguous_teams: Vec<MatchedTeamOption>,
}

/// One line of the speed spine.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeedRow {
    pub yours: bool,
    pub name: String,
    /// Equal for an exact value; theirs are ranges.
    pub low: u16,
    pub high: u16,
    /// With a Choice Scarf, already applied.
    pub scarf: bool,
    /// Theirs, only if they hold that Scarf.
    pub maybe: bool,
}

/// An open window to choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowChoice {
    pub app: String,
    pub title: String,
}

/// What happened the last time you met this trainer.
#[derive(Clone, Debug, PartialEq)]
pub struct LastTimeData {
    pub opponent: String,
    /// "3 days ago, doubles. Met 3 times, 2–1."
    pub when: String,
    pub won: bool,
    /// "Loss in 8 turns".
    pub result: String,
    /// ("They led with", "Incineroar, Rillaboom"), then the sets they showed.
    pub rows: Vec<(String, String)>,
}

/// Which battles the stats count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatsFilter {
    /// `None` for both.
    pub doubles: Option<bool>,
    /// "casual" or "ranked"; `None` for both.
    pub mode: Option<String>,
    /// Only the current regulation.
    pub current_regulation: bool,
}

/// One row: a name and the record with it or against it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordRow {
    pub name: String,
    pub wins: u32,
    pub losses: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DamageRow {
    pub name: String,
    /// Share of a battler's health it took from you per battle, 1.0 = 100%.
    pub per_battle: f32,
    pub battles: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatsData {
    pub wins: u32,
    pub losses: u32,
    pub battles: u32,
    pub average_turns: f32,
    /// "W3" or "L2".
    pub streak: String,
    pub most_played: Option<String>,
    pub by_team: Vec<RecordRow>,
    pub by_lead: Vec<RecordRow>,
    pub against: Vec<RecordRow>,
    pub most_damaging: Vec<DamageRow>,
    /// The current regulation's name, for the filter: "Reg M-C".
    pub regulation: Option<String>,
}

/// A move that would have done better on a turn.
#[derive(Clone, Debug, PartialEq)]
pub struct BetterMove {
    pub used: String,
    pub better: String,
    /// "Kowtow Cleave would have knocked out Armarouge 94% of the time."
    pub why: String,
}

/// One turn to practise: the battle as it stood, and your options then.
#[derive(Clone, Debug, PartialEq)]
pub struct PracticeTurn {
    pub turn: u16,
    /// Your battler choosing.
    pub choosing: String,
    pub yours: Vec<SnapshotRow>,
    pub theirs: Vec<SnapshotRow>,
    pub options: Vec<OptionData>,
    /// The move you used in the battle.
    pub used: String,
}

/// A stored battle, as turns to practise.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PracticeData {
    pub id: i64,
    pub opponent: String,
    pub doubles: bool,
    pub turns: Vec<PracticeTurn>,
}

/// A member read by Scan from game so far.
#[derive(Clone, Debug, PartialEq)]
pub struct ScanMember {
    pub species: String,
    pub stats: bool,
    pub moves: bool,
    /// The ability as read, shown under the name so it can be checked.
    pub ability: Option<String>,
    /// The held item as read, when seen on Moves & More or the team list.
    pub item: Option<String>,
}

/// Scan from game, as it stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanData {
    pub active: bool,
    pub members: Vec<ScanMember>,
    /// "3 of 6. Jolly, 32 Atk / 32 Spe read for Basculegion".
    pub note: String,
    /// The team as a paste, once anything has been read.
    pub paste: String,
}

/// All 25 natures in competitive-first order: `(name, boosted_stat, lowered_stat)`.
/// Stat indices: `0=HP, 1=Atk, 2=Def, 3=SpA, 4=SpD, 5=Spe`.
pub const NATURES: [(&str, Option<usize>, Option<usize>); 25] = [
    ("Adamant", Some(1), Some(3)),
    ("Jolly", Some(5), Some(3)),
    ("Modest", Some(3), Some(1)),
    ("Timid", Some(5), Some(1)),
    ("Impish", Some(2), Some(3)),
    ("Careful", Some(4), Some(3)),
    ("Bold", Some(2), Some(1)),
    ("Calm", Some(4), Some(1)),
    ("Brave", Some(1), Some(5)),
    ("Quiet", Some(3), Some(5)),
    ("Relaxed", Some(2), Some(5)),
    ("Sassy", Some(4), Some(5)),
    ("Naive", Some(5), Some(4)),
    ("Hasty", Some(5), Some(2)),
    ("Mild", Some(3), Some(2)),
    ("Rash", Some(3), Some(4)),
    ("Lonely", Some(1), Some(2)),
    ("Naughty", Some(1), Some(4)),
    ("Gentle", Some(4), Some(2)),
    ("Lax", Some(2), Some(4)),
    ("Hardy", None, None),
    ("Docile", None, None),
    ("Serious", None, None),
    ("Bashful", None, None),
    ("Quirky", None, None),
];

pub const STAT_LABELS: [&str; 6] = ["HP", "Atk", "Def", "SpA", "SpD", "Spe"];
pub const STAT_LONG_LABELS: [&str; 6] = ["HP", "Attack", "Defense", "Sp. Atk", "Sp. Def", "Speed"];

/// Showdown-style lowercase ASCII alphanumeric lookup key.
pub fn dex_id(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub fn nature_mods(name: &str) -> (Option<usize>, Option<usize>) {
    NATURES
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(name.trim()))
        .map(|&(_, up, dn)| (up, dn))
        .unwrap_or((None, None))
}

/// Exact Champions Level 50 stats for `base` stats, `sps` (0..=32 each, 66 total)
/// and an optional nature name.
pub fn champions_stats(base: [u16; 6], sps: [u16; 6], nature: Option<&str>) -> [u16; 6] {
    let (up, dn) = nature.map(nature_mods).unwrap_or((None, None));
    let mut out = [0u16; 6];
    out[0] = base[0].saturating_add(sps[0]).saturating_add(75);
    for i in 1..6 {
        let raw = u32::from(base[i]) + u32::from(sps[i]) + 20;
        let scaled = if up == Some(i) {
            (raw * 110) / 100
        } else if dn == Some(i) {
            (raw * 90) / 100
        } else {
            raw
        };
        out[i] = scaled as u16;
    }
    out
}

/// One member being edited in the Visual Team Builder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuilderMember {
    pub species: String,
    pub nickname: Option<String>,
    /// `Some(true)` = Male, `Some(false)` = Female, `None` = unspecified.
    pub gender: Option<bool>,
    pub item: Option<String>,
    pub ability: Option<String>,
    pub nature: Option<String>,
    pub sps: [u16; 6],
    pub moves: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DexSpeciesInfo {
    pub id: String,
    pub name: String,
    pub num: u16,
    pub types: Vec<String>,
    pub base_stats: [u16; 6],
    /// `(ability_name, is_hidden)` in display order.
    pub abilities: Vec<(String, bool)>,
    /// Legal battle-only forms (e.g. `Garchomp-Mega`, `Garchomp-Mega-Z`, `Palafin-Hero`).
    pub battle_forms: Vec<String>,
    pub required_item: Option<String>,
    pub battle_only: bool,
    pub mega_count: usize,
}

impl DexSpeciesInfo {
    pub fn bst(&self) -> u16 {
        self.base_stats.iter().sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DexMoveInfo {
    pub id: String,
    pub name: String,
    pub move_type: String,
    pub category: String,
    pub base_power: u16,
    pub accuracy: Option<u8>,
    pub pp: Option<u8>,
    pub short_desc: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DexItemInfo {
    pub id: String,
    pub name: String,
    pub short_desc: String,
    /// `(base_species_name, mega_form_name)` pairs if this item is a Mega Stone.
    pub mega_for: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DexAbilityInfo {
    pub id: String,
    pub name: String,
    pub short_desc: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypeChartData {
    pub types: Vec<String>,
    /// `matrix[attacker_idx][defender_idx]` = 0.0 | 0.5 | 1.0 | 2.0.
    pub matrix: Vec<Vec<f32>>,
}

impl TypeChartData {
    pub fn index(&self, name: &str) -> Option<usize> {
        self.types.iter().position(|t| t.eq_ignore_ascii_case(name))
    }

    pub fn effectiveness(&self, attacker: &str, defender: &str) -> f32 {
        let (Some(a), Some(d)) = (self.index(attacker), self.index(defender)) else {
            return 1.0;
        };
        self.matrix
            .get(a)
            .and_then(|row| row.get(d))
            .copied()
            .unwrap_or(1.0)
    }

    /// Defensive multipliers for a species with `types` and optional `ability`.
    pub fn defense(
        &self,
        types: &[String],
        ability: Option<&str>,
    ) -> Vec<(String, f32, Option<String>)> {
        let ab = ability.map(dex_id).unwrap_or_default();
        self.types
            .iter()
            .map(|atk| {
                let mut mult = 1.0f32;
                for def in types {
                    mult *= self.effectiveness(atk, def);
                }
                let mut note = None;
                let atk_l = atk.to_ascii_lowercase();
                let mut apply_imm = |label: &str| {
                    if mult > 0.0 {
                        mult = 0.0;
                        note = Some(label.to_string());
                    }
                };
                match ab.as_str() {
                    "levitate" if atk_l == "ground" => apply_imm("Levitate"),
                    "eartheater" if atk_l == "ground" => apply_imm("Earth Eater"),
                    "flashfire" if atk_l == "fire" => apply_imm("Flash Fire"),
                    "wellbakedbody" if atk_l == "fire" => apply_imm("Well-Baked Body"),
                    "waterabsorb" if atk_l == "water" => apply_imm("Water Absorb"),
                    "stormdrain" if atk_l == "water" => apply_imm("Storm Drain"),
                    "dryskin" if atk_l == "water" => apply_imm("Dry Skin"),
                    "dryskin" if atk_l == "fire" => {
                        mult *= 1.25;
                        note = Some("Dry Skin".into());
                    }
                    "voltabsorb" if atk_l == "electric" => apply_imm("Volt Absorb"),
                    "lightningrod" if atk_l == "electric" => apply_imm("Lightning Rod"),
                    "motordrive" if atk_l == "electric" => apply_imm("Motor Drive"),
                    "sapsipper" if atk_l == "grass" => apply_imm("Sap Sipper"),
                    "thickfat" if atk_l == "fire" || atk_l == "ice" => {
                        mult *= 0.5;
                        note = Some("Thick Fat".into());
                    }
                    "purifyingsalt" if atk_l == "ghost" => {
                        mult *= 0.5;
                        note = Some("Purifying Salt".into());
                    }
                    "heatproof" if atk_l == "fire" => {
                        mult *= 0.5;
                        note = Some("Heatproof".into());
                    }
                    "waterbubble" if atk_l == "fire" => {
                        mult *= 0.5;
                        note = Some("Water Bubble".into());
                    }
                    _ => {}
                }
                (atk.clone(), mult, note)
            })
            .collect()
    }

    /// Offensive STAB/move-type coverage: `(hits_2x, resisted_or_immune_by_all)`.
    pub fn coverage(&self, move_types: &[String]) -> (Vec<String>, Vec<String>) {
        if move_types.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let mut hits_2x = Vec::new();
        let mut walled = Vec::new();
        for def in &self.types {
            let best = move_types
                .iter()
                .map(|atk| self.effectiveness(atk, def))
                .fold(0.0f32, f32::max);
            if best >= 2.0 {
                hits_2x.push(def.clone());
            } else if best < 1.0 {
                walled.push(def.clone());
            }
        }
        (hits_2x, walled)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuilderCatalog {
    pub species: Vec<DexSpeciesInfo>,
    pub species_by_id: std::collections::HashMap<String, usize>,
    pub moves: Vec<DexMoveInfo>,
    pub moves_by_id: std::collections::HashMap<String, usize>,
    pub items: Vec<DexItemInfo>,
    pub items_by_id: std::collections::HashMap<String, usize>,
    pub abilities: std::collections::HashMap<String, DexAbilityInfo>,
    pub typechart: TypeChartData,
}

impl BuilderCatalog {
    pub fn species(&self, name: &str) -> Option<&DexSpeciesInfo> {
        self.species_by_id
            .get(&dex_id(name))
            .and_then(|&i| self.species.get(i))
    }

    pub fn move_info(&self, name: &str) -> Option<&DexMoveInfo> {
        self.moves_by_id
            .get(&dex_id(name))
            .and_then(|&i| self.moves.get(i))
    }

    pub fn item(&self, name: &str) -> Option<&DexItemInfo> {
        self.items_by_id
            .get(&dex_id(name))
            .and_then(|&i| self.items.get(i))
    }

    pub fn ability_desc(&self, name: &str) -> &str {
        self.abilities
            .get(&dex_id(name))
            .map(|a| a.short_desc.as_str())
            .unwrap_or("")
    }

    pub fn mega_stones_for(&self, species_name: &str) -> Vec<&DexItemInfo> {
        let target = dex_id(species_name);
        self.items
            .iter()
            .filter(|it| it.mega_for.iter().any(|(b, _)| dex_id(b) == target))
            .collect()
    }

    pub fn mega_form_for_item(
        &self,
        species_name: &str,
        item_name: &str,
    ) -> Option<&DexSpeciesInfo> {
        let target = dex_id(species_name);
        let item = self.item(item_name)?;
        let (_, mega_name) = item.mega_for.iter().find(|(b, _)| dex_id(b) == target)?;
        self.species(mega_name)
    }

    /// Resolves a species or battle-only form name to its canonical base
    /// species entry in the Champions catalog.
    pub fn base_species(&self, name: &str) -> Option<&DexSpeciesInfo> {
        let sp = self.species(name)?;
        if sp.battle_only {
            self.species.iter().find(|b| {
                !b.battle_only
                    && b.battle_forms
                        .iter()
                        .any(|f| f.eq_ignore_ascii_case(&sp.name))
            })
        } else {
            Some(sp)
        }
    }
}

/// Validates and canonicalizes a single team member against the Champions dex
/// catalog and its species learnset. When the catalog is not yet loaded
/// (e.g. before first-run data packs download), dex checks are skipped and only
/// SP limits are enforced.
pub fn validate_builder_member(
    mut m: BuilderMember,
    catalog: &BuilderCatalog,
    learnset: &[String],
) -> Result<BuilderMember, String> {
    let sp_total: u16 = m.sps.iter().sum();
    if m.sps.iter().any(|&v| v > 32) || sp_total > 66 {
        return Err(format!(
            "{}: at most 32 SP in a stat and 66 in all, this has {sp_total}",
            m.species
        ));
    }

    if catalog.species.is_empty() {
        return Ok(m);
    }

    let sp = catalog
        .species(&m.species)
        .ok_or_else(|| format!("Unrecognised or non-Champions species: {}", m.species))?;
    let base_sp = if sp.battle_only {
        let base = catalog
            .base_species(&sp.name)
            .ok_or_else(|| format!("Unrecognised base species for {}", sp.name))?;
        if m.item.is_none()
            && let Some(stone) = &sp.required_item
        {
            m.item = Some(stone.clone());
        }
        base
    } else {
        sp
    };
    m.species = base_sp.name.clone();

    if let Some(ref it) = m.item {
        let info = catalog
            .item(it)
            .ok_or_else(|| format!("Unrecognised Champions item: {it}"))?;
        m.item = Some(info.name.clone());
    }

    if let Some(ref nat) = m.nature {
        let canonical = NATURES
            .iter()
            .find(|(n, _, _)| n.eq_ignore_ascii_case(nat))
            .map(|(n, _, _)| *n)
            .ok_or_else(|| format!("Unrecognised nature: {nat}"))?;
        m.nature = Some(canonical.to_string());
    }

    if let Some(ref ab) = m.ability {
        let base_match = base_sp
            .abilities
            .iter()
            .find(|(a, _)| a.eq_ignore_ascii_case(ab))
            .map(|(a, _)| a.clone());
        if let Some(canonical) = base_match {
            m.ability = Some(canonical);
        } else {
            let form_match = base_sp
                .battle_forms
                .iter()
                .filter_map(|f| catalog.species(f))
                .flat_map(|f| f.abilities.iter())
                .any(|(a, _)| a.eq_ignore_ascii_case(ab));
            if form_match {
                // Imported a battle/Mega form paste whose ability belongs to the form;
                // keep the base species' first legal ability on the team sheet.
                m.ability = base_sp.abilities.first().map(|(a, _)| a.clone());
            } else {
                return Err(format!("Unrecognised ability for {}: {ab}", base_sp.name));
            }
        }
    }

    let mut canonical_moves = Vec::with_capacity(m.moves.len());
    for mv in &m.moves {
        let info = catalog
            .move_info(mv)
            .ok_or_else(|| format!("Unrecognised Champions move: {mv}"))?;
        if !learnset.is_empty() && !learnset.iter().any(|id| id == &info.id) {
            return Err(format!(
                "{} cannot learn {} in Champions.",
                base_sp.name, info.name
            ));
        }
        if canonical_moves
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&info.name))
        {
            return Err(format!("Duplicate move: {}", info.name));
        }
        canonical_moves.push(info.name.clone());
    }
    m.moves = canonical_moves;

    Ok(m)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopularSpreadInfo {
    pub nature: String,
    pub sps: [u16; 6],
    /// Share 0..=1.
    pub share: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleSetInfo {
    pub label: String,
    /// e.g. "VGC", "BSS", "OU".
    pub format_tag: String,
    pub doubles: Option<bool>,
    pub ability: Option<String>,
    pub item: Option<String>,
    pub nature: Option<String>,
    pub sps: [u16; 6],
    pub moves: Vec<String>,
    /// Short badge like "Mega" or "Mega Z" if the set holds a Mega Stone.
    pub mega_badge: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpeciesBuilderExtras {
    /// Move ids this species can learn in Champions.
    pub learnset: Vec<String>,
    /// `(move_id, share)` most popular first.
    pub popular_moves: Vec<(String, f64)>,
    /// `(item_id, share)` most popular first.
    pub popular_items: Vec<(String, f64)>,
    pub popular_spreads: Vec<PopularSpreadInfo>,
    /// Smogon sample sets, current format first.
    pub sample_sets: Vec<SampleSetInfo>,
}
