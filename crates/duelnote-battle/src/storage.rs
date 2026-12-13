//! Battles on disk: one SQLite file, each battle stored as its event list.
//! The summary columns are copies made at save time, for listing and
//! filtering; the events are the record.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    event::{Event, EventKind, Format, Outcome},
    state::BattleState,
};

/// Bump when the schema changes, and add a step to `migrate`.
const SCHEMA_VERSION: i64 = 9;

/// The setting holding the version of the Duelnote that last opened the
/// store for writing, so an older one can name it.
pub const WRITTEN_BY: &str = "written_by";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("battle storage: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("battle storage: an event could not be read back: {0}")]
    Json(#[from] serde_json::Error),
    #[error("battle storage was written by a newer Duelnote (schema {schema}, {})", written_by.as_deref().unwrap_or("version not recorded"))]
    TooNew {
        schema: i64,
        written_by: Option<String>,
    },
    #[error("battle storage: couldn't keep a backup before upgrading it: {0}")]
    Backup(String),
}

/// One battle in the history list.
#[derive(Debug, Clone, PartialEq)]
pub struct BattleSummary {
    pub id: i64,
    /// Unix time in milliseconds.
    pub started_at: i64,
    pub format: Option<Format>,
    pub opponent: Option<String>,
    pub outcome: Option<Outcome>,
    pub turns: u16,
    /// Where the battle was read from, such as "phone" or a file name.
    pub source: String,
    /// Every species seen on either side, for search.
    pub species: Vec<String>,
    /// "casual" or "ranked", when it was read at team preview.
    pub mode: Option<String>,
    /// The regulation the data packs were for, such as "M-C".
    pub regulation: Option<String>,
}

/// History filters. Empty parts match everything.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub format: Option<Format>,
    pub outcome: Option<Outcome>,
    /// Unix ms, inclusive.
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// A battler that must have been seen, on either side.
    pub species: Option<String>,
    /// Free text, matched against the opponent's name and every species.
    pub text: Option<String>,
}

impl Filter {
    pub fn matches(&self, b: &BattleSummary) -> bool {
        let has = |name: &str| b.species.iter().any(|s| crate::names::same_mon(name, s));
        let text = |t: &str| {
            let t = t.to_lowercase();
            b.opponent
                .as_deref()
                .is_some_and(|o| o.to_lowercase().contains(&t))
                || b.species.iter().any(|s| s.to_lowercase().contains(&t))
        };
        self.format.is_none_or(|f| b.format == Some(f))
            && self.outcome.is_none_or(|o| b.outcome == Some(o))
            && self.from.is_none_or(|t| b.started_at >= t)
            && self.to.is_none_or(|t| b.started_at <= t)
            && self.species.as_deref().is_none_or(has)
            && self.text.as_deref().is_none_or(text)
    }
}

pub struct Store {
    db: Connection,
}

/// True when an event list contains only team-preview / end markers and no
/// actual battle messages, HUD readings, or turns.
pub fn is_preview_only(events: &[Event]) -> bool {
    !events.iter().any(|e| {
        matches!(
            e.kind,
            EventKind::Message(_)
                | EventKind::Hp { .. }
                | EventKind::TurnStarted
                | EventKind::Identified { .. }
        )
    })
}

/// Where a store at schema `version` is copied before being upgraded:
/// `battles.db.schema6.bak` next to it. The first copy for each old schema is
/// kept.
pub fn backup_path(path: &Path, version: i64) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".schema{version}.bak"));
    path.with_file_name(name)
}

/// The store's schema version, refusing one newer than this build knows.
/// Only reads, so a newer store is left exactly as it was.
fn check_version(db: &Connection) -> Result<i64, StoreError> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        let written_by = db
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [WRITTEN_BY],
                |r| r.get(0),
            )
            .ok();
        return Err(StoreError::TooNew {
            schema: version,
            written_by,
        });
    }
    Ok(version)
}

