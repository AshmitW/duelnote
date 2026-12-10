//! Battles on disk: one SQLite file, each battle stored as its event list.
//! The summary columns are copies made at save time, for listing and
//! filtering; the events are the record.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    event::{Event, Format, Outcome},
    state::BattleState,
};

/// Bump when the schema changes, and add a step to `migrate`.
const SCHEMA_VERSION: i64 = 1;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("battle storage: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("battle storage: an event could not be read back: {0}")]
    Json(#[from] serde_json::Error),
    #[error("battle storage was written by a newer Duelnote (schema {0})")]
    TooNew(i64),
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
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::init(Connection::open(path)?)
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
        let version: i64 = self
            .db
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::TooNew(version));
        }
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
    pub fn events(&self, id: i64) -> Result<Vec<Event>, StoreError> {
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
            "SELECT id, started_at, format, opponent, outcome, turns, source, species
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
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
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

#[cfg(test)]
mod tests {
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
}
