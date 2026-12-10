//! The window's view of stored battles: history, review and fixes.

use std::{cell::RefCell, fs, path::PathBuf};

use duelnote_battle::{
    event::EventKind,
    message::parse,
    storage::{Edit, Store},
};
use duelnote_battle::{
    event::Format,
    state::BattleState,
    team::{draft, parse_team, write_team},
};
use duelnote_ui::model::{
    Backend, HistoryEntry, LiveUpdate, PasteCheck, ReviewAction, ReviewData, TeamAction, TeamsData,
};
use jiff::{Timestamp, tz::TimeZone};

use crate::{
    bridge::{history_entry, review_data},
    teams::{Played, default_name, members, teams_data},
};

/// Evidence crops are deleted after this many days (the default until the
/// settings screen can change it).
const CROP_DAYS: i64 = 30;

pub struct StoreBackend {
    store: RefCell<Store>,
    /// The store's file, for the watcher's own connection.
    path: Option<PathBuf>,
    /// Crops written out for the review screen to show.
    crops: PathBuf,
}

impl StoreBackend {
    pub fn new(store: Store, crops: PathBuf) -> Self {
        Self {
            store: RefCell::new(store),
            path: None,
            crops,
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
        let store = path.as_ref().and_then(|path| match Store::open(path) {
            Ok(store) => Some(store),
            Err(e) => {
                eprintln!("couldn't open {}: {e}", path.display());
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
            eprintln!("couldn't delete old evidence crops: {e}");
        }
        // Crops written out for showing are only a cache of what the store holds.
        let _ = fs::remove_dir_all(&crops);
        let mut backend = Self::new(store, crops);
        backend.path = path;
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

fn now_ms() -> i64 {
    Timestamp::now().as_millisecond()
}

impl Backend for StoreBackend {
    fn watch(&self) -> Option<std::sync::mpsc::Receiver<LiveUpdate>> {
        // DUELNOTE_WATCH=off opens the window without touching the phone.
        if std::env::var("DUELNOTE_WATCH").is_ok_and(|v| v == "off") {
            return None;
        }
        Some(crate::live::start(crate::live::Paths::find(
            self.path.clone(),
        )))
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
        let (summary, events, can_undo) = {
            let store = self.store.borrow();
            (
                store.summary(id).ok()??,
                store.events(id).ok()?,
                !store.edits(id).ok()?.is_empty(),
            )
        };
        Some(review_data(
            &summary,
            &events,
            |seq| self.crop_file(id, seq),
            can_undo,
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
            now,
            &TimeZone::system(),
        )
    }

    fn team_action(&self, action: TeamAction) -> Result<TeamsData, String> {
        {
            let mut store = self.store.borrow_mut();
            let fail = |e: duelnote_battle::storage::StoreError| e.to_string();
            match action {
                TeamAction::Create {
                    name,
                    doubles,
                    paste,
                } => {
                    let team = parse_team(&paste).map_err(|e| e.to_string())?;
                    let name = if name.trim().is_empty() {
                        default_name(&team)
                    } else {
                        name.trim().to_string()
                    };
                    store
                        .save_team(&name, doubles, &write_team(&team), now_ms())
                        .map_err(fail)?;
                }
                TeamAction::Update {
                    id,
                    name,
                    doubles,
                    paste,
                } => {
                    let team = parse_team(&paste).map_err(|e| e.to_string())?;
                    let name = if name.trim().is_empty() {
                        default_name(&team)
                    } else {
                        name.trim().to_string()
                    };
                    store
                        .update_team(id, &name, doubles, &write_team(&team))
                        .map_err(fail)?;
                }
                TeamAction::Favourite { id, on } => {
                    store.set_favourite(id, on).map_err(fail)?;
                }
                TeamAction::Duplicate(id) => {
                    let t = store.team(id).map_err(fail)?.ok_or("That team is gone")?;
                    store
                        .save_team(&format!("{} copy", t.name), t.doubles, &t.paste, now_ms())
                        .map_err(fail)?;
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
            }
        }
        Ok(self.teams())
    }

    fn check_paste(&self, paste: &str) -> PasteCheck {
        parse_team(paste)
            .map(|team| members(&team))
            .map_err(|e| e.to_string())
    }

    fn apply(&self, id: i64, action: ReviewAction) -> Option<ReviewData> {
        {
            let mut store = self.store.borrow_mut();
            let events = store.events(id).ok()?;
            let edit = match action {
                ReviewAction::Keep { index } => {
                    let mut event = events.get(index)?.clone();
                    event.confidence = 1.;
                    Some(Edit::Replace { at: index, event })
                }
                ReviewAction::Remove { index } => Some(Edit::Remove { at: index }),
                ReviewAction::Replace { index, text } => {
                    let mut event = events.get(index)?.clone();
                    if let Some(read) = &event.raw
                        && let Err(e) = store.learn_fix(read, &text, now_ms())
                    {
                        eprintln!("couldn't remember the fix: {e}");
                    }
                    event.kind = EventKind::Message(parse(&text));
                    event.raw = Some(text);
                    event.confidence = 1.;
                    Some(Edit::Replace { at: index, event })
                }
                ReviewAction::Undo => None,
            };
            let done = match edit {
                Some(edit) => store.edit(id, &edit, now_ms()),
                None => store.undo(id).map(|_| ()),
            };
            if let Err(e) = done {
                eprintln!("couldn't save the fix: {e}");
            }
        }
        self.review(id)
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
    }
}