impl Store {
    /// Opens the store at `path`. A store from a newer Duelnote is refused
    /// without being changed; an older one is copied aside before it's
    /// upgraded (see [`backup_path`]).
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let db = Connection::open(path)?;
        let version = check_version(&db)?;
        if (1..SCHEMA_VERSION).contains(&version) {
            let backup = backup_path(path, version);
            if !backup.exists() {
                db.execute("VACUUM INTO ?1", [backup.to_string_lossy()])
                    .map_err(|e| StoreError::Backup(format!("{}: {e}", backup.display())))?;
            }
        }
        Self::init(db)
    }

    /// Records which Duelnote version is writing to the store.
    pub fn mark_written_by(&mut self, version: &str) -> Result<(), StoreError> {
        self.set_setting(WRITTEN_BY, version)
    }

    pub fn in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(db: Connection) -> Result<Self, StoreError> {
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        let store = Store { db };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<(), StoreError> {
        let version = check_version(&self.db)?;
        if version < 1 {
            self.db.execute_batch(
                "CREATE TABLE battles (
                    id INTEGER PRIMARY KEY,
                    started_at INTEGER NOT NULL,
                    format TEXT,
                    opponent TEXT,
                    outcome TEXT,
                    turns INTEGER NOT NULL,
                    source TEXT NOT NULL,
                    species TEXT NOT NULL
                );
                CREATE TABLE events (
                    battle_id INTEGER NOT NULL REFERENCES battles(id) ON DELETE CASCADE,
                    seq INTEGER NOT NULL,
                    turn INTEGER NOT NULL,
                    time_ms INTEGER NOT NULL,
                    side TEXT,
                    kind TEXT NOT NULL,
                    raw TEXT,
                    confidence REAL NOT NULL,
                    hp_before TEXT,
                    hp_after TEXT,
                    PRIMARY KEY (battle_id, seq)
                );
                CREATE INDEX battles_started ON battles(started_at);",
            )?;
        }
        if version < 2 {
            self.db.execute_batch(
                "CREATE TABLE edits (
                    id INTEGER PRIMARY KEY,
                    battle_id INTEGER NOT NULL REFERENCES battles(id) ON DELETE CASCADE,
                    edit TEXT NOT NULL,
                    made_at INTEGER NOT NULL
                );
                CREATE TABLE crops (
                    battle_id INTEGER NOT NULL REFERENCES battles(id) ON DELETE CASCADE,
                    seq INTEGER NOT NULL,
                    png BLOB NOT NULL,
                    saved_at INTEGER NOT NULL,
                    PRIMARY KEY (battle_id, seq)
                );
                CREATE INDEX crops_saved ON crops(saved_at);",
            )?;
        }
        if version < 3 {
            self.db.execute_batch(
                "CREATE TABLE word_fixes (
                    read TEXT PRIMARY KEY,
                    fixed TEXT NOT NULL,
                    made_at INTEGER NOT NULL
                );",
            )?;
        }
        if version < 4 {
            self.db.execute_batch(
                "CREATE TABLE teams (
                    id INTEGER PRIMARY KEY,
                    name TEXT NOT NULL,
                    doubles INTEGER NOT NULL,
                    paste TEXT NOT NULL,
                    favourite INTEGER NOT NULL DEFAULT 0,
                    created_at INTEGER NOT NULL
                );
                ALTER TABLE battles ADD COLUMN team_id INTEGER
                    REFERENCES teams(id) ON DELETE SET NULL;
                ALTER TABLE battles ADD COLUMN team_dismissed INTEGER NOT NULL DEFAULT 0;
                CREATE TABLE settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );",
            )?;
        }
        if version < 5 {
            self.db.execute_batch(
                "CREATE TABLE learned_icons (
                    id INTEGER PRIMARY KEY,
                    species TEXT NOT NULL,
                    png BLOB NOT NULL,
                    made_at INTEGER NOT NULL
                );",
            )?;
        }
        if version < 6 {
            self.db.execute_batch(
                "ALTER TABLE battles ADD COLUMN mode TEXT;
                 ALTER TABLE battles ADD COLUMN regulation TEXT;",
            )?;
        }
        if version < 7 {
            self.db.execute_batch(
                "CREATE TABLE nicknames (
                    side TEXT NOT NULL,
                    trainer TEXT NOT NULL,
                    shown TEXT NOT NULL,
                    species TEXT NOT NULL,
                    made_at INTEGER NOT NULL,
                    PRIMARY KEY (side, trainer, shown)
                );",
            )?;
        }
        if version < 8 {
            // Remove empty 0-turn unfinished preview-only stubs left behind by
            // the pre-1.62.0 split-preview bug (no opponent, no outcome, 0 turns,
            // and no message/HUD/turn events).
            self.db.execute(
                "DELETE FROM battles
                 WHERE turns = 0 AND outcome IS NULL AND opponent IS NULL
                   AND NOT EXISTS (
                       SELECT 1 FROM events
                       WHERE events.battle_id = battles.id
                         AND events.kind NOT LIKE '{\"Preview\":%'
                         AND events.kind NOT LIKE '{\"OwnPreview\":%'
                         AND events.kind NOT LIKE '{\"Ended\":%'
                   )",
                [],
            )?;
        }
        if version < 9 {
            self.db.execute_batch(
                "CREATE TABLE IF NOT EXISTS tags (
                    id INTEGER PRIMARY KEY,
                    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
                    color TEXT NOT NULL DEFAULT 'slate'
                );
                CREATE TABLE IF NOT EXISTS team_tags (
                    team_id INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
                    tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                    PRIMARY KEY (team_id, tag_id)
                );",
            )?;
        }
        self.db
            .pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(())
    }

    /// Saves a finished battle and returns its id.
    pub fn save(
        &mut self,
        started_at: i64,
        source: &str,
        events: &[Event],
    ) -> Result<i64, StoreError> {
        let state = BattleState::from_events(events);
        let species: Vec<&str> = [&state.own, &state.opponent]
            .iter()
            .flat_map(|s| s.team.iter().map(|m| m.name.as_str()))
            .collect();
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT INTO battles (started_at, format, opponent, outcome, turns, source, species)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                started_at,
                state.format.map(|f| format!("{f:?}")),
                state.opponent.trainer,
                state.outcome.map(|o| o.label()),
                state.turn,
                source,
                species.join("\n"),
            ],
        )?;
        let id = tx.last_insert_rowid();
        {
            let mut insert = tx.prepare(
                "INSERT INTO events (battle_id, seq, turn, time_ms, side, kind, raw, confidence, hp_before, hp_after)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for (seq, e) in events.iter().enumerate() {
                insert.execute(params![
                    id,
                    seq as i64,
                    e.turn,
                    e.time_ms as i64,
                    e.side.map(|s| format!("{s:?}")),
                    serde_json::to_string(&e.kind)?,
                    e.raw,
                    e.confidence,
                    e.hp_before.map(|h| serde_json::to_string(&h)).transpose()?,
                    e.hp_after.map(|h| serde_json::to_string(&h)).transpose()?,
                ])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }

    /// A battle's events, in order.
    /// A battle's events as first read, before any edits.
    pub fn original_events(&self, id: i64) -> Result<Vec<Event>, StoreError> {
        let mut query = self.db.prepare(
            "SELECT turn, time_ms, side, kind, raw, confidence, hp_before, hp_after
             FROM events WHERE battle_id = ?1 ORDER BY seq",
        )?;
        let rows = query.query_map([id], |r| {
            Ok((
                r.get::<_, u16>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, f32>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })?;
        let mut events = Vec::new();
        for row in rows {
            let (turn, time_ms, side, kind, raw, confidence, before, after) = row?;
            events.push(Event {
                turn,
                time_ms: time_ms as u64,
                side: side.as_deref().and_then(side_from),
                kind: serde_json::from_str(&kind)?,
                raw,
                confidence,
                hp_before: before.map(|h| serde_json::from_str(&h)).transpose()?,
                hp_after: after.map(|h| serde_json::from_str(&h)).transpose()?,
            });
        }
        Ok(events)
    }

    /// All battles, newest first.
    pub fn list(&self) -> Result<Vec<BattleSummary>, StoreError> {
        let mut query = self.db.prepare(
            "SELECT id, started_at, format, opponent, outcome, turns, source, species,
                    mode, regulation
             FROM battles ORDER BY started_at DESC, id DESC",
        )?;
        let rows = query.query_map([], |r| {
            Ok(BattleSummary {
                id: r.get(0)?,
                started_at: r.get(1)?,
                format: r
                    .get::<_, Option<String>>(2)?
                    .as_deref()
                    .and_then(format_from),
                opponent: r.get(3)?,
                outcome: r
                    .get::<_, Option<String>>(4)?
                    .as_deref()
                    .and_then(outcome_from),
                turns: r.get(5)?,
                source: r.get(6)?,
                species: r
                    .get::<_, String>(7)?
                    .lines()
                    .filter(|l| !l.is_empty())
                    .map(String::from)
                    .collect(),
                mode: r.get(8)?,
                regulation: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Notes whether a battle was Casual or Ranked, and its regulation.
    pub fn set_battle_meta(
        &mut self,
        id: i64,
        mode: Option<&str>,
        regulation: Option<&str>,
    ) -> Result<(), StoreError> {
        self.db.execute(
            "UPDATE battles SET mode = ?2, regulation = ?3 WHERE id = ?1",
            params![id, mode, regulation],
        )?;
        Ok(())
    }

    /// Battles matching every part of the filter, newest first.
    pub fn find(&self, filter: &Filter) -> Result<Vec<BattleSummary>, StoreError> {
        Ok(self
            .list()?
            .into_iter()
            .filter(|b| filter.matches(b))
            .collect())
    }

    pub fn summary(&self, id: i64) -> Result<Option<BattleSummary>, StoreError> {
        Ok(self.list()?.into_iter().find(|b| b.id == id))
    }

    /// Removes a battle and its events. Returns whether it existed.
    pub fn delete(&mut self, id: i64) -> Result<bool, StoreError> {
        let found = self
            .db
            .query_row("SELECT 1 FROM battles WHERE id = ?1", [id], |_| Ok(()))
            .optional()?
            .is_some();
        self.db.execute("DELETE FROM battles WHERE id = ?1", [id])?;
        Ok(found)
    }

    /// A battle's events with every edit applied: what the user sees.
    pub fn events(&self, id: i64) -> Result<Vec<Event>, StoreError> {
        let mut events = self.original_events(id)?;
        for edit in self.edits(id)? {
            edit.apply(&mut events);
        }
        Ok(events)
    }

    /// Edits in the order they were made.
    pub fn edits(&self, id: i64) -> Result<Vec<Edit>, StoreError> {
        let mut query = self
            .db
            .prepare("SELECT edit FROM edits WHERE battle_id = ?1 ORDER BY id")?;
        let rows = query.query_map([id], |r| r.get::<_, String>(0))?;
        let mut edits = Vec::new();
        for row in rows {
            edits.push(serde_json::from_str(&row?)?);
        }
        Ok(edits)
    }

    /// Records a correction. The original reading is kept.
    pub fn edit(&mut self, id: i64, edit: &Edit, made_at: i64) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT INTO edits (battle_id, edit, made_at) VALUES (?1, ?2, ?3)",
            params![id, serde_json::to_string(edit)?, made_at],
        )?;
        Ok(())
    }

    /// Takes back the newest edit. Returns whether there was one.
    pub fn undo(&mut self, id: i64) -> Result<bool, StoreError> {
        let removed = self.db.execute(
            "DELETE FROM edits WHERE id = (SELECT MAX(id) FROM edits WHERE battle_id = ?1)",
            [id],
        )?;
        Ok(removed > 0)
    }

    /// Keeps the cut-out of the screen behind an unsure reading.
    pub fn save_crop(
        &mut self,
        id: i64,
        seq: usize,
        png: &[u8],
        saved_at: i64,
    ) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT OR REPLACE INTO crops (battle_id, seq, png, saved_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, seq as i64, png, saved_at],
        )?;
        Ok(())
    }

    pub fn crop(&self, id: i64, seq: usize) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self
            .db
            .query_row(
                "SELECT png FROM crops WHERE battle_id = ?1 AND seq = ?2",
                params![id, seq as i64],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Deletes crops saved before `cutoff` (Unix ms). Returns how many went.
    pub fn prune_crops(&mut self, cutoff: i64) -> Result<usize, StoreError> {
        Ok(self
            .db
            .execute("DELETE FROM crops WHERE saved_at < ?1", [cutoff])?)
    }

    /// Deletes every crop, when the user turns crops off.
    pub fn clear_crops(&mut self) -> Result<usize, StoreError> {
        Ok(self.db.execute("DELETE FROM crops", [])?)
    }

    /// Remembers a misread trainer name in a reading the user fixed.
    pub fn learn_fix(
        &mut self,
        read: &str,
        fixed: &str,
        made_at: i64,
    ) -> Result<usize, StoreError> {
        let pairs = crate::fixes::name_pairs(read, fixed);
        for (from, to) in &pairs {
            self.db.execute(
                "INSERT OR REPLACE INTO word_fixes (read, fixed, made_at) VALUES (?1, ?2, ?3)",
                params![from, to, made_at],
            )?;
        }
        Ok(pairs.len())
    }

    pub fn word_fixes(&self) -> Result<crate::fixes::WordFixes, StoreError> {
        let mut query = self.db.prepare("SELECT read, fixed FROM word_fixes")?;
        let pairs = query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<(String, String)>, _>>()?;
        Ok(crate::fixes::WordFixes::new(pairs))
    }
}

/// A correction to a battle's log. Positions count in the log as it stood
/// when the edit was made, so edits replay in order.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Edit {
    /// A reading was wrong: a different move, HP, battler and so on.
    Replace { at: usize, event: Event },
    /// The reader missed an event.
    Insert { at: usize, event: Event },
    /// The reader saw something that didn't happen.
    Remove { at: usize },
}

impl Edit {
    fn apply(&self, events: &mut Vec<Event>) {
        match self {
            Edit::Replace { at, event } => {
                if let Some(slot) = events.get_mut(*at) {
                    *slot = event.clone();
                }
            }
            Edit::Insert { at, event } => events.insert((*at).min(events.len()), event.clone()),
            Edit::Remove { at } => {
                if *at < events.len() {
                    events.remove(*at);
                }
            }
        }
    }
}

fn side_from(text: &str) -> Option<crate::event::Side> {
    use crate::event::Side;
    match text {
        "Own" => Some(Side::Own),
        "Opponent" => Some(Side::Opponent),
        _ => None,
    }
}

fn format_from(text: &str) -> Option<Format> {
    match text {
        "Singles" => Some(Format::Singles),
        "Doubles" => Some(Format::Doubles),
        _ => None,
    }
}

fn outcome_from(text: &str) -> Option<Outcome> {
    match text {
        "won" => Some(Outcome::Won),
        "lost" => Some(Outcome::Lost),
        _ => None,
    }
}

/// A team the user saved, as its Showdown paste.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredTeam {
    pub id: i64,
    pub name: String,
    pub doubles: bool,
    pub paste: String,
    pub favourite: bool,
    pub created_at: i64,
}

/// A custom user tag that can be attached to saved teams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTag {
    pub id: i64,
    pub name: String,
    /// One of `"slate"`, `"sky"`, `"mint"`, `"amber"`, `"violet"`, `"rose"`.
    pub color: String,
}

/// Which saved team a battle was played with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BattleTeam {
    pub battle_id: i64,
    pub team_id: Option<i64>,
    /// The user dismissed the offer to save the team it was played with.
    pub dismissed: bool,
}

