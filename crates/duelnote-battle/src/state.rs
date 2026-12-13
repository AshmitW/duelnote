//! Battle state, rebuilt from the event list. Nothing here is stored: after
//! any edit to the log, the state is folded again from the start.

use std::collections::BTreeMap;

use crate::message::Screen;
use crate::{
    event::{Event, EventKind, Format, Hp, Outcome, Side},
    message::{Message, Mon, Status, Terrain, Weather},
    names,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MonState {
    /// The name as the game shows it, or the icon name from team preview
    /// until the battler is sent out.
    pub name: String,
    pub hp: Option<Hp>,
    pub fainted: bool,
    pub status: Option<Status>,
    /// Stat stages by stat name, -6 to +6. Cleared on switching out.
    pub stages: BTreeMap<String, i8>,
    /// Moves seen, in the order they were first used.
    pub moves: Vec<String>,
    /// `(move_name, first_seen_turn)` for opponent revealed-move slots.
    pub move_turns: Vec<(String, u16)>,
    /// Turn this battler last switched onto the field (0 for Battle Start leads).
    pub entered_turn: u16,
    pub item: Option<String>,
    /// Ability, nature and SPs when read from Team Preview's Show Summary.
    pub ability: Option<String>,
    pub nature: Option<String>,
    pub sps: [u16; 6],
    /// The Mega form, once it has Mega Evolved.
    pub mega: Option<String>,
    /// Overridden single type from Protean / Libero, cleared on switch-out or faint.
    pub override_type: Option<String>,
    /// Seen in battle (sent out), not only at team preview.
    pub seen: bool,
    /// The name the game showed, when it isn't the species: a nickname, or
    /// the species' name in another language.
    pub nickname: Option<String>,
    /// Came from a team preview icon.
    pub previewed: bool,
    /// Known only by a nickname, not yet tied to a preview icon.
    pub pending: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SideState {
    pub trainer: Option<String>,
    pub team: Vec<MonState>,
    /// Team indexes of the battlers on the field, by slot in the order the
    /// game named them.
    pub active: [Option<usize>; 2],
    pub tailwind: bool,
    pub tailwind_since: u16,
    /// Screens up on this side, with the turn each went up.
    pub screens: Vec<(Screen, u16)>,
    /// Preview icons that couldn't be recognised.
    pub unrecognised: usize,
    /// Most recently hit team index on this side this turn (for attributing
    /// Illusion breaks in Doubles).
    last_hit: Option<usize>,
    /// Takes updates for a battler whose name wasn't read, when it can't be
    /// told which one it is. Never shown.
    unread: MonState,
}

impl SideState {
    /// A preview icon's species, added once.
    fn add_previewed(&mut self, name: &str) {
        if names::closest(name, self.team.iter().map(|m| m.name.as_str())).is_none() {
            self.team.push(MonState {
                name: name.to_string(),
                previewed: true,
                ..MonState::default()
            });
        }
    }

    /// The team index of a named battler, adding it if it is new. A name in
    /// another language is added as its species; a nickname waits to be tied
    /// to a preview icon.
    fn find_or_add(&mut self, name: &str) -> usize {
        if let Some(i) = self.find(name) {
            return i;
        }
        let species = names::species(name);
        self.team.push(MonState {
            name: species.unwrap_or(name).to_string(),
            nickname: species
                .filter(|s| names::normalize(s) != names::normalize(name))
                .map(|_| name.to_string()),
            pending: species.is_none() && self.team.iter().any(|m| m.previewed),
            ..MonState::default()
        });
        self.settle();
        self.find(name).unwrap_or(self.team.len() - 1)
    }

    /// The team index of a named battler, preferring those on the field. A
    /// nickname, or a species' name in another language, finds it too.
    pub fn find(&self, name: &str) -> Option<usize> {
        let active: Vec<usize> = self.active.iter().flatten().copied().collect();
        // A name the reader left out: the one battler on the field, if only
        // one is.
        if name.trim().is_empty() {
            return (active.len() == 1).then(|| active[0]);
        }
        let by_name = |name: &str| {
            names::closest(name, active.iter().map(|&i| self.team[i].name.as_str()))
                .map(|k| active[k])
                .or_else(|| names::closest(name, self.team.iter().map(|m| m.name.as_str())))
        };
        // A known nickname first: a battler nicknamed after another
        // species ("Pikachu" on a Charizard) must not be taken for that one.
        let shown: Vec<(usize, &str)> = self
            .team
            .iter()
            .enumerate()
            .filter_map(|(i, m)| m.nickname.as_deref().map(|n| (i, n)))
            .collect();
        names::closest(name, shown.iter().map(|s| s.1))
            .map(|k| shown[k].0)
            .or_else(|| by_name(name))
            .or_else(|| names::species(name).and_then(by_name))
    }

    /// The picture in a health box said the battler shown as `shown` is
    /// `species`: that wins over anything worked out from names.
    fn identify(&mut self, shown: &str, species: &str) {
        let base = |n: &str| names::normalize(n.split('-').next().unwrap_or(n));
        let is_it = |m: &MonState| base(&m.name) == base(species);
        let target = self.team.iter().position(is_it);
        let holder = self.find(shown).filter(|&h| Some(h) != target);
        // Never collapse two distinct active Doubles slots onto the same team
        // entry (even Imposter Ditto must keep its own separate active MonState).
        if let (Some(t), Some(h)) = (target, holder)
            && self.active.contains(&Some(t))
            && self.active.contains(&Some(h))
        {
            return;
        }
        let is_mega_species = species
            .to_ascii_lowercase()
            .split('-')
            .any(|part| part == "mega");
        match (target, holder) {
            (Some(t), Some(h)) if !self.team[h].previewed => self.merge(h, t),
            // The name matched another preview icon ("Pikachu" on a
            // Charizard, with a real Pikachu in the team): move what was seen.
            (Some(t), Some(h)) => self.move_state(h, t),
            (None, Some(h)) if !self.team[h].previewed => self.team[h].name = species.to_string(),
            (None, Some(h)) => {
                self.team.push(MonState {
                    name: species.to_string(),
                    ..MonState::default()
                });
                self.move_state(h, self.team.len() - 1);
            }
            (Some(t), None) => {
                // Mid-battle portrait upgrade (e.g. "Ninetales" -> "ninetales-alola"):
                // keep Mega Evolution tracked separately in `mon.mega`.
                if !is_mega_species && species.contains('-') && !self.team[t].name.contains('-') {
                    self.team[t].name = species.to_string();
                }
            }
            (None, None) => self.team.push(MonState {
                name: species.to_string(),
                ..MonState::default()
            }),
        }
        if let Some(t) = self.team.iter().position(is_it) {
            let m = &mut self.team[t];
            m.pending = false;
            if !names::same_mon(shown, species) {
                m.nickname = Some(shown.to_string());
            }
        }
    }

    /// Moves what was seen of one entry onto another, leaving the first as a
    /// fresh preview icon, and points the field slots at the second.
    fn move_state(&mut self, from: usize, into: usize) {
        let fresh = MonState {
            name: self.team[from].name.clone(),
            previewed: self.team[from].previewed,
            ..MonState::default()
        };
        let seen = std::mem::replace(&mut self.team[from], fresh);
        let mon = &mut self.team[into];
        *mon = MonState {
            name: std::mem::take(&mut mon.name),
            previewed: mon.previewed,
            nickname: None,
            pending: false,
            ..seen
        };
        for slot in self.active.iter_mut().flatten() {
            if *slot == from {
                *slot = into;
            }
        }
        if self.last_hit == Some(from) {
            self.last_hit = Some(into);
        }
    }

    /// Ties nicknames to preview icons where only one fits: by elimination,
    /// and by the moves each has used.
    fn settle(&mut self) {
        // An unrecognised icon could be any of them.
        let strangers = self
            .team
            .iter()
            .filter(|m| !m.previewed && !m.pending)
            .count();
        if self.unrecognised > strangers {
            return;
        }
        loop {
            let open: Vec<usize> = (0..self.team.len())
                .filter(|&i| {
                    self.team[i].previewed && !self.team[i].seen && self.team[i].nickname.is_none()
                })
                .collect();
            let fits = |p: &MonState, o: usize| {
                p.moves
                    .iter()
                    .all(|m| names::could_know(&self.team[o].name, m))
            };
            let pending: Vec<usize> = (0..self.team.len())
                .filter(|&i| self.team[i].pending)
                .collect();
            let pair = pending.iter().find_map(|&p| {
                let mut fit = open.iter().filter(|&&o| fits(&self.team[p], o));
                match (fit.next(), fit.next()) {
                    (Some(&o), None) => Some((p, o)),
                    _ => None,
                }
            });
            let Some((from, into)) = pair else {
                return;
            };
            self.merge(from, into);
        }
    }

    /// Moves a nicknamed battler's state onto the preview icon it turned out
    /// to be, and drops its own entry.
    fn merge(&mut self, from: usize, into: usize) {
        let nick = self.team.remove(from);
        let into = if into > from { into - 1 } else { into };
        for slot in self.active.iter_mut().flatten() {
            if *slot == from {
                *slot = into;
            } else if *slot > from {
                *slot -= 1;
            }
        }
        if let Some(hit) = self.last_hit {
            self.last_hit = Some(if hit == from {
                into
            } else if hit > from {
                hit - 1
            } else {
                hit
            });
        }
        let mon = &mut self.team[into];
        *mon = MonState {
            name: std::mem::take(&mut mon.name),
            previewed: true,
            pending: false,
            nickname: Some(nick.name),
            ..nick
        };
    }

    /// A battler seen in battle: its shown name replaces a plain lowercase
    /// preview icon name ("regice" -> "Regice"), while preserving any form
    /// suffix recognised at team preview ("ninetales-alola", "zoroark-hisui").
    fn reveal(&mut self, name: &str) -> usize {
        let i = self.find_or_add(name);
        let mon = &mut self.team[i];
        mon.seen = true;
        let has_form = mon.name.contains('-');
        let plain_icon_name = !has_form && mon.name.chars().all(|c| !c.is_uppercase());
        let species = mon.name.split('-').next().unwrap_or("");
        let foreign = names::species(name)
            .is_some_and(|s| names::same_mon(s, &mon.name) && !names::same_mon(name, &mon.name));
        if foreign && mon.nickname.is_none() {
            mon.nickname = Some(name.to_string());
        }
        // A clipped reading ("hold") never replaces a full name, and a bare
        // base-species name ("Ninetales") must never strip a previewed form
        // suffix ("ninetales-alola").
        if plain_icon_name
            && !foreign
            && mon.nickname.is_none()
            && names::normalize(name).len() >= species.len()
        {
            mon.name = name.to_string();
        }
        i
    }

    fn send_out(&mut self, name: &str, slots: u8) {
        let i = self.reveal(name);
        if self.active.contains(&Some(i)) {
            return;
        }
        let slots = &mut self.active[..usize::from(slots)];
        // An empty slot first, then one whose battler fainted.
        let free = slots.iter().position(Option::is_none);
        let fainted = || {
            slots
                .iter()
                .position(|s| s.is_some_and(|j| self.team[j].fainted))
        };
        if let Some(slot) = free.or_else(fainted) {
            slots[slot] = Some(i);
        }
    }

    fn withdraw(&mut self, name: &str) {
        if let Some(i) = self.find(name) {
            self.team[i].stages.clear();
            self.team[i].override_type = None;
            for slot in self.active.iter_mut().filter(|s| **s == Some(i)) {
                *slot = None;
            }
        }
    }

    fn break_illusion(&mut self, name: &str, slots: u8) {
        let i = self.reveal(name);
        let active = &mut self.active[..usize::from(slots)];
        if active.contains(&Some(i)) {
            return;
        }
        let slot = self
            .last_hit
            .and_then(|h| active.iter().position(|s| *s == Some(h)))
            .or_else(|| (active.len() == 1).then_some(0))
            .or_else(|| active.iter().position(Option::is_none))
            .or_else(|| {
                active
                    .iter()
                    .position(|s| s.is_some_and(|j| self.team[j].fainted))
            })
            .or_else(|| active.iter().rposition(Option::is_some));
        if let Some(slot) = slot {
            if let Some(old) = active[slot]
                && old != i
            {
                let stages = std::mem::take(&mut self.team[old].stages);
                let status = self.team[old].status.take();
                self.team[i].stages = stages;
                if status.is_some() {
                    self.team[i].status = status;
                }
            }
            active[slot] = Some(i);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Field {
    pub weather: Option<Weather>,
    pub terrain: Option<Terrain>,
    pub trick_room: bool,
    /// The turn each effect began, for how many turns are left.
    pub weather_since: u16,
    pub terrain_since: u16,
    pub trick_room_since: u16,
    /// `(side, species)` that most recently started weather / terrain, for extender items.
    pub weather_setter: Option<(Side, String)>,
    pub terrain_setter: Option<(Side, String)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BattleState {
    pub format: Option<Format>,
    pub turn: u16,
    pub own: SideState,
    pub opponent: SideState,
    pub field: Field,
    pub ended: bool,
    pub outcome: Option<Outcome>,
    /// Most recent `(side, name)` that switched in or used a move (to attribute weather/terrain setters).
    pub last_actor: Option<(Side, String)>,
}

/// How long field effects last, counting the turn they began: (usual, with
/// the item that extends it).
pub mod lasts {
    pub const WEATHER: (u16, u16) = (5, 8);
    pub const TERRAIN: (u16, u16) = (5, 8);
    pub const SCREEN: (u16, u16) = (5, 8);
    pub const TAILWIND: (u16, u16) = (4, 4);
    pub const TRICK_ROOM: (u16, u16) = (5, 5);
}

impl BattleState {
    /// Turns left for an effect that began on `since` and lasts `lasts`,
    /// counting the current turn. One that has outlasted the usual length was
    /// extended by an item, so the longer length is used.
    pub fn turns_left(&self, since: u16, lasts: (u16, u16)) -> u16 {
        // Effects set up before the first turn count from turn 1.
        let used = self.turn.saturating_sub(since.max(1));
        if used < lasts.0 {
            lasts.0 - used
        } else {
            lasts.1.saturating_sub(used).max(1)
        }
    }

    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a Event>) -> Self {
        let mut state = BattleState::default();
        for event in events {
            state.apply(event);
        }
        state
    }

    pub fn side(&self, side: Side) -> &SideState {
        match side {
            Side::Own => &self.own,
            Side::Opponent => &self.opponent,
        }
    }

    pub fn side_mut(&mut self, side: Side) -> &mut SideState {
        match side {
            Side::Own => &mut self.own,
            Side::Opponent => &mut self.opponent,
        }
    }

    /// A battler's current state, if it is known.
    pub fn mon(&self, side: Side, name: &str) -> Option<&MonState> {
        let s = self.side(side);
        s.find(name).map(|i| &s.team[i])
    }

    fn mon_mut(&mut self, mon: &Mon) -> &mut MonState {
        let side = self.side_mut(mon.side);
        if let Some(i) = side.find(&mon.name) {
            return &mut side.team[i];
        }
        if mon.name.trim().is_empty() {
            // Unread and more than one on the field: which one is unknown,
            // so the update goes nowhere.
            side.unread = MonState::default();
            return &mut side.unread;
        }
        let i = side.find_or_add(&mon.name);
        &mut side.team[i]
    }

    fn slots(&self) -> u8 {
        self.format.unwrap_or(Format::Singles).active_slots()
    }

    pub fn apply(&mut self, event: &Event) {
        self.turn = self.turn.max(event.turn);
        match &event.kind {
            EventKind::Preview { format, opponents } => {
                self.format = Some(*format);
                for name in opponents.iter().flatten() {
                    self.opponent.add_previewed(name);
                }
                self.opponent.unrecognised = opponents.iter().filter(|o| o.is_none()).count();
            }
            EventKind::OwnPreview { members } => {
                for m in members {
                    let idx = match self.own.find(&m.species) {
                        Some(i) => i,
                        None => {
                            self.own.team.push(MonState {
                                name: m.species.clone(),
                                previewed: true,
                                ..MonState::default()
                            });
                            self.own.team.len() - 1
                        }
                    };
                    let slot = &mut self.own.team[idx];
                    slot.previewed = true;
                    if slot.item.is_none() && m.item.is_some() {
                        slot.item.clone_from(&m.item);
                    }
                    if slot.ability.is_none() && m.ability.is_some() {
                        slot.ability.clone_from(&m.ability);
                    }
                    if slot.nature.is_none() && m.nature.is_some() {
                        slot.nature.clone_from(&m.nature);
                    }
                    if slot.sps == [0; 6] && m.sps != [0; 6] {
                        slot.sps = m.sps;
                    }
                    for mv in &m.moves {
                        if slot.moves.len() < 4
                            && !slot.moves.iter().any(|k| names::similarity(k, mv) >= 0.85)
                        {
                            slot.moves.push(mv.clone());
                        }
                    }
                }
            }
            EventKind::TurnStarted => {
                self.own.last_hit = None;
                self.opponent.last_hit = None;
            }
            EventKind::Hp { mon, hp } => {
                if let Some(side) = event.side {
                    let slots = usize::from(self.slots());
                    let s = self.side_mut(side);
                    let i = s.reveal(mon);
                    s.team[i].hp = Some(*hp);
                    // A health box only shows a battler on the field: when
                    // its switch-in wasn't read (a name the reader left out),
                    // this puts it there.
                    if !s.active.contains(&Some(i)) {
                        if slots == 1 {
                            s.active[0] = Some(i);
                        } else if let Some(free) =
                            s.active.iter_mut().take(slots).find(|a| a.is_none())
                        {
                            *free = Some(i);
                        } else if let Some(fainted) = s
                            .active
                            .iter_mut()
                            .take(slots)
                            .find(|a| a.is_some_and(|j| s.team[j].fainted))
                        {
                            *fainted = Some(i);
                        }
                    }
                }
            }
            EventKind::Identified { mon, species } => {
                if let Some(side) = event.side {
                    self.side_mut(side).identify(mon, species);
                }
            }
            EventKind::Ended { outcome } => {
                self.ended = true;
                self.outcome = self.outcome.or(*outcome);
            }
            EventKind::Message(message) => self.apply_message(message),
        }
    }

    fn apply_message(&mut self, message: &Message) {
        match message {
            Message::SentOut {
                side,
                trainer,
                mons,
            } => {
                if self.format.is_none() && mons.len() == 2 {
                    self.format = Some(Format::Doubles);
                }
                let slots = self.slots();
                let turn = self.turn;
                let s = self.side_mut(*side);
                if trainer.is_some() {
                    s.trainer.clone_from(trainer);
                }
                for name in mons {
                    s.send_out(name, slots);
                    if let Some(i) = s.find(name) {
                        s.team[i].entered_turn = turn;
                    }
                }
                if let Some(last) = mons.last() {
                    self.last_actor = Some((*side, last.clone()));
                }
            }
            Message::Withdrew { side, mon } => self.side_mut(*side).withdraw(mon),
            Message::UsedMove { mon, name } => {
                let turn = self.turn;
                self.last_actor = Some((mon.side, mon.name.clone()));
                let m = self.mon_mut(mon);
                if !m
                    .moves
                    .iter()
                    .any(|known| names::similarity(known, name) >= 0.85)
                {
                    m.moves.push(name.clone());
                    m.move_turns.push((name.clone(), turn));
                    // A move can rule out preview icons for a nickname.
                    self.side_mut(mon.side).settle();
                }
            }
            Message::Fainted { mon } => {
                let m = self.mon_mut(mon);
                m.fainted = true;
                m.hp = Some(match m.hp {
                    Some(Hp::Exact { max, .. }) => Hp::Exact { current: 0, max },
                    _ => Hp::Percent(0),
                });
                m.stages.clear();
                m.override_type = None;
            }
            Message::StatChange { mon, stats, stages } => {
                for name in crate::message::split_names(&mon.name) {
                    let m = self.mon_mut(&Mon {
                        side: mon.side,
                        name,
                    });
                    for stat in stats {
                        let stage = m.stages.entry(stat.clone()).or_default();
                        *stage = (*stage + stages).clamp(-6, 6);
                    }
                }
            }
            Message::MegaEvolved { mon, form } => self.mon_mut(mon).mega = Some(form.clone()),
            Message::MegaReacting { mon, item, .. } => {
                self.mon_mut(mon).item = Some(item.clone());
            }
            Message::ItemUsed { mon, item } => {
                let m = self.mon_mut(mon);
                m.item = Some(item.clone());
                // A Focus Sash only ever acts by leaving 1 HP. The health box is
                // hidden while messages show, so this lands before it can be read.
                if names::normalize(item) == names::normalize("Focus Sash") {
                    m.hp = Some(match m.hp {
                        Some(Hp::Exact { max, .. }) => Hp::Exact { current: 1, max },
                        _ => Hp::Percent(1),
                    });
                }
            }
            Message::StatusInflicted { mon, status } => {
                // Confusion sits alongside a main status and ends on switching.
                if *status != Status::Confusion {
                    self.mon_mut(mon).status = Some(*status);
                }
                if let Some(i) = self.side(mon.side).find(&mon.name) {
                    self.side_mut(mon.side).last_hit = Some(i);
                }
            }
            Message::CuredStatus { mon, status } => {
                let m = self.mon_mut(mon);
                if m.status == Some(*status) {
                    m.status = None;
                }
            }
            Message::StatusDamage { mon, status } => {
                if let Some(status) = status
                    && *status != Status::Confusion
                {
                    let m = self.mon_mut(mon);
                    if m.status.is_none() {
                        m.status = Some(*status);
                    }
                }
            }
            Message::WeatherStarted(w) => {
                self.field.weather = Some(*w);
                self.field.weather_since = self.turn;
                self.field.weather_setter = self.last_actor.clone();
            }
            Message::TerrainStarted(t) => {
                self.field.terrain = Some(*t);
                self.field.terrain_since = self.turn;
                self.field.terrain_setter = self.last_actor.clone();
            }
            Message::WeatherEnded => {
                self.field.weather = None;
                self.field.weather_setter = None;
            }
            Message::TerrainEnded => {
                self.field.terrain = None;
                self.field.terrain_setter = None;
            }
            Message::Tailwind { side } => {
                let turn = self.turn;
                let s = self.side_mut(*side);
                s.tailwind = true;
                s.tailwind_since = turn;
            }
            Message::TailwindEnded { side } => self.side_mut(*side).tailwind = false,
            Message::TrickRoom { .. } => {
                self.field.trick_room = !self.field.trick_room;
                self.field.trick_room_since = self.turn;
            }
            Message::TrickRoomEnded => self.field.trick_room = false,
            Message::Screen { side, screen } => {
                let turn = self.turn;
                let s = self.side_mut(*side);
                s.screens.retain(|(k, _)| k != screen);
                s.screens.push((*screen, turn));
            }
            Message::ScreenEnded { side, screen } => {
                self.side_mut(*side).screens.retain(|(k, _)| k != screen)
            }
            Message::Won { opponent } => {
                self.opponent
                    .trainer
                    .get_or_insert_with(|| opponent.clone());
                self.ended = true;
                self.outcome = Some(Outcome::Won);
            }
            Message::Lost { opponent } => {
                self.opponent
                    .trainer
                    .get_or_insert_with(|| opponent.clone());
                self.ended = true;
                self.outcome = Some(Outcome::Lost);
            }
            Message::TypeChanged { mon, new_type } => {
                self.mon_mut(mon).override_type = Some(new_type.clone());
            }
            Message::IllusionBroke { mon } => {
                let slots = self.slots();
                self.side_mut(mon.side).break_illusion(&mon.name, slots);
            }
            Message::Effective {
                target: Some(mon), ..
            }
            | Message::CriticalHit { target: Some(mon) }
            | Message::LostHp { mon } => {
                if let Some(i) = self.side(mon.side).find(&mon.name) {
                    self.side_mut(mon.side).last_hit = Some(i);
                }
            }
            Message::Effective { target: None, .. }
            | Message::CriticalHit { target: None }
            | Message::HitTimes { .. }
            | Message::Recoil { .. }
            | Message::Flinched { .. }
            | Message::Protected { .. }
            | Message::EnergyDrained { .. }
            | Message::HpRestored { .. }
            | Message::WeatherDamage { .. }
            | Message::FlashFire { .. }
            | Message::Commander { .. }
            | Message::MoveFailed { .. }
            | Message::SealedMoves { .. }
            | Message::ChoiceLocked { .. }
            | Message::MenuNotice(_)
            | Message::CannotMove { .. }
            | Message::MoveEffect { .. }
            | Message::Hazard { .. }
            | Message::HazardDamage { .. }
            | Message::FieldCleared
            | Message::TimeOut
            | Message::Forfeit
            | Message::AutoChosen
            | Message::Unknown(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::parse;

    fn message(turn: u16, text: &str) -> Event {
        Event {
            turn,
            time_ms: 0,
            side: None,
            kind: EventKind::Message(parse(text)),
            raw: Some(text.into()),
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        }
    }

    fn hp(turn: u16, side: Side, mon: &str, hp: Hp) -> Event {
        Event {
            turn,
            time_ms: 0,
            side: Some(side),
            kind: EventKind::Hp {
                mon: mon.into(),
                hp,
            },
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: Some(hp),
        }
    }

    #[test]
    fn field_effects_count_down_and_end() {
        let turn = |t: u16| Event {
            turn: t,
            time_ms: 0,
            side: None,
            kind: EventKind::TurnStarted,
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        };
        let mut events = vec![
            message(0, "Rin sent out Pelipper!"),
            message(0, "It started to rain!"),
            turn(1),
            message(1, "The tailwind blew from behind the opposing team!"),
            message(1, "Reflect made your team stronger against physical moves!"),
            turn(2),
        ];
        let s = BattleState::from_events(&events);
        assert_eq!(s.turns_left(s.field.weather_since, lasts::WEATHER), 4);
        assert_eq!(s.turns_left(s.opponent.tailwind_since, lasts::TAILWIND), 3);
        assert_eq!(s.own.screens.len(), 1);
        events.extend([
            turn(3),
            turn(4),
            turn(5),
            message(5, "The opposing team's tailwind petered out!"),
            message(5, "Your team's Reflect wore off!"),
            turn(6),
        ]);
        let s = BattleState::from_events(&events);
        assert!(!s.opponent.tailwind && s.own.screens.is_empty());
        // Rain from turn 1 should have ended after turn 5: Damp Rock.
        assert_eq!(s.turns_left(s.field.weather_since, lasts::WEATHER), 3);
        events.push(message(6, "The rain stopped."));
        assert!(BattleState::from_events(&events).field.weather.is_none());
    }

    #[test]
    fn a_focus_sash_leaves_one_hp() {
        let events = [
            message(0, "Rin sent out Sneasler!"),
            message(0, "Go! Pawmot!"),
            hp(
                0,
                Side::Own,
                "Pawmot",
                Hp::Exact {
                    current: 147,
                    max: 147,
                },
            ),
            message(1, "The opposing Sneasler hung on using its Focus Sash!"),
            message(1, "Pawmot hung on using its Focus Sash!"),
        ];
        let state = BattleState::from_events(&events);
        assert_eq!(
            state.mon(Side::Opponent, "Sneasler").unwrap().hp,
            Some(Hp::Percent(1))
        );
        assert_eq!(
            state.mon(Side::Own, "Pawmot").unwrap().hp,
            Some(Hp::Exact {
                current: 1,
                max: 147
            })
        );
        assert_eq!(
            state
                .mon(Side::Opponent, "Sneasler")
                .unwrap()
                .item
                .as_deref(),
            Some("Focus Sash")
        );
    }

    #[test]
    fn nicknames_and_other_languages_find_their_preview_icon() {
        // Neither Garchomp nor Kingambit could know Hydro Pump.
        names::set_move_check(Box::new(|species, mv| {
            (mv == "Hydro Pump" && ["garchomp", "kingambit"].contains(&species)).then_some(false)
        }));
        let preview = Event {
            kind: EventKind::Preview {
                format: Format::Singles,
                opponents: vec![
                    Some("garchomp".into()),
                    Some("rotom-wash".into()),
                    Some("kingambit".into()),
                ],
            },
            ..message(0, "")
        };
        let events = [
            preview,
            message(0, "Teo sent out Sparky!"),
            message(1, "The opposing Sparky used Hydro Pump!"),
            message(1, "The opposing Sparky fainted!"),
            message(1, "Teo sent out ドドゲザン!"),
            hp(2, Side::Opponent, "ドドゲザン", Hp::Percent(60)),
            message(2, "The opposing ドドゲザン fainted!"),
            message(2, "Teo sent out Chompy!"),
        ];
        let s = BattleState::from_events(&events);
        assert_eq!(s.opponent.team.len(), 3, "{:?}", s.opponent.team);
        let sparky = s.mon(Side::Opponent, "Sparky").unwrap();
        assert_eq!(
            sparky.name, "rotom-wash",
            "the only one that knows Hydro Pump"
        );
        assert_eq!(sparky.nickname.as_deref(), Some("Sparky"));
        assert!(sparky.fainted && sparky.moves == ["Hydro Pump"]);
        let gambit = s.mon(Side::Opponent, "ドドゲザン").unwrap();
        assert_eq!(gambit.name, "kingambit");
        assert_eq!(gambit.hp, Some(Hp::Percent(0)));
        let chompy = s.mon(Side::Opponent, "Chompy").unwrap();
        assert_eq!(chompy.name, "garchomp", "the last one left");
        assert_eq!(s.opponent.active[0], s.opponent.find("Chompy"));
    }

    #[test]
    fn names_the_reader_left_out_go_to_the_battler_on_the_field() {
        // The main reader drops Korean: the switch-in and the move lose the
        // name, but the health box, read by the Korean reader, has it.
        let events = [
            message(1, "Teo sent out !"),
            hp(1, Side::Opponent, "피카츄", Hp::Percent(80)),
            message(1, "The opposing  used Thunderbolt!"),
        ];
        let s = BattleState::from_events(&events);
        assert_eq!(s.opponent.team.len(), 1, "{:?}", s.opponent.team);
        assert_eq!(s.opponent.team[0].moves, ["Thunderbolt"]);
        assert!(s.own.team.is_empty(), "{:?}", s.own.team);
    }

    #[test]
    fn the_health_box_picture_beats_the_name() {
        let preview = Event {
            kind: EventKind::Preview {
                format: Format::Singles,
                opponents: vec![Some("charizard".into()), Some("pikachu".into())],
            },
            ..message(0, "")
        };
        let identified = |turn, side, mon: &str, species: &str| Event {
            side: Some(side),
            kind: EventKind::Identified {
                mon: mon.into(),
                species: species.into(),
            },
            ..message(turn, "")
        };
        let events = [
            preview,
            // A Charizard nicknamed after the Pikachu on the same team.
            message(0, "Teo sent out Pikachu!"),
            hp(0, Side::Opponent, "Pikachu", Hp::Percent(100)),
            identified(0, Side::Opponent, "Pikachu", "charizard"),
            message(1, "The opposing Pikachu used Flamethrower!"),
            // Your own nicknamed battler, with no preview icons on your side.
            message(1, "Go! Sir Bubbles!"),
            identified(1, Side::Own, "Sir Bubbles", "Primarina"),
            message(1, "Sir Bubbles used Moonblast!"),
        ];
        let s = BattleState::from_events(&events);
        let zard = s.mon(Side::Opponent, "Pikachu").unwrap();
        assert_eq!(zard.name, "charizard");
        assert_eq!(zard.nickname.as_deref(), Some("Pikachu"));
        assert_eq!(zard.moves, ["Flamethrower"]);
        assert_eq!(zard.hp, Some(Hp::Percent(100)));
        assert_eq!(
            s.opponent.active[0],
            s.opponent.team.iter().position(|m| m.name == "charizard")
        );
        let pika = s
            .opponent
            .team
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case("pikachu"))
            .unwrap();
        assert!(
            !pika.seen && pika.moves.is_empty(),
            "the real Pikachu hasn't been out"
        );
        assert_eq!(s.opponent.team.len(), 2);
        let mine = s.mon(Side::Own, "Sir Bubbles").unwrap();
        assert_eq!(mine.name, "Primarina");
        assert_eq!(mine.moves, ["Moonblast"]);
        assert_eq!(s.own.team.len(), 1);
    }

    #[test]
    fn identify_never_collapses_two_active_doubles_partners_into_one_mon() {
        let preview = Event {
            kind: EventKind::Preview {
                format: Format::Doubles,
                opponents: vec![Some("lucario".into()), Some("incineroar".into())],
            },
            ..message(0, "")
        };
        let identified = |turn, side, mon: &str, species: &str| Event {
            side: Some(side),
            kind: EventKind::Identified {
                mon: mon.into(),
                species: species.into(),
            },
            ..message(turn, "")
        };
        let events = [
            preview,
            message(0, "Kaito sent out Lucario and Incineroar!"),
            identified(0, Side::Opponent, "Lucario", "lucario"),
            // Bad HUD portrait misread on the second active slot must not merge
            // Incineroar into already-active Lucario.
            identified(0, Side::Opponent, "Incineroar", "lucario"),
            message(0, "The opposing Incineroar's Attack fell!"),
            message(1, "The opposing Incineroar used Darkest Lariat!"),
        ];
        let s = BattleState::from_events(&events);
        assert_ne!(s.opponent.active[0], s.opponent.active[1]);
        let lucario = s.mon(Side::Opponent, "Lucario").unwrap();
        let incin = s.mon(Side::Opponent, "Incineroar").unwrap();
        assert_eq!(lucario.stages.get("Attack"), None);
        assert_eq!(lucario.nickname, None);
        assert_eq!(incin.stages.get("Attack"), Some(&-1));
        assert_eq!(incin.moves, ["Darkest Lariat"]);
    }

    #[test]
    fn a_singles_battle() {
        let preview = Event {
            kind: EventKind::Preview {
                format: Format::Singles,
                opponents: vec![Some("aggron".into()), None, Some("basculegion".into())],
            },
            ..message(0, "")
        };
        let events = [
            preview,
            message(0, "Teo sent out Aggron!"),
            message(0, "Go! Latias!"),
            hp(
                0,
                Side::Own,
                "Latias",
                Hp::Exact {
                    current: 187,
                    max: 187,
                },
            ),
            message(1, "Latias used Calm Mind!"),
            message(1, "Latias's Sp. Atk and Sp. Def rose!"),
            message(1, "The opposing Aggron used Metal Burst!"),
            message(2, "Latias used Calm Mind!"),
            message(2, "Latias's Sp. Atk and Sp. Def rose!"),
            hp(2, Side::Opponent, "Aggron", Hp::Percent(50)),
            message(3, "Latias used Aura Sphere!"),
            message(3, "The opposing Aggron fainted!"),
            message(3, "Teo sent out Basculegion!"),
            message(4, "Latias fainted!"),
            message(4, "Go! Dragapult!"),
            message(5, "You defeated Teo!"),
        ];
        let s = BattleState::from_events(&events);
        assert_eq!(s.turn, 5);
        assert_eq!(s.outcome, Some(Outcome::Won));
        assert_eq!(s.opponent.trainer.as_deref(), Some("Teo"));
        let latias = s.mon(Side::Own, "Latias").unwrap();
        assert_eq!(latias.moves, ["Calm Mind", "Aura Sphere"]);
        assert!(latias.fainted && latias.stages.is_empty());
        assert_eq!(
            latias.hp,
            Some(Hp::Exact {
                current: 0,
                max: 187
            })
        );
        let aggron = s.mon(Side::Opponent, "Aggron").unwrap();
        assert!(aggron.fainted && aggron.seen);
        assert_eq!(aggron.name, "Aggron");
        // Two preview icons plus nothing new: Basculegion took its icon's place.
        assert_eq!(s.opponent.team.len(), 2);
        assert_eq!(s.opponent.active[0], s.opponent.find("Basculegion"));
        assert_eq!(s.own.active[0], s.own.find("Dragapult"));
    }

    #[test]
    fn doubles_slots_and_stages() {
        let preview = Event {
            kind: EventKind::Preview {
                format: Format::Doubles,
                opponents: vec![],
            },
            ..message(0, "")
        };
        let events = [
            preview,
            message(0, "Noel sent out Latios and Armarouge!"),
            message(0, "Go! Garchomp and Greninja!"),
            message(1, "The opposing Latios's Sp. Atk rose sharply!"),
            message(1, "Garchomp fainted!"),
            message(1, "Go! Pawmot!"),
            message(2, "Come back, Greninja!"),
            message(2, "Go! Maushold!"),
            message(2, "It started to rain!"),
        ];
        let s = BattleState::from_events(&events);
        let names = |side: &SideState| -> Vec<String> {
            side.active
                .iter()
                .map(|i| i.map(|i| side.team[i].name.clone()).unwrap_or_default())
                .collect()
        };
        assert_eq!(names(&s.opponent), ["Latios", "Armarouge"]);
        assert_eq!(names(&s.own), ["Pawmot", "Maushold"]);
        let latios = s.mon(Side::Opponent, "Latios").unwrap();
        assert_eq!(latios.stages.get("Sp. Atk"), Some(&2));
        assert_eq!(s.field.weather, Some(Weather::Rain));
    }

    #[test]
    fn regional_form_preserved_on_switch_in_and_midbattle_upgrade() {
        let preview = Event {
            kind: EventKind::Preview {
                format: Format::Doubles,
                opponents: vec![
                    Some("regice".into()),
                    Some("ninetales-alola".into()),
                    Some("zoroark-hisui".into()),
                ],
            },
            ..message(0, "")
        };
        let events = [
            preview,
            message(0, "Noel sent out Regice and Ninetales!"),
            hp(1, Side::Opponent, "Ninetales", Hp::Percent(4)),
            message(1, "Noel withdrew Ninetales!"),
            message(1, "Noel sent out Zoroark!"),
            hp(1, Side::Opponent, "Zoroark", Hp::Percent(21)),
        ];
        let s = BattleState::from_events(&events);
        assert_eq!(s.opponent.team.len(), 3);
        let regice = s.mon(Side::Opponent, "Regice").unwrap();
        assert_eq!(regice.name, "Regice");
        let ninetales = s.mon(Side::Opponent, "Ninetales").unwrap();
        assert_eq!(ninetales.name, "ninetales-alola");
        assert_eq!(ninetales.hp, Some(Hp::Percent(4)));
        let zoroark = s.mon(Side::Opponent, "Zoroark").unwrap();
        assert_eq!(zoroark.name, "zoroark-hisui");
        assert_eq!(zoroark.hp, Some(Hp::Percent(21)));

        // Mid-battle without preview: portrait upgrades bare "Ninetales" to
        // "ninetales-alola", while a Mega portrait leaves base "Slowbro" intact.
        let mid = [
            message(0, "Noel sent out Ninetales and Slowbro!"),
            Event {
                side: Some(Side::Opponent),
                kind: EventKind::Identified {
                    mon: "Ninetales".into(),
                    species: "ninetales-alola".into(),
                },
                ..message(1, "")
            },
            Event {
                side: Some(Side::Opponent),
                kind: EventKind::Identified {
                    mon: "Slowbro".into(),
                    species: "slowbro-mega".into(),
                },
                ..message(1, "")
            },
        ];
        let s2 = BattleState::from_events(&mid);
        assert_eq!(
            s2.mon(Side::Opponent, "Ninetales").unwrap().name,
            "ninetales-alola"
        );
        assert_eq!(s2.mon(Side::Opponent, "Slowbro").unwrap().name, "Slowbro");
    }

    #[test]
    fn illusion_broke_replaces_disguised_slot_in_doubles() {
        let preview = Event {
            kind: EventKind::Preview {
                format: Format::Doubles,
                opponents: vec![
                    Some("zoroark-hisui".into()),
                    Some("sylveon".into()),
                    Some("whimsicott".into()),
                    Some("sharpedo".into()),
                ],
            },
            ..message(0, "")
        };
        let events = [
            preview,
            message(0, "Noel sent out Shark Zaddy and WHATDOESHEDO!"),
            Event {
                side: Some(Side::Opponent),
                kind: EventKind::Identified {
                    mon: "Shark Zaddy".into(),
                    species: "sharpedo".into(),
                },
                ..message(0, "")
            },
            Event {
                side: Some(Side::Opponent),
                kind: EventKind::Identified {
                    mon: "WHATDOESHEDO".into(),
                    species: "whimsicott".into(),
                },
                ..message(0, "")
            },
            message(1, "The opposing WHATDOESHEDO was frozen solid!"),
            message(1, "The opposing Zoroark's illusion wore off!"),
            message(2, "Noel withdrew Zoroark!"),
            message(2, "Noel sent out Jane Hyper!"),
            Event {
                side: Some(Side::Opponent),
                kind: EventKind::Identified {
                    mon: "Jane Hyper".into(),
                    species: "sylveon".into(),
                },
                ..message(2, "")
            },
        ];
        let s = BattleState::from_events(&events);
        let active: Vec<&str> = s
            .opponent
            .active
            .iter()
            .flatten()
            .map(|&i| s.opponent.team[i].name.as_str())
            .collect();
        assert_eq!(active, ["sharpedo", "sylveon"]);
        assert_eq!(
            s.mon(Side::Opponent, "Zoroark").unwrap().status,
            Some(Status::Freeze)
        );
        assert_eq!(s.mon(Side::Opponent, "Whimsicott").unwrap().status, None);
    }
}