impl Store {
    pub fn save_team(
        &mut self,
        name: &str,
        doubles: bool,
        paste: &str,
        created_at: i64,
    ) -> Result<i64, StoreError> {
        self.db.execute(
            "INSERT INTO teams (name, doubles, paste, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![name, doubles, paste, created_at],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    /// Changes a team's name, paste or format. Returns false when there is no such team.
    pub fn update_team(
        &mut self,
        id: i64,
        name: &str,
        doubles: bool,
        paste: &str,
    ) -> Result<bool, StoreError> {
        let n = self.db.execute(
            "UPDATE teams SET name = ?2, doubles = ?3, paste = ?4 WHERE id = ?1",
            params![id, name, doubles, paste],
        )?;
        Ok(n > 0)
    }

    pub fn set_favourite(&mut self, id: i64, favourite: bool) -> Result<bool, StoreError> {
        let n = self.db.execute(
            "UPDATE teams SET favourite = ?2 WHERE id = ?1",
            params![id, favourite],
        )?;
        Ok(n > 0)
    }

    /// Deletes a team; its battles stay, no longer linked to it.
    pub fn delete_team(&mut self, id: i64) -> Result<bool, StoreError> {
        Ok(self.db.execute("DELETE FROM teams WHERE id = ?1", [id])? > 0)
    }

    pub fn teams(&self) -> Result<Vec<StoredTeam>, StoreError> {
        let mut query = self.db.prepare(
            "SELECT id, name, doubles, paste, favourite, created_at FROM teams ORDER BY id",
        )?;
        let rows = query.query_map([], |r| {
            Ok(StoredTeam {
                id: r.get(0)?,
                name: r.get(1)?,
                doubles: r.get(2)?,
                paste: r.get(3)?,
                favourite: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn team(&self, id: i64) -> Result<Option<StoredTeam>, StoreError> {
        Ok(self.teams()?.into_iter().find(|t| t.id == id))
    }

    pub fn tags(&self) -> Result<Vec<StoredTag>, StoreError> {
        let mut query = self
            .db
            .prepare("SELECT id, name, color FROM tags ORDER BY name COLLATE NOCASE, id")?;
        let rows = query.query_map([], |r| {
            Ok(StoredTag {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn create_tag(&mut self, name: &str, color: &str) -> Result<i64, StoreError> {
        let color = normalize_tag_color(color);
        self.db.execute(
            "INSERT INTO tags (name, color) VALUES (?1, ?2)",
            params![name.trim(), color],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn update_tag(&mut self, id: i64, name: &str, color: &str) -> Result<bool, StoreError> {
        let color = normalize_tag_color(color);
        let n = self.db.execute(
            "UPDATE tags SET name = ?2, color = ?3 WHERE id = ?1",
            params![id, name.trim(), color],
        )?;
        Ok(n > 0)
    }

    /// Deletes a tag and removes it from every team that carried it.
    pub fn delete_tag(&mut self, id: i64) -> Result<bool, StoreError> {
        Ok(self.db.execute("DELETE FROM tags WHERE id = ?1", [id])? > 0)
    }

    /// Every `(team_id, tag_id)` association in the store.
    pub fn team_tag_ids(&self) -> Result<Vec<(i64, i64)>, StoreError> {
        let mut query = self
            .db
            .prepare("SELECT team_id, tag_id FROM team_tags ORDER BY team_id, tag_id")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Replaces the tag set on one saved team.
    pub fn set_team_tags(&mut self, team_id: i64, tag_ids: &[i64]) -> Result<(), StoreError> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM team_tags WHERE team_id = ?1", [team_id])?;
        {
            let mut ins =
                tx.prepare("INSERT OR IGNORE INTO team_tags (team_id, tag_id) VALUES (?1, ?2)")?;
            for &tag_id in tag_ids {
                ins.execute(params![team_id, tag_id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Links a battle to the saved team it was played with, or unlinks it.
    pub fn set_battle_team(
        &mut self,
        battle_id: i64,
        team_id: Option<i64>,
    ) -> Result<(), StoreError> {
        self.db.execute(
            "UPDATE battles SET team_id = ?2 WHERE id = ?1",
            params![battle_id, team_id],
        )?;
        Ok(())
    }

    /// Stops offering to save the team a battle was played with.
    pub fn dismiss_battle_team(&mut self, battle_id: i64) -> Result<(), StoreError> {
        self.db.execute(
            "UPDATE battles SET team_dismissed = 1 WHERE id = ?1",
            [battle_id],
        )?;
        Ok(())
    }

    /// Every battle's team link, by battle id.
    pub fn battle_teams(&self) -> Result<Vec<BattleTeam>, StoreError> {
        let mut query = self
            .db
            .prepare("SELECT id, team_id, team_dismissed FROM battles ORDER BY id")?;
        let rows = query.query_map([], |r| {
            Ok(BattleTeam {
                battle_id: r.get(0)?,
                team_id: r.get(1)?,
                dismissed: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps a preview slot the user named, so its icon is known next time.
    pub fn learn_icon(
        &mut self,
        species: &str,
        png: &[u8],
        made_at: i64,
    ) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT INTO learned_icons (species, png, made_at) VALUES (?1, ?2, ?3)",
            params![species, png, made_at],
        )?;
        Ok(())
    }

    /// Remembers that a trainer's battler shown as `shown` is `species`.
    /// Your own side uses an empty trainer.
    pub fn learn_nickname(
        &mut self,
        side: crate::event::Side,
        trainer: &str,
        shown: &str,
        species: &str,
        made_at: i64,
    ) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT OR REPLACE INTO nicknames (side, trainer, shown, species, made_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                side_key(side),
                trainer,
                crate::names::normalize(shown),
                species,
                made_at
            ],
        )?;
        Ok(())
    }

    /// The species a trainer's battler shown as `shown` was named as before.
    pub fn nickname(
        &self,
        side: crate::event::Side,
        trainer: &str,
        shown: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(self
            .db
            .query_row(
                "SELECT species FROM nicknames WHERE side = ?1 AND trainer = ?2 AND shown = ?3",
                params![side_key(side), trainer, crate::names::normalize(shown)],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Every learned icon, as (species, PNG).
    pub fn learned_icons(&self) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
        let mut query = self
            .db
            .prepare("SELECT species, png FROM learned_icons ORDER BY id")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .db
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<(), StoreError> {
        self.db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

fn normalize_tag_color(color: &str) -> &'static str {
    match color.trim().to_ascii_lowercase().as_str() {
        "sky" => "sky",
        "mint" => "mint",
        "amber" => "amber",
        "violet" => "violet",
        "rose" => "rose",
        _ => "slate",
    }
}

fn side_key(side: crate::event::Side) -> &'static str {
    use crate::event::Side;
    match side {
        Side::Own => "own",
        Side::Opponent => "opponent",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn teams_are_saved_linked_and_deleted() {
        let mut store = Store::in_memory().unwrap();
        let team = store
            .save_team("Rain", true, "Pelipper\n- Hurricane", 5)
            .unwrap();
        assert!(store.set_favourite(team, true).unwrap());
        let battle = store.save(10, "test", &[]).unwrap();
        store.set_battle_team(battle, Some(team)).unwrap();
        let links = store.battle_teams().unwrap();
        assert_eq!(links[0].team_id, Some(team));
        assert!(store.team(team).unwrap().unwrap().favourite);

        store.delete_team(team).unwrap();
        assert!(store.teams().unwrap().is_empty());
        let links = store.battle_teams().unwrap();
        assert_eq!(links[0].team_id, None, "the battle stays, unlinked");
        store.dismiss_battle_team(battle).unwrap();
        assert!(store.battle_teams().unwrap()[0].dismissed);
    }

    #[test]
    fn custom_tags_create_update_assign_and_cascade_delete() {
        let mut store = Store::in_memory().unwrap();
        let t1 = store.save_team("Rain", true, "Pelipper", 1).unwrap();
        let tag_a = store.create_tag("Ladder", "sky").unwrap();
        let tag_b = store.create_tag("Testing", "amber").unwrap();
        store.set_team_tags(t1, &[tag_a, tag_b]).unwrap();
        assert_eq!(
            store.team_tag_ids().unwrap(),
            vec![(t1, tag_a), (t1, tag_b)]
        );
        assert!(store.update_tag(tag_a, "Ranked", "mint").unwrap());
        let tags = store.tags().unwrap();
        assert_eq!(tags.len(), 2);
        assert!(tags.iter().any(|t| t.name == "Ranked" && t.color == "mint"));
        assert!(store.delete_tag(tag_a).unwrap());
        assert_eq!(store.team_tag_ids().unwrap(), vec![(t1, tag_b)]);
    }

    #[test]
    fn nicknames_are_remembered_per_trainer() {
        use crate::event::Side;
        let mut store = Store::in_memory().unwrap();
        store
            .learn_nickname(Side::Opponent, "Teo", "Sparky", "rotom-wash", 1)
            .unwrap();
        store
            .learn_nickname(Side::Own, "", "Sir Bubbles", "Primarina", 1)
            .unwrap();
        assert_eq!(
            store
                .nickname(Side::Opponent, "Teo", "sparky")
                .unwrap()
                .as_deref(),
            Some("rotom-wash")
        );
        assert_eq!(
            store.nickname(Side::Opponent, "Mira", "Sparky").unwrap(),
            None
        );
        assert_eq!(
            store
                .nickname(Side::Own, "", "Sir Bubbles")
                .unwrap()
                .as_deref(),
            Some("Primarina")
        );
    }

    #[test]
    fn learned_icons_are_kept() {
        let mut store = Store::in_memory().unwrap();
        store.learn_icon("volcarona", &[1, 2, 3], 7).unwrap();
        assert_eq!(
            store.learned_icons().unwrap(),
            [("volcarona".to_string(), vec![1, 2, 3])]
        );
    }

    #[test]
    fn battles_keep_their_mode_and_regulation() {
        let mut store = Store::in_memory().unwrap();
        let id = store.save(1, "test", &[]).unwrap();
        store
            .set_battle_meta(id, Some("casual"), Some("M-C"))
            .unwrap();
        let b = store.summary(id).unwrap().unwrap();
        assert_eq!(
            (b.mode.as_deref(), b.regulation.as_deref()),
            (Some("casual"), Some("M-C"))
        );
    }

    #[test]
    fn settings_are_kept() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(store.setting("crops").unwrap(), None);
        store.set_setting("crops", "on").unwrap();
        store.set_setting("crops", "off").unwrap();
        assert_eq!(store.setting("crops").unwrap().as_deref(), Some("off"));
    }

    use super::*;
    use crate::{
        event::{EventKind, Hp, Side},
        message::parse,
    };

    fn events() -> Vec<Event> {
        let message = |turn, text: &str| Event {
            turn,
            time_ms: u64::from(turn) * 1000,
            side: Some(Side::Own),
            kind: EventKind::Message(parse(text)),
            raw: Some(text.into()),
            confidence: 0.9,
            hp_before: None,
            hp_after: None,
        };
        vec![
            Event {
                kind: EventKind::Preview {
                    format: Format::Singles,
                    opponents: vec![Some("aggron".into()), None],
                },
                side: None,
                raw: None,
                ..message(0, "")
            },
            message(0, "Go! Latias!"),
            Event {
                kind: EventKind::Hp {
                    mon: "Latias".into(),
                    hp: Hp::Exact {
                        current: 138,
                        max: 187,
                    },
                },
                hp_before: Some(Hp::Exact {
                    current: 187,
                    max: 187,
                }),
                hp_after: Some(Hp::Exact {
                    current: 138,
                    max: 187,
                }),
                ..message(1, "")
            },
            message(2, "You defeated Teo!"),
        ]
    }

    #[test]
    fn a_battle_round_trips() {
        let mut store = Store::in_memory().unwrap();
        let id = store.save(1_765_000_000_000, "phone", &events()).unwrap();
        assert_eq!(store.events(id).unwrap(), events());
        let summary = store.summary(id).unwrap().unwrap();
        assert_eq!(summary.format, Some(Format::Singles));
        assert_eq!(summary.outcome, Some(Outcome::Won));
        assert_eq!(summary.opponent.as_deref(), Some("Teo"));
        assert_eq!(summary.turns, 2);
        assert!(summary.species.contains(&"Latias".to_string()));
        assert!(store.delete(id).unwrap());
        assert!(store.events(id).unwrap().is_empty());
        assert!(!store.delete(id).unwrap());
    }

    #[test]
    fn history_filters() {
        let mut store = Store::in_memory().unwrap();
        store.save(100, "a", &events()).unwrap();
        store.save(200, "b", &events()[..2]).unwrap();
        let all = Filter::default();
        assert_eq!(store.find(&all).unwrap().len(), 2);
        let won = Filter {
            outcome: Some(Outcome::Won),
            ..all.clone()
        };
        assert_eq!(store.find(&won).unwrap().len(), 1);
        let later = Filter {
            from: Some(150),
            ..all.clone()
        };
        assert_eq!(store.find(&later).unwrap()[0].source, "b");
        let latias = Filter {
            species: Some("Latias".into()),
            ..all.clone()
        };
        assert_eq!(store.find(&latias).unwrap().len(), 2);
        let teo = Filter {
            text: Some("teo".into()),
            ..all.clone()
        };
        assert_eq!(store.find(&teo).unwrap().len(), 1);
        let garchomp = Filter {
            species: Some("Garchomp".into()),
            ..all
        };
        assert!(store.find(&garchomp).unwrap().is_empty());
    }

    #[test]
    fn edits_apply_in_order_and_undo() {
        let mut store = Store::in_memory().unwrap();
        let id = store.save(1, "phone", &events()).unwrap();
        let fixed = Event {
            kind: EventKind::Message(parse("Go! Latios!")),
            raw: Some("Go! Latios!".into()),
            ..events()[1].clone()
        };
        store
            .edit(
                id,
                &Edit::Replace {
                    at: 1,
                    event: fixed.clone(),
                },
                10,
            )
            .unwrap();
        store.edit(id, &Edit::Remove { at: 2 }, 11).unwrap();
        let seen = store.events(id).unwrap();
        assert_eq!(seen.len(), events().len() - 1);
        assert_eq!(seen[1], fixed);
        // The reading as first made is still there.
        assert_eq!(store.original_events(id).unwrap(), events());
        assert!(store.undo(id).unwrap());
        assert_eq!(store.events(id).unwrap().len(), events().len());
        assert!(store.undo(id).unwrap());
        assert_eq!(store.events(id).unwrap(), events());
        assert!(!store.undo(id).unwrap());
    }

    #[test]
    fn crops_expire_and_go_with_their_battle() {
        let mut store = Store::in_memory().unwrap();
        let id = store.save(1, "phone", &events()).unwrap();
        store.save_crop(id, 1, b"old", 100).unwrap();
        store.save_crop(id, 2, b"new", 900).unwrap();
        assert_eq!(store.crop(id, 1).unwrap().as_deref(), Some(&b"old"[..]));
        assert_eq!(store.prune_crops(500).unwrap(), 1);
        assert_eq!(store.crop(id, 1).unwrap(), None);
        store.delete(id).unwrap();
        assert_eq!(store.crop(id, 2).unwrap(), None);
    }

    #[test]
    fn reopening_keeps_battles_and_newest_come_first() {
        let dir = std::env::temp_dir().join(format!("duelnote-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("battles.db");
        {
            let mut store = Store::open(&path).unwrap();
            store.save(1, "a.mkv", &events()).unwrap();
            store.save(2, "b.mkv", &events()).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let list = store.list().unwrap();
        assert_eq!(
            list.iter().map(|b| b.source.as_str()).collect::<Vec<_>>(),
            ["b.mkv", "a.mkv"]
        );
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("duelnote-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_newer_store_is_refused_untouched_and_names_its_version() {
        let dir = scratch("newer");
        let path = dir.join("battles.db");
        {
            let mut store = Store::open(&path).unwrap();
            store.save(1, "a.mkv", &events()).unwrap();
            store.mark_written_by("9.9.0").unwrap();
            store
                .db
                .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        match Store::open(&path) {
            Err(StoreError::TooNew { schema, written_by }) => {
                assert_eq!(schema, SCHEMA_VERSION + 1);
                assert_eq!(written_by.as_deref(), Some("9.9.0"));
            }
            other => panic!("expected TooNew, got {:?}", other.err()),
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_older_store_is_backed_up_before_upgrading() {
        let dir = scratch("older");
        let path = dir.join("battles.db");
        {
            let mut store = Store::open(&path).unwrap();
            store.save(1, "a.mkv", &events()).unwrap();
            // As a schema 6 store was: without the nicknames table.
            store.db.execute_batch("DROP TABLE nicknames").unwrap();
            store
                .db
                .pragma_update(None, "user_version", SCHEMA_VERSION - 1)
                .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
        let backup = backup_path(&path, SCHEMA_VERSION - 1);
        assert!(backup.ends_with(format!("battles.db.schema{}.bak", SCHEMA_VERSION - 1)));
        let copy = Connection::open(&backup).unwrap();
        let (version, battles): (i64, i64) = (
            copy.pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap(),
            copy.query_row("SELECT COUNT(*) FROM battles", [], |r| r.get(0))
                .unwrap(),
        );
        assert_eq!((version, battles), (SCHEMA_VERSION - 1, 1));
        drop((store, copy));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn is_preview_only_distinguishes_stubs_from_real_battles() {
        let stub = vec![
            Event {
                turn: 0,
                time_ms: 0,
                side: None,
                kind: EventKind::Preview {
                    format: Format::Doubles,
                    opponents: vec![Some("farigiraf".into()), Some("rillaboom".into())],
                },
                raw: None,
                confidence: 1.0,
                hp_before: None,
                hp_after: None,
            },
            Event {
                turn: 0,
                time_ms: 1000,
                side: None,
                kind: EventKind::Ended { outcome: None },
                raw: None,
                confidence: 1.0,
                hp_before: None,
                hp_after: None,
            },
        ];
        assert!(is_preview_only(&stub));
        assert!(!is_preview_only(&events()));
    }

    #[test]
    fn schema_8_migration_removes_preview_only_stub_and_keeps_real_casual_battle() {
        let dir = scratch("prune_stubs");
        let path = dir.join("battles.db");
        {
            let mut store = Store::open(&path).unwrap();
            let stub = vec![
                Event {
                    turn: 0,
                    time_ms: 0,
                    side: None,
                    kind: EventKind::Preview {
                        format: Format::Doubles,
                        opponents: vec![Some("farigiraf".into()), Some("rillaboom".into())],
                    },
                    raw: None,
                    confidence: 1.0,
                    hp_before: None,
                    hp_after: None,
                },
                Event {
                    turn: 0,
                    time_ms: 1000,
                    side: None,
                    kind: EventKind::Ended { outcome: None },
                    raw: None,
                    confidence: 1.0,
                    hp_before: None,
                    hp_after: None,
                },
            ];
            let stub_id = store.save(1_000, "phone", &stub).unwrap();
            store
                .set_battle_meta(stub_id, Some("casual"), Some("M-D"))
                .unwrap();
            let real_id = store.save(2_000, "phone", &events()).unwrap();
            store
                .set_battle_meta(real_id, Some("casual"), Some("M-D"))
                .unwrap();
            assert_eq!(store.list().unwrap().len(), 2);
            // Simulate upgrading a schema 7 store that already contained the stub.
            store.db.pragma_update(None, "user_version", 7).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let list = store.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].mode.as_deref(), Some("casual"));
        assert_eq!(list[0].regulation.as_deref(), Some("M-D"));
        assert_eq!(list[0].turns, 2);
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
