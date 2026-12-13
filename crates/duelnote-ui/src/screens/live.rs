//! The live battle screen: you on the left, the spine in the middle, them on the right.
//! The arrangement follows the window width (see layout.md).

use std::{
    rc::Rc,
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder,
    *,
};

use gpui_component::scroll::ScrollableElement;

use crate::{
    assets::Icon,
    components::*,
    model::{
        Backend, BattleResult, BattlerData, BenchData, HealthData, KnownData, LineSide, LiveData,
        LiveLine, LivePanel, LiveSpeedData, LiveTurn, LiveUpdate, OptionData, PreviewData,
        RevealedMoveData, SideData, SourceKind, TagTone, TargetData, ThreatData, WaitingData,
    },
    theme::{
        color,
        layout::{self, Breakpoint},
        radius, space, text,
    },
};

/// Sections that can close in Narrow.
#[derive(Clone, Copy, Debug, Default)]
struct Open {
    log: bool,
    watch: bool,
    known: bool,
}

pub struct LiveView {
    /// Bumped to replay the arrival animations.
    epoch: u64,
    open: Open,
    /// The battle being watched; the waiting page is shown until one arrives.
    data: Option<LiveData>,
    status: Option<(bool, String)>,
    /// The finished battle on screen is in history.
    saved: bool,
    /// The saved battle's id, for its review.
    saved_id: Option<i64>,
    on_review: Option<OpenBattle>,
    listening: Option<Task<()>>,
    /// Show the sample battle instead of waiting (`DUELNOTE_DEMO=live`).
    demo: bool,
    waiting: WaitingData,
    /// Team preview, until the battle starts.
    preview: Option<PreviewData>,
    speed_mode: SpeedMode,
    /// In doubles, which of your battlers the options are for.
    choosing: usize,
    /// Picks `choosing`; set on each render, where the view's context is at hand.
    chooser: Choose,
    backend: Option<Rc<dyn Backend>>,
    /// Answers "Which one is <nickname>?"; set on each render.
    asker: Asker,
    /// What a species search in progress will name.
    searching: Option<SearchFor>,
    /// For the search demo: text to type into the search on first render.
    demo_search: Option<String>,
    search: Option<Entity<InputState>>,
    _search_changes: Option<Subscription>,
    /// Every species, most used first, for the search.
    species: Option<Rc<Vec<(String, String)>>>,
    /// Text filter for the vertical multi-team match picker modal (when 4+ teams tie).
    picker_search: Option<Entity<InputState>>,
    _picker_changes: Option<Subscription>,
    /// Show the vertical team picker modal during an active battle when opened from the banner.
    battle_picker_open: bool,
    /// Show every threat in `Watch for` instead of only the top 3.
    show_all_threats: bool,
    on_paste_team: Option<Callback>,
}

impl LiveView {
    pub fn new() -> Self {
        Self {
            epoch: 0,
            open: Open::default(),
            data: None,
            status: None,
            saved: false,
            saved_id: None,
            on_review: None,
            listening: None,
            demo: false,
            waiting: WaitingData::default(),
            preview: None,
            speed_mode: SpeedMode::Normal,
            choosing: 0,
            chooser: Rc::new(|_, _, _| {}),
            backend: None,
            asker: Asker::default(),
            searching: None,
            demo_search: None,
            search: None,
            _search_changes: None,
            species: None,
            picker_search: None,
            _picker_changes: None,
            battle_picker_open: false,
            show_all_threats: false,
            on_paste_team: None,
        }
    }

    /// Waiting screen with no team set up yet, for screenshots.
    pub fn demo_waiting() -> Self {
        let mut s = Self::new();
        s.status = Some((true, "Phone connected".into()));
        s
    }

    /// A battle where nothing has been read yet, for screenshots.
    pub fn demo_empty() -> Self {
        Self {
            data: Some(LiveData {
                turn: 1,
                ..demo_data()
            })
            .map(|mut d| {
                d.you = SideData::default();
                d.them = SideData::default();
                d.log.clear();
                d.field.clear();
                d.panel = None;
                d.panels.clear();
                d.known = None;
                d
            }),
            ..Self::new()
        }
    }

    /// The sample battle with nicknames: yours placed by its picture, theirs
    /// not yet, for screenshots.
    pub fn demo_nickname() -> Self {
        let mut d = demo_data();
        if let Some(b) = d.you.active.first_mut() {
            b.shown = Some("Shown as Sir Chomps".into());
        }
        if let Some(b) = d.them.active.first_mut() {
            b.name = "Sparky".into();
            b.tags.clear();
            b.shown = Some("Nickname, species not known yet".into());
            b.ask = Some(crate::model::AskData {
                theirs: true,
                shown: "Sparky".into(),
                choices: vec![
                    ("rotom-wash".into(), "Rotom-Wash".into()),
                    ("raichu".into(), "Raichu".into()),
                    ("kingambit".into(), "Kingambit".into()),
                ],
            });
        }
        Self {
            data: Some(d),
            demo: true,
            ..Self::new()
        }
    }

    /// The nickname demo with the search open and a few letters typed.
    pub fn demo_search() -> Self {
        Self {
            demo_search: Some("ro".into()),
            ..Self::demo_nickname()
        }
    }

    /// The sample battle, for screenshots.
    pub fn demo() -> Self {
        Self {
            demo: true,
            ..Self::new()
        }
    }

    /// Sample doubles battle, for screenshots (`DUELNOTE_DEMO=live:doubles`).
    pub fn demo_doubles() -> Self {
        Self {
            data: Some(demo_doubles_data()),
            ..Self::new()
        }
    }

    /// Sample team preview, for screenshots (`DUELNOTE_DEMO=preview`).
    pub fn demo_preview() -> Self {
        Self {
            preview: Some(demo_preview_data()),
            ..Self::new()
        }
    }

    /// What to show while waiting comes from here.
    pub fn backend(mut self, backend: Rc<dyn Backend>) -> Self {
        self.waiting = backend.waiting();
        self.backend = Some(backend);
        self
    }

    /// Post-battle actions under the finished dial: "Review this battle" (when
    /// saved) and "Ready for next battle" to clear the finished view back to
    /// waiting.
    fn post_battle_actions(&self, data: &LiveData, cx: &mut Context<Self>) -> Option<Div> {
        data.result?;
        let clear = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.data = None;
            this.saved = false;
            this.saved_id = None;
            this.choosing = 0;
            cx.notify();
        });
        let review = self
            .saved_id
            .filter(|_| self.saved)
            .zip(self.on_review.clone())
            .map(|(id, open)| {
                let clear_after =
                    cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                        this.data = None;
                        this.saved = false;
                        this.saved_id = None;
                        this.choosing = 0;
                        open(id, window, cx);
                        cx.notify();
                    });
                Button::new("review-this", "Review this battle")
                    .primary()
                    .compact()
                    .on_click(clear_after)
            });
        let note = if self.saved {
            "Saved to History. Start a new battle anytime, or clear this view."
        } else {
            "Start a new battle anytime, or clear this view."
        };
        Some(
            div()
                .w_full()
                .max_w(space::SPINE_WIDTH)
                .mt(space::S2)
                .px(space::S6)
                .py(space::S5)
                .rounded(radius::THREAT)
                .bg(color::VEIL)
                .flex()
                .flex_col()
                .items_center()
                .gap(space::S3)
                .child(
                    div()
                        .text_center()
                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                        .child(note),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(space::S2)
                        .children(review)
                        .child(
                            Button::new("ready-next", "Ready for next battle")
                                .compact()
                                .on_click(clear),
                        ),
                ),
        )
    }

    /// Opens a saved battle's review.
    pub fn on_review(&mut self, f: impl Fn(i64, &mut Window, &mut App) + 'static) {
        self.on_review = Some(Rc::new(f));
    }

    /// Called from the waiting page's "Paste a team".
    pub fn on_paste_team(&mut self, f: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_paste_team = Some(Rc::new(f));
    }

    /// Reads the waiting page's facts again (after Teams or Settings changed).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = &self.backend {
            self.waiting = b.waiting();
            cx.notify();
        }
    }

    /// Takes updates from the watcher. Only the newest battle reading in each
    /// batch is drawn; the rest are already out of date.
    pub fn listen(&mut self, updates: Receiver<LiveUpdate>, cx: &mut Context<Self>) {
        self.listening = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let mut batch: Vec<LiveUpdate> = Vec::new();
                loop {
                    match updates.try_recv() {
                        Ok(LiveUpdate::Battle(b)) => {
                            batch.retain(|u| !matches!(u, LiveUpdate::Battle(_)));
                            batch.push(LiveUpdate::Battle(b));
                        }
                        Ok(other) => batch.push(other),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                let alive = this
                    .update(cx, |this, cx| {
                        for u in batch {
                            this.update(u, cx);
                        }
                    })
                    .is_ok();
                if !alive {
                    return;
                }
            }
        }));
    }

    pub fn update(&mut self, update: LiveUpdate, cx: &mut Context<Self>) {
        match update {
            LiveUpdate::Status { ok, text } => self.status = Some((ok, text)),
            LiveUpdate::Preview(p) => {
                if self.preview.is_none() {
                    self.epoch += 1;
                }
                self.preview = Some(*p);
                self.data = None;
                self.saved = false;
                self.saved_id = None;
                self.choosing = 0;
            }
            LiveUpdate::Battle(data) => {
                if self.data.is_none() {
                    self.epoch += 1;
                }
                self.preview = None;
                if data.result.is_none() {
                    self.saved = false;
                }
                self.data = Some(*data);
            }
            LiveUpdate::Saved(id) => {
                self.saved = true;
                self.saved_id = Some(id);
                if let Some(b) = &self.backend {
                    self.waiting = b.waiting();
                }
            }
        }
        cx.notify();
    }

    fn shown(&self) -> Option<(LiveData, bool)> {
        match &self.data {
            Some(d) => {
                let mut d = d.clone();
                d.chosen = self.choosing.min(d.you.active.len().saturating_sub(1));
                if let Some(p) = d.panels.get(d.chosen) {
                    d.panel = p.clone();
                }
                if let Some(moves) = d.your_moves_by_slot.get(d.chosen) {
                    d.your_moves = moves.clone();
                }
                Some((d, false))
            }
            None if self.demo => Some((demo_data(), true)),
            None => None,
        }
    }

    fn make_asker(&mut self, cx: &mut Context<Self>) -> Asker {
        let pick = cx.listener(|this: &mut Self, a: &(bool, String, String), _, cx| {
            if let Some(b) = &this.backend {
                b.name_battler(a.0, &a.1, &a.2);
            }
            this.searching = None;
            cx.notify();
        });
        let other = cx.listener(|this: &mut Self, a: &(bool, String), window, cx| {
            this.open_search(SearchFor::Battler(a.0, a.1.clone()), window, cx)
        });
        let close = cx.listener(|this: &mut Self, _: &(), _, cx| {
            this.searching = None;
            cx.notify();
        });
        let search = self
            .searching
            .clone()
            .zip(self.search.clone())
            .map(|(target, input)| {
                let query = input.read(cx).value().trim().to_lowercase();
                let found = self
                    .species
                    .as_deref()
                    .map(|all| search_species(all, &query))
                    .unwrap_or_default();
                (target, input, found)
            });
        Asker {
            pick: Rc::new(move |t, s, sp, w, cx| pick(&(t, s, sp), w, cx)),
            other: Rc::new(move |t, s, w, cx| other(&(t, s), w, cx)),
            close: Rc::new(move |w, cx| close(&(), w, cx)),
            search,
        }
    }

    /// Opens the search over every species for one battler.
    fn open_search(&mut self, target: SearchFor, window: &mut Window, cx: &mut Context<Self>) {
        if self.species.is_none() {
            let all = self
                .backend
                .as_ref()
                .map(|b| b.species_list())
                .unwrap_or_default();
            self.species = Some(Rc::new(all));
        }
        let input = self
            .search
            .get_or_insert_with(|| {
                cx.new(|cx| InputState::new(window, cx).placeholder("Type a species"))
            })
            .clone();
        if self._search_changes.is_none() {
            self._search_changes = Some(cx.subscribe(&input, |_, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.searching = Some(target);
        cx.notify();
    }

    fn pick(&mut self, slot: usize, species: String, cx: &mut Context<Self>) {
        self.searching = None;
        if let Some(b) = &self.backend {
            b.preview_pick(slot, &species);
        }
        if let Some(s) = self
            .preview
            .as_mut()
            .and_then(|p| p.theirs.iter_mut().find(|s| s.slot == slot))
        {
            let label = s
                .choices
                .iter()
                .find(|(v, _)| *v == species)
                .map_or(species.clone(), |(_, l)| l.clone());
            s.name = Some(label);
            s.line = "Picked by you".into();
            s.choices.clear();
        }
        cx.notify();
    }

    /// Team preview: your team on the left, theirs on the right.
    fn preview_view(&self, p: &PreviewData, cx: &mut Context<Self>) -> AnyElement {
        let recognised = p.theirs.iter().filter(|s| s.name.is_some()).count();
        let yours = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(space::S4)
            .child(SectionLabel::new("Your team").note(if p.bring.is_empty() {
                p.your_note.clone()
            } else {
                format!("Bring {}: suggested", p.bring.len())
            }))
            .children(p.yours.iter().enumerate().map(|(i, m)| {
                let name = m.title.split(" @ ").next().unwrap_or("").to_string();
                let item = m.title.split(" @ ").nth(1).unwrap_or("").to_string();
                match p.bring.iter().find(|(at, _)| *at == i) {
                    Some((_, why)) => {
                        PreviewRow::new(("your-preview", i), Side::You, Some(name), why.clone())
                            .tag("Bring", TagStyle::Bring)
                    }
                    None => PreviewRow::new(("your-preview", i), Side::You, Some(name), item),
                }
            }))
            .when(p.yours.is_empty(), |el| {
                el.child(
                    div()
                        .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                        .child("No saved team yet. Duelnote fills it in as you send them out."),
                )
            });
        let theirs = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(space::S4)
            .child(
                SectionLabel::new("Their team")
                    .note(format!("{recognised} of {} recognised", p.theirs.len()))
                    .side(Side::Them),
            )
            .children(p.theirs.iter().map(|s| {
                let slot = s.slot;
                let pick = cx.listener(move |this: &mut Self, species: &String, _, cx| {
                    this.pick(slot, species.clone(), cx)
                });
                let row = PreviewRow::new(
                    ("their-preview", slot),
                    Side::Them,
                    s.name.clone(),
                    s.line.clone(),
                )
                .choices(s.choices.clone())
                .on_pick(move |species, w, cx| pick(&species, w, cx));
                // Unnamed slots offer the full list too.
                let row = if s.name.is_some() {
                    row
                } else {
                    match &self.asker.search {
                        Some((SearchFor::Slot(n), input, found)) if *n == slot => {
                            let close = self.asker.close.clone();
                            row.search(input.clone(), found.clone(), move |w, cx| close(w, cx))
                        }
                        _ => {
                            let open = cx.listener(move |this: &mut Self, _: &(), window, cx| {
                                this.open_search(SearchFor::Slot(slot), window, cx)
                            });
                            row.on_other(move |w, cx| open(&(), w, cx))
                        }
                    }
                };
                match &s.tag {
                    Some((label, true)) => row.tag(label.clone(), TagStyle::Threat),
                    Some((label, false)) => row.tag(label.clone(), TagStyle::Note),
                    None => row,
                }
            }));
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .justify_center()
            .gap(space::S10)
            .px(layout::EDGE)
            .pt(space::S10)
            .child(yours)
            .child(
                div()
                    .id("preview-spine")
                    .w(space::SPINE_WIDTH)
                    .flex_none()
                    .overflow_y_scrollbar()
                    .pb(space::S10)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(space::S5)
                    .child(TurnDial::custom(
                        "Pick",
                        if p.doubles { "4" } else { "3" },
                        "to bring",
                        1.,
                        color::TEXT,
                    ))
                    .when(!p.speed.is_empty(), |el| {
                        let pick = cx.listener(|this: &mut Self, m: &SpeedMode, _, cx| {
                            this.speed_mode = *m;
                            cx.notify();
                        });
                        el.child(
                            SpeedPanel::new(p.speed.clone(), self.speed_mode)
                                .on_mode(move |m, w, cx| pick(&m, w, cx)),
                        )
                    })
                    .when_some(p.last_time.clone(), |el, last| {
                        el.child(LastTimeCard::new(
                            last.opponent,
                            last.when,
                            if last.won {
                                Outcome::Win
                            } else {
                                Outcome::Loss
                            },
                            last.result,
                            last.rows
                                .into_iter()
                                .map(|(a, b)| (a.into(), b.into()))
                                .collect(),
                        ))
                    }),
            )
            .child(theirs)
            .when(!p.ambiguous_teams.is_empty(), |el| {
                el.child(self.team_picker_modal(
                    &p.ambiguous_teams,
                    "Still watching opponent preview in background",
                    cx,
                ))
            })
            .into_any_element()
    }

    /// Centred vertical scrollable modal asking which saved team is being
    /// played when 2+ teams match all Pokémon and held items on screen.
    fn team_picker_modal(
        &self,
        ambiguous: &[crate::model::MatchedTeamOption],
        bg_status: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = self
            .picker_search
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let filtered: Vec<_> = ambiguous
            .iter()
            .filter(|t| {
                query.is_empty()
                    || t.name.to_lowercase().contains(&query)
                    || t.tags
                        .iter()
                        .any(|tag| tag.name.to_lowercase().contains(&query))
                    || t.members
                        .iter()
                        .flatten()
                        .any(|m| m.to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        let total = ambiguous.len();
        let mut cards = div().flex().flex_col().gap(space::S3);
        for cand in filtered {
            let tid = cand.id;
            let pick = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                if let Some(b) = &this.backend {
                    b.pick_team(tid);
                }
                if let Some(prev) = this.preview.as_mut() {
                    prev.ambiguous_teams.clear();
                }
                if let Some(d) = this.data.as_mut() {
                    d.ambiguous_teams.clear();
                }
                this.battle_picker_open = false;
                cx.notify();
            });
            let record = if cand.wins + cand.losses > 0 {
                format!("{}–{} · {}", cand.wins, cand.losses, cand.when)
            } else {
                cand.when.clone()
            };
            cards = cards.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::S3)
                    .p(space::S5)
                    .rounded(radius::OPTION)
                    .bg(color::VEIL)
                    .border_1()
                    .border_color(color::HAIR)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(space::S4)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(space::S1)
                                    .child(
                                        div()
                                            .type_style(text::TITLE, text::STRONG, color::TEXT)
                                            .truncate()
                                            .child(cand.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                            .child(record),
                                    ),
                            )
                            .child(
                                Button::new(("pick-team", tid as usize), "Use this team")
                                    .primary()
                                    .compact()
                                    .on_click(pick),
                            ),
                    )
                    .when(!cand.tags.is_empty(), |el| {
                        el.child(
                            div().flex().flex_wrap().gap(space::S2).children(
                                cand.tags
                                    .into_iter()
                                    .map(|t| team_tag_pill(t.name, &t.color)),
                            ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .gap(space::S2)
                            .children(cand.members.into_iter().map(MemberChip::new)),
                    ),
            );
        }
        div()
            .id("team-picker-scrim")
            .absolute()
            .inset_0()
            .bg(color::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            .p(space::S8)
            .child(
                div()
                    .id("team-picker-modal")
                    .w(px(540.))
                    .max_h(px(640.))
                    .p(space::S8)
                    .rounded(radius::PANEL)
                    .bg(color::DEEP)
                    .border_1()
                    .border_color(color::HAIR)
                    .flex()
                    .flex_col()
                    .gap(space::S5)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(space::S2)
                            .child(
                                div()
                                    .type_style(px(22.), text::STRONG, color::TEXT)
                                    .child("Which team are you playing?"),
                            )
                            .child(
                                div()
                                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                                    .child(format!(
                                        "{total} saved teams match these Pokémon and held items."
                                    )),
                            )
                            .child(
                                div()
                                    .self_start()
                                    .flex()
                                    .items_center()
                                    .gap(space::S2)
                                    .px(space::S3)
                                    .py(px(3.))
                                    .rounded(radius::PILL)
                                    .bg(color::OK_WASH)
                                    .border_1()
                                    .border_color(color::OK_EDGE)
                                    .child(
                                        div().size(px(7.)).rounded(radius::PILL).bg(color::HP_OK),
                                    )
                                    .child(
                                        div()
                                            .type_style(text::PILL, text::REGULAR, color::HP_OK)
                                            .child(bg_status.to_string()),
                                    ),
                            ),
                    )
                    .when_some(
                        (total >= 4).then(|| self.picker_search.clone()).flatten(),
                        |el, input| {
                            el.child(
                                div()
                                    .h(px(34.))
                                    .px(space::S5)
                                    .flex()
                                    .items_center()
                                    .rounded(radius::PILL)
                                    .bg(color::NIGHT)
                                    .border_1()
                                    .border_color(color::HAIR)
                                    .text_size(text::SECONDARY)
                                    .child(Input::new(&input).appearance(false).cleanable(true)),
                            )
                        },
                    )
                    .child(
                        div()
                            .id("team-picker-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(cards),
                    ),
            )
            .into_any_element()
    }

    /// Before a battle: what is being watched and what is ready.
    fn waiting_view(&self, cx: &mut Context<Self>) -> Div {
        let w = &self.waiting;
        let reading = self.status.as_ref().is_some_and(|s| s.0);
        let status = self.status.clone().unwrap_or_else(|| {
            let label = if self.listening.is_some() {
                "Starting"
            } else {
                "Not watching"
            };
            (false, label.into())
        });
        let place = match w.source {
            SourceKind::Phone => "on your phone",
            SourceKind::Card => "on your console",
            SourceKind::Window => "in the window you share",
            SourceKind::Recording => "in the recording",
        };
        let paste = self.on_paste_team.clone();
        let step = |n: &str, text: String| {
            div()
                .flex()
                .items_center()
                .gap(space::S5)
                .child(
                    div()
                        .size(px(26.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::PILL)
                        .bg(color::VEIL_2)
                        .type_style(text::CAPTION, text::STRONG, color::TEXT)
                        .child(n.to_string()),
                )
                .child(
                    div()
                        .type_style(text::BODY, text::REGULAR, color::TEXT)
                        .child(text),
                )
        };
        let mut col = div()
            .w(px(560.))
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S5)
            .child(waiting_ring(reading))
            .child(
                div()
                    .mt(space::S7)
                    .type_style(px(24.), text::STRONG, color::TEXT)
                    .child("Waiting for a battle"),
            )
            .child(
                div()
                    .mt(space::S3)
                    .flex()
                    .flex_col()
                    .gap(space::S4)
                    .child(step("1", format!("Start a battle {place}.")))
                    .child(step(
                        "2",
                        "Duelnote takes over at team preview: nothing to press here.".to_string(),
                    )),
            )
            .child(div().flex().items_center().gap(space::S3).map(|el| {
                if w.adb_missing {
                    el.child(status_tag(false, "adb isn't on this computer yet"))
                        .child(
                            Button::new("waiting-get-adb", "Get adb")
                                .compact()
                                .on_click(|_, window, cx| {
                                    if let Some(nav) = cx.try_global::<Navigate>().cloned() {
                                        (nav.0)(Page::Settings, window, cx);
                                    }
                                }),
                        )
                } else {
                    el.child(status_tag(status.0, status.1))
                }
            }));
        let source_icon = match w.source {
            SourceKind::Phone => Some(Icon::Phone),
            SourceKind::Card => Some(Icon::Card),
            SourceKind::Window => Some(Icon::Window),
            SourceKind::Recording => Some(Icon::Recording),
        };
        if let Some(source_icon) = source_icon.filter(|_| !w.adb_missing) {
            let look = cx
                .try_global::<ViewerStatus>()
                .map(|s| s.look.clone())
                .unwrap_or_default();
            col = col.child(
                div()
                    .mt(space::S5)
                    .w_full()
                    .child(DeviceCard::new(source_icon, look)),
            );
        }
        if !w.has_team {
            col = col.child(
                div().mt(space::S7).w_full().child(
                    NoticeCard::new(
                        "No team set up yet",
                        "Build a team, scan from the game, or paste a Showdown export. You can also just play — Duelnote tracks what it sees and estimates numbers until it knows your sets.",
                    )
                    .action(
                        Button::new("waiting-setup-team", "Set up a team")
                            .primary()
                            .compact()
                            .when_some(paste, |b, f| b.on_click(move |_, w, cx| f(w, cx))),
                    ),
                ),
            );
        }
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(col)
    }
}

impl Default for LiveView {
    fn default() -> Self {
        Self::new()
    }
}

/// How often the watcher's updates are picked up.
/// Opens a stored battle by its id.
type OpenBattle = Rc<dyn Fn(i64, &mut Window, &mut App)>;

/// A plain callback from the root.
type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

const POLL: Duration = Duration::from_millis(100);

const DEMO_SECONDS_LEFT: u32 = 17;
const DEMO_TURN_LENGTH: u32 = 45;

fn line(side: LineSide, actor: Option<&str>, text: &str) -> LiveLine {
    LiveLine {
        side,
        actor: actor.map(Into::into),
        text: text.into(),
        check: false,
    }
}

/// The battle the screen shows until a real one arrives.
fn demo_data() -> LiveData {
    use LineSide::*;
    let bench = |name: &str, percent: u8| BenchData {
        name: Some(name.into()),
        percent: Some(percent),
        fainted: false,
    };
    LiveData {
        doubles: false,
        turn: 7,
        you: SideData {
            trainer: None,
            active: vec![BattlerData {
                name: "Garchomp".into(),
                health: HealthData::Exact {
                    current: 142,
                    max: 183,
                },
                previous: Some(1.),
                tags: vec![
                    ("Life Orb".into(), TagTone::Fact),
                    ("Attack −1".into(), TagTone::Down),
                    ("Sandstorm, 3 turns".into(), TagTone::Fact),
                ],
                shown: None,
                ask: None,
                revealed_moves: vec![
                    RevealedMoveData {
                        name: "Earthquake".into(),
                        turn: 6,
                    },
                    RevealedMoveData {
                        name: "Rock Slide".into(),
                        turn: 5,
                    },
                ],
            }],
            bench: vec![
                bench("Pelipper", 64),
                bench("Archaludon", 100),
                bench("Sinistcha", 100),
            ],
        },
        them: SideData {
            trainer: Some("Mira".into()),
            active: vec![BattlerData {
                name: "Incineroar".into(),
                health: HealthData::Percent(48),
                previous: Some(0.62),
                tags: vec![
                    ("Intimidate".into(), TagTone::Fact),
                    ("Sitrus Berry?".into(), TagTone::Maybe),
                ],
                shown: None,
                ask: None,
                revealed_moves: vec![
                    RevealedMoveData {
                        name: "Fake Out".into(),
                        turn: 6,
                    },
                    RevealedMoveData {
                        name: "Flare Blitz".into(),
                        turn: 7,
                    },
                ],
            }],
            bench: vec![
                BenchData {
                    name: Some("Rillaboom".into()),
                    percent: None,
                    fainted: true,
                },
                bench("Dragapult", 31),
                BenchData {
                    name: None,
                    percent: None,
                    fainted: false,
                },
            ],
        },
        field: vec!["Sandstorm, 3 turns".into()],
        log: vec![
            LiveTurn {
                turn: 4,
                lines: vec![line(You, Some("Garchomp"), "Garchomp came in for Pelipper")],
            },
            LiveTurn {
                turn: 5,
                lines: vec![
                    line(You, Some("Garchomp"), "Rock Slide. Rillaboom lost 41%"),
                    line(Them, Some("Rillaboom"), "Rillaboom fainted"),
                ],
            },
            LiveTurn {
                turn: 6,
                lines: vec![
                    line(You, Some("Garchomp"), "Earthquake. Incineroar lost 44%"),
                    LiveLine {
                        check: true,
                        ..line(Them, Some("Incineroar"), "Fake Out? Check later")
                    },
                    line(Neither, None, "The sandstorm rages"),
                ],
            },
            LiveTurn {
                turn: 7,
                lines: vec![
                    line(Them, Some("Incineroar"), "Flare Blitz. Garchomp lost 22%"),
                    line(You, Some("Garchomp"), "Rough Skin hurt Incineroar 8%"),
                ],
            },
        ],
        known: Some(KnownData {
            name: "Incineroar".into(),
            lines: vec![
                ("Intimidate".into(), None),
                ("Sitrus Berry".into(), Some(61)),
                ("Leftovers".into(), Some(24)),
                ("Bulky spread".into(), Some(70)),
            ],
        }),
        known_all: vec![KnownData {
            name: "Incineroar".into(),
            lines: vec![
                ("Intimidate".into(), None),
                ("Sitrus Berry".into(), Some(61)),
                ("Leftovers".into(), Some(24)),
                ("Bulky spread".into(), Some(70)),
            ],
        }],
        panel: None,
        panels: Vec::new(),
        chosen: 0,
        speed_cue: None,
        speed_order: vec![
            LiveSpeedData {
                yours: true,
                name: "Garchomp".into(),
                low: 169,
                high: 169,
                tags: Vec::new(),
                maybe_scarf: false,
            },
            LiveSpeedData {
                yours: false,
                name: "Incineroar".into(),
                low: 80,
                high: 92,
                tags: Vec::new(),
                maybe_scarf: false,
            },
        ],
        your_moves: Vec::new(),
        your_moves_by_slot: Vec::new(),
        result: None,
        ambiguous_teams: Vec::new(),
    }
}

fn demo_doubles_data() -> LiveData {
    use LineSide::*;
    let kingambit_panel = LivePanel {
        name: "Kingambit".into(),
        options: vec![
            OptionData {
                name: "Kowtow Cleave".into(),
                targets: vec![
                    TargetData {
                        target: "Indeedee-F".into(),
                        low: 0.72,
                        high: 0.85,
                        health: Some(0.64),
                        knocks_out: true,
                        if_mega: None,
                    },
                    TargetData {
                        target: "Armarouge".into(),
                        low: 0.98,
                        high: 1.16,
                        health: Some(0.37),
                        knocks_out: true,
                        if_mega: None,
                    },
                ],
                verdict: "Knocks out".into(),
                idle: false,
                best: true,
            },
            OptionData {
                name: "Iron Head".into(),
                targets: vec![
                    TargetData {
                        target: "Indeedee-F".into(),
                        low: 0.35,
                        high: 0.42,
                        health: Some(0.64),
                        knocks_out: false,
                        if_mega: None,
                    },
                    TargetData {
                        target: "Armarouge".into(),
                        low: 0.24,
                        high: 0.29,
                        health: Some(0.37),
                        knocks_out: false,
                        if_mega: None,
                    },
                ],
                verdict: "Two hits to finish".into(),
                idle: false,
                best: false,
            },
            OptionData {
                name: "Sucker Punch".into(),
                targets: vec![
                    TargetData {
                        target: "Indeedee-F".into(),
                        low: 0.0,
                        high: 0.0,
                        health: Some(0.64),
                        knocks_out: false,
                        if_mega: None,
                    },
                    TargetData {
                        target: "Armarouge".into(),
                        low: 0.0,
                        high: 0.0,
                        health: Some(0.37),
                        knocks_out: false,
                        if_mega: None,
                    },
                ],
                verdict: "Blocked by Psychic Terrain".into(),
                idle: true,
                best: false,
            },
            OptionData {
                name: "Protect".into(),
                targets: Vec::new(),
                verdict: "No damage".into(),
                idle: true,
                best: false,
            },
        ],
        threats: vec![
            ThreatData {
                name: "Expanding Force".into(),
                attacker: "Armarouge".into(),
                seen: true,
                chance: 1.0,
                low: 0.56,
                high: 0.67,
            },
            ThreatData {
                name: "Armor Cannon".into(),
                attacker: "Armarouge".into(),
                seen: false,
                chance: 0.89,
                low: 0.84,
                high: 0.99,
            },
            ThreatData {
                name: "Dazzling Gleam".into(),
                attacker: "Indeedee-F".into(),
                seen: false,
                chance: 0.62,
                low: 0.14,
                high: 0.17,
            },
            ThreatData {
                name: "Psychic".into(),
                attacker: "Indeedee-F".into(),
                seen: false,
                chance: 0.54,
                low: 0.28,
                high: 0.34,
            },
        ],
    };
    let maushold_panel = LivePanel {
        name: "Maushold".into(),
        options: vec![
            OptionData {
                name: "Population Bomb".into(),
                targets: vec![
                    TargetData {
                        target: "Indeedee-F".into(),
                        low: 0.68,
                        high: 0.81,
                        health: Some(0.64),
                        knocks_out: true,
                        if_mega: None,
                    },
                    TargetData {
                        target: "Armarouge".into(),
                        low: 0.54,
                        high: 0.64,
                        health: Some(0.37),
                        knocks_out: true,
                        if_mega: Some((0.36, 0.43)),
                    },
                ],
                verdict: "Knocks out".into(),
                idle: false,
                best: true,
            },
            OptionData {
                name: "Follow Me".into(),
                targets: Vec::new(),
                verdict: "Redirects single-target moves".into(),
                idle: true,
                best: false,
            },
            OptionData {
                name: "Tidy Up".into(),
                targets: Vec::new(),
                verdict: "Boosts Atk & Spe +1".into(),
                idle: true,
                best: false,
            },
            OptionData {
                name: "Protect".into(),
                targets: Vec::new(),
                verdict: "No damage".into(),
                idle: true,
                best: false,
            },
        ],
        threats: Vec::new(),
    };
    LiveData {
        doubles: true,
        turn: 4,
        you: SideData {
            trainer: None,
            active: vec![
                BattlerData {
                    name: "Kingambit".into(),
                    health: HealthData::Exact {
                        current: 171,
                        max: 175,
                    },
                    previous: None,
                    tags: Vec::new(),
                    shown: None,
                    ask: None,
                    revealed_moves: vec![RevealedMoveData {
                        name: "Iron Head".into(),
                        turn: 3,
                    }],
                },
                BattlerData {
                    name: "Maushold".into(),
                    health: HealthData::Exact {
                        current: 58,
                        max: 149,
                    },
                    previous: Some(1.),
                    tags: Vec::new(),
                    shown: None,
                    ask: None,
                    revealed_moves: vec![RevealedMoveData {
                        name: "Population Bomb".into(),
                        turn: 3,
                    }],
                },
            ],
            bench: Vec::new(),
        },
        them: SideData {
            trainer: Some("Kaito".into()),
            active: vec![
                BattlerData {
                    name: "Indeedee-F".into(),
                    health: HealthData::Percent(64),
                    previous: None,
                    tags: Vec::new(),
                    shown: None,
                    ask: None,
                    revealed_moves: vec![RevealedMoveData {
                        name: "Follow Me".into(),
                        turn: 3,
                    }],
                },
                BattlerData {
                    name: "Armarouge".into(),
                    health: HealthData::Percent(37),
                    previous: Some(1.),
                    tags: Vec::new(),
                    shown: None,
                    ask: None,
                    revealed_moves: vec![RevealedMoveData {
                        name: "Expanding Force".into(),
                        turn: 3,
                    }],
                },
            ],
            bench: Vec::new(),
        },
        field: vec![
            "Their Tailwind, 2 turns".into(),
            "Psychic Terrain, 3 (or 6) turns".into(),
        ],
        log: vec![
            LiveTurn {
                turn: 2,
                lines: vec![line(
                    You,
                    Some("Kingambit"),
                    "Kingambit and Maushold came in",
                )],
            },
            LiveTurn {
                turn: 3,
                lines: vec![
                    line(
                        You,
                        Some("Kingambit"),
                        "Iron Head drawn in. Indeedee-F lost 36%",
                    ),
                    line(Them, Some("Indeedee-F"), "Indeedee-F used Follow Me"),
                    line(
                        You,
                        Some("Maushold"),
                        "Population Bomb, 7 hits. Armarouge lost 63%",
                    ),
                    line(Them, Some("Armarouge"), "Armarouge's Special Attack rose"),
                    line(
                        You,
                        Some("Maushold"),
                        "Maushold held on with its Focus Sash",
                    ),
                    line(
                        Them,
                        Some("Armarouge"),
                        "Expanding Force hit both. Kingambit 2%, Maushold 61%",
                    ),
                ],
            },
        ],
        known: Some(KnownData {
            name: "Indeedee-F".into(),
            lines: vec![
                ("Follow Me".into(), None),
                ("Psychic Seed".into(), Some(52)),
                ("Safety Goggles".into(), Some(29)),
            ],
        }),
        known_all: vec![
            KnownData {
                name: "Indeedee-F".into(),
                lines: vec![
                    ("Follow Me".into(), None),
                    ("Psychic Seed".into(), Some(52)),
                    ("Safety Goggles".into(), Some(29)),
                ],
            },
            KnownData {
                name: "Armarouge".into(),
                lines: vec![
                    ("Expanding Force".into(), None),
                    ("Weakness Policy".into(), Some(55)),
                    ("Life Orb".into(), Some(30)),
                ],
            },
        ],
        panel: Some(kingambit_panel.clone()),
        panels: vec![Some(kingambit_panel), Some(maushold_panel)],
        chosen: 0,
        speed_cue: Some("Armarouge moves first".into()),
        speed_order: vec![
            LiveSpeedData {
                yours: false,
                name: "Armarouge".into(),
                low: 254,
                high: 278,
                tags: vec!["Tailwind".into()],
                maybe_scarf: false,
            },
            LiveSpeedData {
                yours: false,
                name: "Indeedee-F".into(),
                low: 210,
                high: 232,
                tags: vec!["Tailwind".into()],
                maybe_scarf: false,
            },
            LiveSpeedData {
                yours: true,
                name: "Maushold".into(),
                low: 179,
                high: 179,
                tags: Vec::new(),
                maybe_scarf: false,
            },
            LiveSpeedData {
                yours: true,
                name: "Kingambit".into(),
                low: 70,
                high: 70,
                tags: Vec::new(),
                maybe_scarf: false,
            },
        ],
        your_moves: vec![
            "Kowtow Cleave".into(),
            "Iron Head".into(),
            "Sucker Punch".into(),
            "Protect".into(),
        ],
        your_moves_by_slot: vec![
            vec![
                "Kowtow Cleave".into(),
                "Iron Head".into(),
                "Sucker Punch".into(),
                "Protect".into(),
            ],
            vec![
                "Population Bomb".into(),
                "Follow Me".into(),
                "Tidy Up".into(),
                "Protect".into(),
            ],
        ],
        result: None,
        ambiguous_teams: Vec::new(),
    }
}

fn demo_preview_data() -> PreviewData {
    use crate::model::{MemberData, PreviewSlotData};
    let member = |title: &str, line: &str| MemberData {
        title: title.into(),
        line: line.into(),
        species: title.split(" @ ").next().unwrap_or("").into(),
        ..MemberData::default()
    };
    let slot = |slot, name: &str, line: &str| PreviewSlotData {
        slot,
        name: Some(name.into()),
        line: line.into(),
        choices: Vec::new(),
        tag: None,
    };
    PreviewData {
        doubles: true,
        yours: vec![
            member("Pelipper @ Damp Rock", "Drizzle"),
            member("Archaludon @ Assault Vest", "Stamina"),
            member("Basculegion @ Choice Scarf", "Swift Swim"),
            member("Kingambit @ Black Glasses", "Defiant"),
            member("Sinistcha @ Rocky Helmet", "Hospitality"),
            member("Maushold @ Focus Sash", "Friend Guard"),
        ],
        your_note: "Rain, last used".into(),
        theirs: vec![
            slot(0, "Incineroar", "Usually Intimidate, Fake Out"),
            slot(1, "Rillaboom", "Usually Grassy Surge, Grassy Glide"),
            slot(2, "Sneasler", "Usually Focus Sash, Dire Claw"),
            slot(3, "Dragapult", "Usually Life Orb, Dragon Darts"),
            slot(4, "Garchomp", "Usually Life Orb, Earthquake"),
            PreviewSlotData {
                slot: 5,
                name: None,
                line: "Not sure from the picture".into(),
                choices: vec![
                    ("volcarona".into(), "Volcarona".into()),
                    ("charizard".into(), "Charizard".into()),
                    ("armarouge".into(), "Armarouge".into()),
                ],
                tag: None,
            },
        ],
        speed: vec![
            crate::model::SpeedRow {
                yours: false,
                name: "Dragapult".into(),
                low: 213,
                high: 213,
                scarf: false,
                maybe: false,
            },
            crate::model::SpeedRow {
                yours: false,
                name: "Archaludon".into(),
                low: 225,
                high: 225,
                scarf: true,
                maybe: true,
            },
            crate::model::SpeedRow {
                yours: true,
                name: "Basculegion".into(),
                low: 214,
                high: 214,
                scarf: true,
                maybe: false,
            },
            crate::model::SpeedRow {
                yours: false,
                name: "Sneasler".into(),
                low: 172,
                high: 189,
                scarf: false,
                maybe: false,
            },
            crate::model::SpeedRow {
                yours: true,
                name: "Maushold".into(),
                low: 179,
                high: 179,
                scarf: false,
                maybe: false,
            },
            crate::model::SpeedRow {
                yours: false,
                name: "Garchomp".into(),
                low: 154,
                high: 169,
                scarf: false,
                maybe: false,
            },
            crate::model::SpeedRow {
                yours: true,
                name: "Pelipper".into(),
                low: 85,
                high: 85,
                scarf: false,
                maybe: false,
            },
            crate::model::SpeedRow {
                yours: false,
                name: "Incineroar".into(),
                low: 82,
                high: 103,
                scarf: false,
                maybe: false,
            },
        ],
        bring: vec![(0, "Sets rain".into()), (1, "Walls their leads".into())],
        trainer: Some("Kaito".into()),
        last_time: None,
        ambiguous_teams: Vec::new(),
    }
}

fn figure(health: &HealthData) -> HealthFigure {
    match *health {
        HealthData::Exact { current, max } => HealthFigure::Exact { current, max },
        HealthData::Percent(p) => HealthFigure::Percent(p),
        HealthData::Unknown => HealthFigure::Percent(100),
    }
}

fn bench_mates(bench: &[BenchData], cx: &App) -> Vec<BenchMate> {
    bench
        .iter()
        .map(|b| match &b.name {
            None => BenchMate::unseen(),
            Some(name) if b.fainted => BenchMate::new(name.clone(), None)
                .fainted()
                .picture(species_picture(name, cx)),
            Some(name) => {
                BenchMate::new(name.clone(), b.percent).picture(species_picture(name, cx))
            }
        })
        .collect()
}

/// The side's cards: one in singles, a pair in doubles.
/// Chooses which of your battlers the options are for (doubles).
type Choose = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type AskPick = Rc<dyn Fn(bool, String, String, &mut Window, &mut App)>;
type AskOther = Rc<dyn Fn(bool, String, &mut Window, &mut App)>;
type AskClose = Rc<dyn Fn(&mut Window, &mut App)>;
/// A search in progress: what it's for, its box, the matches so far.
type AskSearch = (SearchFor, Entity<InputState>, Vec<(String, String)>);

/// What a species search will name.
/// Up to 8 species whose name has `query` in it: those starting with it
/// first, each group in the list's own order (most used first).
fn search_species(all: &[(String, String)], query: &str) -> Vec<(String, String)> {
    let starts = |l: &str| l.to_lowercase().starts_with(query);
    let has = |l: &str| l.to_lowercase().contains(query);
    all.iter()
        .filter(|(_, l)| starts(l))
        .chain(all.iter().filter(|(_, l)| !starts(l) && has(l)))
        .take(8)
        .cloned()
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
enum SearchFor {
    /// A battler, by side (theirs) and shown name.
    Battler(bool, String),
    /// One of their preview slots.
    Slot(usize),
}

/// What the "Which one is <nickname>?" box can do.
#[derive(Clone)]
struct Asker {
    pick: AskPick,
    other: AskOther,
    close: AskClose,
    search: Option<AskSearch>,
}

impl Default for Asker {
    fn default() -> Self {
        Asker {
            pick: Rc::new(|_, _, _, _, _| {}),
            other: Rc::new(|_, _, _, _| {}),
            close: Rc::new(|_, _| {}),
            search: None,
        }
    }
}

/// The question box for a battler whose species isn't known.
fn ask_box(id: ElementId, ask: &crate::model::AskData, asker: &Asker) -> AnyElement {
    let line = if ask.choices.is_empty() {
        "Its picture wasn't clear. Search every species:"
    } else {
        "Its picture wasn't clear. From their team, not seen yet:"
    };
    let (theirs, shown) = (ask.theirs, ask.shown.clone());
    let pick = asker.pick.clone();
    let shown_pick = shown.clone();
    let mut b = AskBox::new(
        id,
        theirs,
        format!("Which one is {shown}?"),
        line,
        ask.choices.clone(),
    )
    .on_pick(Rc::new(move |species, w, cx| {
        pick(theirs, shown_pick.clone(), species, w, cx)
    }));
    match &asker.search {
        Some((SearchFor::Battler(t, s), input, found)) if *t == theirs && *s == shown => {
            let close = asker.close.clone();
            b = b.search(
                input.clone(),
                found.clone(),
                Rc::new(move |w, cx| close(w, cx)),
            );
        }
        _ => {
            let other = asker.other.clone();
            b = b.on_other(Rc::new(move |w, cx| other(theirs, shown.clone(), w, cx)));
        }
    }
    b.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn side_cards(
    epoch: u64,
    bp: Breakpoint,
    data: &LiveData,
    side: Side,
    choose: Option<&Choose>,
    asker: &Asker,
    cx: &App,
) -> Div {
    let (d, key) = match side {
        Side::You => (&data.you, "you-active"),
        Side::Them => (&data.them, "them-active"),
    };
    let doubles = data.doubles && d.active.len() > 1;
    let cards = d.active.iter().enumerate().map(|(slot, b)| {
        let role = match (side, doubles, slot) {
            (_, true, 0) => "Left".to_string(),
            (_, true, _) => "Right".to_string(),
            (Side::You, false, _) => "You".to_string(),
            (Side::Them, false, _) => "Opponent".to_string(),
        };
        let tones = b.tags.iter().map(|(label, tone)| {
            Tag::new(label.clone()).kind(match tone {
                TagTone::Fact => TagKind::Fact,
                TagTone::Maybe => TagKind::Maybe,
                TagTone::Down => TagKind::Down,
            })
        });
        let pic = if b.ask.is_some() {
            None
        } else {
            species_picture(&b.name, cx)
        };
        let card = SideCard::new(
            (key, epoch * 2 + slot as u64),
            side,
            role,
            b.name.clone(),
            figure(&b.health),
        )
        .picture(pic)
        .previous(b.previous)
        .shown(b.shown.clone())
        .extra(
            b.ask
                .as_ref()
                .map(|a| ask_box((key, 100 + slot).into(), a, asker)),
        )
        .dense(bp == Breakpoint::Narrow)
        .compact(doubles);
        let card = if doubles {
            card.tags(tones)
        } else {
            // Unseen members show as empty slots up to the team's size.
            let size = if side == Side::You { 3 } else { 6 };
            let mut mates = bench_mates(&d.bench, cx);
            while mates.len() + 1 < size {
                mates.push(BenchMate::unseen());
            }
            card.tags(tones).bench(mates)
        };
        let picks = doubles && side == Side::You;
        let card = card.selected(picks && slot == data.chosen);
        let choose = choose.cloned();
        div()
            .id((key, slot))
            .flex_1()
            .min_w_0()
            .when(picks, |el| el.pressable_tint())
            .when_some(choose.filter(|_| picks), move |el, f| {
                el.on_click(move |_, w, cx| f(slot, w, cx))
            })
            .child(card)
    });
    if d.active.is_empty() {
        let size = match (side, data.doubles) {
            (Side::You, false) => 3,
            (Side::You, true) => 4,
            (Side::Them, _) => 6,
        };
        let cards = if data.doubles { 2 } else { 1 };
        let (role, title, line) = match side {
            Side::You => (
                "You",
                "Waiting for your first battler",
                "Fills in when it's sent out, or when you open its info in the game",
            ),
            Side::Them => (
                "Opponent",
                "Waiting for their first battler",
                "Their team shows at team preview",
            ),
        };
        return div().flex().gap(space::S5).children((0..cards).map(|i| {
            let role = match (data.doubles, i) {
                (false, _) => role.to_string(),
                (true, 0) => "Left".to_string(),
                (true, _) => "Right".to_string(),
            };
            waiting_card(
                &role,
                title,
                line,
                side == Side::Them,
                if data.doubles { 0 } else { size - 1 },
            )
        }));
    }
    div().flex().gap(space::S5).children(cards)
}

type ToggleClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

fn options(epoch: u64, bp: Breakpoint, data: &LiveData, demo: bool) -> Div {
    let row = bp == Breakpoint::Narrow;
    // Doubles v2: stack BOTH active partners' 4-move calc grids so all 8 moves
    // and their side-by-side damage ranges are visible with zero clicking.
    if data.doubles && !data.you.active.is_empty() {
        let mut stack = div().flex().flex_col().gap(space::S8);
        let mut any_incomplete = false;
        for (slot, active) in data.you.active.iter().enumerate() {
            let prefix = if slot == 0 { "Left" } else { "Right" };
            let panel = data
                .panels
                .get(slot)
                .and_then(|p| p.as_ref())
                .filter(|p| !p.options.is_empty());
            if let Some(panel) = panel {
                stack = stack.child(live_options(epoch, slot, row, Some(prefix), true, panel));
            } else {
                let moves = data
                    .your_moves_by_slot
                    .get(slot)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                if moves.len() < 4 {
                    any_incomplete = true;
                }
                let slots = (0..4).map(|i| move_slot(i + 1, moves.get(i).map(String::as_str)));
                stack = stack.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(space::S4)
                        .child(
                            SectionLabel::new(format!("{prefix} · {}'s options", active.name))
                                .icon(Icon::Options)
                                .note("from your saved team, or as moves are seen"),
                        )
                        .child(div().grid().grid_cols(2).gap(space::S5).children(slots)),
                );
            }
        }
        if !demo && any_incomplete {
            stack = stack.child(NoticeCard::new(
                "Opening your team's info in the game helps",
                "Duelnote reads its moves, ability and stats from that screen.",
            ));
        }
        return stack;
    }
    if let Some(panel) = data.panel.as_ref().filter(|p| !p.options.is_empty()) {
        return live_options(epoch, 0, row, None, data.doubles, panel);
    }
    if !demo {
        let slots = (0..4).map(|i| move_slot(i + 1, data.your_moves.get(i).map(String::as_str)));
        let title = "Your options".to_string();
        return div()
            .flex()
            .flex_col()
            .gap(space::S6)
            .child(SectionLabel::new(title).note("from your saved team, or as moves are seen"))
            .child(div().grid().grid_cols(2).gap(space::S5).children(slots))
            .when(data.your_moves.len() < 4, |el| {
                el.child(NoticeCard::new(
                    "Opening your team's info in the game helps",
                    "Duelnote reads its moves, ability and stats from that screen.",
                ))
            });
    }
    let cards = [
        OptionCard::new(("opt-eq", epoch), "Earthquake")
            .kind(Some("Ground"), "")
            .range(Some(Range::new(0.46, 0.55)), Some(0.48))
            .verdict("Knocks out 81% of the time")
            .best(true),
        OptionCard::new("opt-rs", "Rock Slide")
            .kind(Some("Rock"), "may flinch")
            .range(Some(Range::new(0.31, 0.37)), Some(0.48))
            .verdict("Two hits to finish"),
        OptionCard::new("opt-dc", "Dragon Claw")
            .kind(Some("Dragon"), "")
            .range(Some(Range::new(0.24, 0.29)), Some(0.48))
            .verdict("Two hits, three after Sitrus"),
        OptionCard::new("opt-pr", "Protect")
            .kind(None, "Status")
            .verdict("Blocks their move")
            .idle(true),
    ]
    .map(|c| c.row(row));
    if row {
        return div().flex().flex_col().gap(space::S3).children(cards);
    }
    div()
        .flex()
        .flex_col()
        .gap(space::S6)
        .child(
            SectionLabel::new("Your options")
                .icon(Icon::Options)
                .note("against Incineroar"),
        )
        .child(div().grid().grid_cols(2).gap(space::S6).children(cards))
}

/// Compact 4-move revealed-move slot grid under each active opponent card
/// (8 slots in Doubles side-by-side, 4 slots in Singles).
fn opponent_move_slots(data: &LiveData) -> Option<Div> {
    if data.them.active.is_empty() {
        return None;
    }
    let one_grid = |b: &BattlerData| {
        let slots = (0..4).map(|i| match b.revealed_moves.get(i) {
            Some(mv) => div()
                .flex()
                .items_center()
                .justify_between()
                .gap(space::S2)
                .px(space::S3)
                .py(space::S2)
                .rounded(radius::EVENT)
                .bg(color::VEIL)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::S2)
                        .min_w_0()
                        .flex_1()
                        .child(div().size(px(6.)).rounded(radius::PILL).bg(color::THEM))
                        .child(
                            div()
                                .type_style(text::CAPTION, text::STRONG, color::TEXT)
                                .truncate()
                                .child(mv.name.clone()),
                        ),
                )
                .when(mv.turn > 0, |el| {
                    el.child(
                        div()
                            .flex_none()
                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                            .child(format!("T{}", mv.turn)),
                    )
                }),
            None => div()
                .flex()
                .items_center()
                .px(space::S3)
                .py(space::S2)
                .rounded(radius::EVENT)
                .border_1()
                .border_color(color::HAIR)
                .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                .child("Unrevealed"),
        });
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(space::S2)
            .when(data.doubles, |el| {
                el.child(
                    div()
                        .type_style(text::PILL, text::STRONG, color::SOFT)
                        .truncate()
                        .child(format!("{}'s moves", b.name)),
                )
            })
            .child(div().grid().grid_cols(2).gap(space::S2).children(slots))
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap(space::S3)
            .child(
                SectionLabel::new("Revealed moves")
                    .side(Side::Them)
                    .note(if data.doubles {
                        "4 slots per opponent"
                    } else {
                        "fills in as moves are used"
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S4)
                    .children(data.them.active.iter().map(one_grid)),
            ),
    )
}

/// Live effective `Turn order` strip (`1st → 4th` in Doubles, `1st → 2nd` in Singles)
/// right under the Turn Dial & field pills.
fn speed_order_bar(data: &LiveData, cx: &App) -> Option<Div> {
    if data.speed_order.is_empty() {
        return None;
    }
    let trick_room = data
        .field
        .iter()
        .any(|f| f.to_ascii_lowercase().starts_with("trick room"));
    let ord = |i: usize| match i {
        0 => "1st",
        1 => "2nd",
        2 => "3rd",
        _ => "4th",
    };
    let rows = data.speed_order.iter().enumerate().map(|(idx, entry)| {
        let accent = if entry.yours { color::YOU } else { color::THEM };
        let speed_text = if entry.low == entry.high {
            entry.low.to_string()
        } else {
            format!("{}–{}", entry.low, entry.high)
        };
        let pic = species_picture(&entry.name, cx);
        div()
            .flex()
            .items_center()
            .gap(space::S2)
            .px(space::S3)
            .py(space::S1)
            .rounded(radius::EVENT)
            .bg(color::DEEP)
            .child(
                div()
                    .w(px(24.))
                    .flex_none()
                    .type_style(text::PILL, text::STRONG, color::MUTE)
                    .child(ord(idx)),
            )
            .child(
                div()
                    .size(px(6.))
                    .flex_none()
                    .rounded(radius::PILL)
                    .bg(accent),
            )
            .when_some(pic, |el, p| el.child(picture(&p, px(20.))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(space::S2)
                    .child(
                        div()
                            .type_style(text::CAPTION, text::STRONG, color::TEXT)
                            .truncate()
                            .child(entry.name.clone()),
                    )
                    .children(entry.tags.iter().take(2).map(|t| {
                        div()
                            .flex_none()
                            .px(space::S2)
                            .py(px(1.))
                            .rounded(radius::PILL)
                            .bg(color::VEIL_2)
                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                            .child(t.clone())
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .type_style(text::CAPTION, text::STRONG, accent)
                    .child(speed_text),
            )
    });
    Some(
        div()
            .w_full()
            .p(space::S4)
            .rounded(radius::THREAT)
            .bg(color::VEIL)
            .flex()
            .flex_col()
            .gap(space::S2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::PILL, text::STRONG, color::SOFT)
                            .child("Turn order"),
                    )
                    .when(trick_room, |el| {
                        el.child(
                            div()
                                .type_style(text::PILL, text::STRONG, color::CHECK)
                                .child("Trick Room"),
                        )
                    }),
            )
            .children(rows),
    )
}

/// Collects and deduplicates threats across all active panels (seen first, then
/// highest max damage).
fn all_threats(data: &LiveData) -> Vec<ThreatData> {
    let mut list: Vec<ThreatData> = Vec::new();
    let sources = data.panels.iter().flatten().chain(data.panel.iter());
    for panel in sources {
        for t in &panel.threats {
            if let Some(prev) = list.iter_mut().find(|p| {
                p.attacker.eq_ignore_ascii_case(&t.attacker) && p.name.eq_ignore_ascii_case(&t.name)
            }) {
                prev.seen |= t.seen;
                prev.chance = prev.chance.max(t.chance);
                prev.low = prev.low.max(t.low);
                prev.high = prev.high.max(t.high);
            } else {
                list.push(t.clone());
            }
        }
    }
    list.sort_by(|a, b| {
        b.seen
            .cmp(&a.seen)
            .then_with(|| b.high.total_cmp(&a.high))
            .then_with(|| b.chance.total_cmp(&a.chance))
    });
    list
}

fn watch_label(demo: bool, cue: Option<&str>) -> SectionLabel {
    let label = SectionLabel::new("Watch for")
        .icon(Icon::Threat)
        .side(Side::Them);
    match (cue, demo) {
        (Some(cue), _) => label.note(cue.to_string()),
        (None, true) => label.note("you can take two more hits"),
        (None, false) => label,
    }
}

/// What to watch for: attacker-labelled in Doubles with a `Show all` / `Show top`
/// toggle when more than 3 threats exist.
fn watch(
    data: &LiveData,
    demo: bool,
    show_all: bool,
    toggle: Option<ToggleClick>,
) -> Option<(Div, Div)> {
    let list = all_threats(data);
    let cue = data.speed_cue.as_deref();
    if !demo && list.is_empty() && cue.is_none() {
        return None;
    }
    let total = list.len();
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(space::S3)
        .child(div().flex_1().min_w_0().child(watch_label(demo, cue)))
        .when(total > 3, |el| {
            let label = if show_all {
                "Show top".to_string()
            } else {
                format!("Show all ({total})")
            };
            el.child(
                div()
                    .id("watch-toggle")
                    .cursor_pointer()
                    .px(space::S3)
                    .py(px(2.))
                    .rounded(radius::PILL)
                    .bg(color::VEIL_2)
                    .type_style(text::PILL, text::STRONG, color::SOFT)
                    .hover(|s| s.text_color(color::TEXT))
                    .when_some(toggle, |b, f| b.on_click(move |ev, w, cx| f(ev, w, cx)))
                    .child(label),
            )
        });
    let cards = threats_list(&list, data.doubles, show_all);
    Some((header, cards))
}

/// Option cards from a live battle's calc panel.
fn live_options(
    epoch: u64,
    slot: usize,
    row: bool,
    slot_prefix: Option<&str>,
    doubles: bool,
    panel: &LivePanel,
) -> Div {
    let cards: Vec<OptionCard> = panel
        .options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let key = epoch * 16 + slot as u64 * 8 + i as u64;
            let card = OptionCard::new(("opt-live", key), o.name.clone())
                .kind(None, "")
                .verdict(o.verdict.clone())
                .best(o.best)
                .idle(o.idle)
                .row(row);
            match o.targets.as_slice() {
                [one] => card
                    .range((!o.idle).then(|| Range::new(one.low, one.high)), one.health)
                    .if_mega(one.if_mega.map(|(lo, hi)| Range::new(lo, hi))),
                many => card.targets(
                    many.iter()
                        .map(|t| TargetRange {
                            target: t.target.clone().into(),
                            range: Some(Range::new(t.low, t.high)),
                            knocks_out: t.knocks_out,
                            if_mega: t.if_mega.map(|(lo, hi)| Range::new(lo, hi)),
                        })
                        .collect(),
                ),
            }
        })
        .collect();
    let targets = unique_targets(&panel.options);
    let title = match (doubles, slot_prefix, panel.name.is_empty()) {
        (true, Some(p), false) => format!("{p} · {}'s options", panel.name),
        (true, None, false) => format!("{}'s options", panel.name),
        _ => "Your options".to_string(),
    };
    let mut label = SectionLabel::new(title).icon(Icon::Options);
    if !targets.is_empty() {
        label = label.note(format!("against {}", targets.join(" and ")));
    }
    let grid = if row {
        div().flex().flex_col().gap(space::S3).children(cards)
    } else {
        div().grid().grid_cols(2).gap(space::S6).children(cards)
    };
    div()
        .flex()
        .flex_col()
        .gap(space::S5)
        .child(label)
        .child(grid)
}

fn threats_list(list: &[ThreatData], doubles: bool, show_all: bool) -> Div {
    if !list.is_empty() {
        let shown = if show_all {
            list.len()
        } else {
            3.min(list.len())
        };
        return div()
            .flex()
            .flex_col()
            .gap(space::S4)
            .children(list.iter().take(shown).map(|t| {
                let title = if doubles && !t.attacker.is_empty() {
                    format!("{} · {}", t.attacker, t.name)
                } else {
                    t.name.clone()
                };
                let note = if t.seen {
                    "Seen this battle".to_string()
                } else {
                    format!("Not seen yet, in {:.0}% of sets", t.chance * 100.)
                };
                ThreatCard::new(title, Some(Range::new(t.low, t.high)))
                    .kind(None, &note)
                    .unseen(!t.seen)
            }));
    }
    div()
        .flex()
        .flex_col()
        .gap(space::S4)
        .child(
            ThreatCard::new("Flare Blitz", Some(Range::new(0.27, 0.33)))
                .kind(Some("Fire"), "Seen on turn 3"),
        )
        .child(
            ThreatCard::new("Knock Off", Some(Range::new(0.22, 0.27)))
                .kind(
                    Some("Dark"),
                    "Not seen yet, in 88% of sets. Takes your Life Orb",
                )
                .unseen(true),
        )
}

fn known_panels(data: &LiveData) -> Vec<SoFarPanel> {
    let build = |k: &KnownData| {
        let lines = k
            .lines
            .iter()
            .map(|(name, chance)| match chance {
                None => Known::seen(name.clone()),
                Some(p) => Known::likely(name.clone(), *p),
            })
            .collect();
        SoFarPanel::new(format!("{} so far", k.name), lines)
    };
    if !data.known_all.is_empty() {
        data.known_all.iter().map(build).collect()
    } else {
        data.known.iter().map(build).collect()
    }
}

/// The log, newest turn first; `newest_turns` keeps only that many turns.
fn log_items(data: &LiveData, newest_turns: Option<usize>, cx: &App) -> Vec<SpineItem> {
    let last = data.log.last().map(|t| t.turn);
    data.log
        .iter()
        .rev()
        .take(newest_turns.unwrap_or(usize::MAX))
        .flat_map(|t| {
            let label = if t.turn == 0 {
                "Start".to_string()
            } else {
                format!("Turn {}", t.turn)
            };
            let newest = Some(t.turn) == last;
            // Newest first inside a turn too, to match the turn order.
            // Key each line by its stable chronological index within its turn
            // so adding newer lines above never replays earlier animations.
            let turn_num = t.turn;
            // Newest first inside a turn, with the turn pill ("Start", "Turn 1", …)
            // anchored at the bottom of its turn group so the spine reads bottom-up.
            t.lines
                .iter()
                .enumerate()
                .rev()
                .map(move |(idx, l)| {
                    let side = match l.side {
                        LineSide::You => Some(Side::You),
                        LineSide::Them => Some(Side::Them),
                        LineSide::Neither => None,
                    };
                    let pic = l.actor.as_deref().and_then(|a| species_picture(a, cx));
                    let key = spine_event_key(turn_num, idx);
                    let mut e = SpineEvent::new(side, Rich::plain(l.text.clone()))
                        .picture(pic)
                        .key(key);
                    if l.check {
                        e = e.check();
                    }
                    if newest {
                        e = e.newest();
                    }
                    SpineItem::Event(e)
                })
                .chain(std::iter::once(SpineItem::Turn(label.into())))
        })
        .collect()
}

fn dial_block(data: &LiveData, demo: bool, saved: bool, review: Option<Div>) -> Div {
    let dial = match (demo, data.result) {
        (true, _) => TurnDial::turn(data.turn as u32, DEMO_SECONDS_LEFT, DEMO_TURN_LENGTH),
        (false, Some(result)) => {
            let word = match result {
                BattleResult::Won => "Won",
                BattleResult::Lost => "Lost",
                BattleResult::Unfinished => "Ended",
            };
            let below = if saved { "saved" } else { "" };
            TurnDial::custom(&format!("Turn {}", data.turn), word, below, 1., color::TEXT)
        }
        (false, None) if data.turn == 0 => TurnDial::custom("", "Start", "", 1., color::TEXT),
        (false, None) => TurnDial::custom("Turn", &data.turn.to_string(), "", 1., color::TEXT),
    };
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(space::S3)
        .flex_none()
        .child(dial)
        .children(review)
        .when(!demo && data.log.is_empty(), |el| {
            el.child(
                div()
                    .px(space::S6)
                    .py(space::S3)
                    .rounded(radius::THREAT)
                    .bg(color::VEIL)
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child("The log fills in as messages show"),
            )
        })
        .when(demo, |el| el.child(Clocks::new("4:12", "3:58")))
        .when(!data.field.is_empty(), |el| {
            el.child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(space::S2)
                    .children(data.field.iter().map(|f| Tag::new(f.clone()))),
            )
        })
}

fn match_info(data: &LiveData) -> Div {
    let format = if data.doubles { "Doubles" } else { "Singles" };
    let them = data.them.trainer.clone();
    div()
        .flex()
        .items_baseline()
        .gap(space::S2)
        .child(if them.is_some() {
            format!("{format} against")
        } else {
            format.to_string()
        })
        .when_some(them, |el, name| {
            el.child(
                div()
                    .type_style(text::LABEL, text::STRONG, color::TEXT)
                    .child(name),
            )
        })
}

fn column() -> Div {
    div().flex_1().min_w_0().flex().flex_col().gap(space::S9)
}

/// The right-hand column below their card: revealed 4-move slots, what to watch
/// for (with `Show all` / `Show top`), then dual `So far` panels.
fn them_details(data: &LiveData, demo: bool, show_all: bool, toggle: Option<ToggleClick>) -> Div {
    let mut col = div().flex().flex_col().gap(space::S7);
    if let Some(slots) = opponent_move_slots(data) {
        col = col.child(slots);
    }
    if let Some((label, cards)) = watch(data, demo, show_all, toggle) {
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap(space::S4)
                .child(label)
                .child(cards),
        );
    }
    let panels = known_panels(data);
    if !panels.is_empty() {
        col = col.child(div().flex().flex_col().gap(space::S4).children(panels));
    }
    col
}

impl LiveView {
    fn standard(
        &self,
        bp: Breakpoint,
        data: &LiveData,
        demo: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let e = self.epoch;
        let post = self.post_battle_actions(data, cx);
        let (side_max, spine_w) = if bp == Breakpoint::Wide {
            (Some(layout::SIDE_MAX), layout::SPINE_MAX)
        } else {
            (None, space::SPINE_WIDTH)
        };
        let side = |id: &'static str, content: Div| {
            column()
                .overflow_y_scrollbar()
                .id(id)
                .pb(space::S8)
                .when_some(side_max, |el, m| el.max_w(m))
                .child(content.flex().flex_col().gap(space::S9))
        };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .justify_center()
            .gap(space::S10)
            .px(layout::EDGE)
            .pt(space::S10)
            .child(side(
                "you-col",
                div()
                    .when(!data.ambiguous_teams.is_empty(), |el| {
                        let open = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                            this.battle_picker_open = true;
                            cx.notify();
                        });
                        el.child(
                            NoticeCard::new(
                                format!("{} saved teams match this team", data.ambiguous_teams.len()),
                                "Pick the one you're playing to unlock live damage ranges and link this battle.",
                            )
                            .action(
                                Button::new("live-open-team-picker", "Choose team")
                                    .primary()
                                    .compact()
                                    .on_click(open),
                            ),
                        )
                    })
                    .child(side_cards(
                        e,
                        bp,
                        data,
                        Side::You,
                        Some(&self.chooser),
                        &self.asker,
                        cx,
                    ))
                    .child(options(e, bp, data, demo)),
            ))
            .child(
                div()
                    .w(spine_w)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(space::S3)
                    .min_h_0()
                    .child(dial_block(data, demo, self.saved, post))
                    .children(speed_order_bar(data, cx))
                    // The log scrolls on its own, under the dial, constrained to the
                    // remaining column height so the very bottom turns are always
                    // reachable and never obscured by a bottom fade.
                    .child(
                        div().w_full().flex_1().min_h_0().overflow_hidden().child(
                            div()
                                .size_full()
                                .overflow_y_scrollbar()
                                .id("spine-scroll")
                                .pb(space::S10)
                                .child(
                                    Spine::new(("spine", e), log_items(data, None, cx))
                                        .fill(false)
                                        .fade(false),
                                ),
                        ),
                    ),
            )
            .child(side(
                "them-col",
                div()
                    .child(side_cards(e, bp, data, Side::Them, None, &self.asker, cx))
                    .child(them_details(
                        data,
                        demo,
                        self.show_all_threats,
                        Some(Rc::new(cx.listener(
                            |this: &mut Self, _: &ClickEvent, _, cx| {
                                this.show_all_threats = !this.show_all_threats;
                                cx.notify();
                            },
                        ))),
                    )),
            ))
            .into_any_element()
    }

    fn compact(
        &self,
        bp: Breakpoint,
        data: &LiveData,
        demo: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let e = self.epoch;
        let post = self.post_battle_actions(data, cx);
        div()
            .id("compact")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .px(layout::EDGE)
            .pt(space::S10)
            .pb(space::S10)
            .flex()
            .flex_col()
            .gap(space::S9)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S6)
                    .child(column().child(side_cards(
                        e,
                        bp,
                        data,
                        Side::You,
                        Some(&self.chooser),
                        &self.asker,
                        cx,
                    )))
                    .child(dial_block(data, demo, self.saved, post))
                    .child(column().child(side_cards(
                        e,
                        bp,
                        data,
                        Side::Them,
                        None,
                        &self.asker,
                        cx,
                    ))),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S9)
                    .child(column().child(options(e, bp, data, demo)))
                    .child(column().child(them_details(
                        data,
                        demo,
                        self.show_all_threats,
                        Some(Rc::new(cx.listener(
                            |this: &mut Self, _: &ClickEvent, _, cx| {
                                this.show_all_threats = !this.show_all_threats;
                                cx.notify();
                            },
                        ))),
                    ))),
            )
            .children(speed_order_bar(data, cx))
            .child(
                Spine::new(("spine", e), log_items(data, None, cx))
                    .fill(false)
                    .fade(false),
            )
            .into_any_element()
    }

    fn narrow(
        &self,
        bp: Breakpoint,
        data: &LiveData,
        demo: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let e = self.epoch;
        let open = self.open;
        let toggle = |f: fn(&mut Open)| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                f(&mut this.open);
                cx.notify();
            })
        };
        let log_toggle = toggle(|o| o.log = !o.log);
        let watch_toggle = toggle(|o| o.watch = !o.watch);
        let known_toggle = toggle(|o| o.known = !o.known);
        let log = Spine::new(
            ("spine", e),
            log_items(data, if open.log { None } else { Some(2) }, cx),
        )
        .fill(false)
        .fade(!open.log);
        let post = self.post_battle_actions(data, cx);
        let toggle: ToggleClick = Rc::new(cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.show_all_threats = !this.show_all_threats;
            cx.notify();
        }));
        let watch = watch(data, demo, self.show_all_threats, Some(toggle));
        let known_list = known_panels(data);
        let known_title = if data.doubles && known_list.len() > 1 {
            "Opponents so far".to_string()
        } else {
            data.known
                .as_ref()
                .map(|k| format!("{} so far", k.name))
                .unwrap_or_default()
        };
        div()
            .id("narrow")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .px(layout::EDGE_NARROW)
            .pt(space::S8)
            .pb(space::S10)
            .flex()
            .flex_col()
            .gap(space::S5)
            .child(side_cards(e, bp, data, Side::Them, None, &self.asker, cx))
            .child(side_cards(
                e,
                bp,
                data,
                Side::You,
                Some(&self.chooser),
                &self.asker,
                cx,
            ))
            .when(demo, |el| {
                el.child(InlineTimer::new(data.turn as u32, DEMO_SECONDS_LEFT))
            })
            .children(post)
            .child(options(e, bp, data, demo))
            .child(div().mt(space::S4).child(log))
            .child(
                div().flex().justify_center().child(
                    Button::new("log-all", if open.log { "Show less" } else { "Show all" })
                        .compact()
                        .on_click(log_toggle),
                ),
            )
            .children(speed_order_bar(data, cx))
            .children(opponent_move_slots(data))
            .when_some(watch, |el, (_, cards)| {
                el.child(
                    Disclosure::new("watch", "Watch for", open.watch)
                        .icon(Icon::Threat)
                        .on_toggle(watch_toggle),
                )
                .when(open.watch, |el| el.child(cards))
            })
            .when(!known_list.is_empty(), |el| {
                el.child(
                    Disclosure::new("known", known_title, open.known)
                        .icon(Icon::Known)
                        .on_toggle(known_toggle),
                )
                .when(open.known, |el| {
                    el.child(div().flex().flex_col().gap(space::S4).children(known_list))
                })
            })
            .into_any_element()
    }
}

impl Render for LiveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pick = cx.listener(|this: &mut Self, slot: &usize, _, cx| {
            this.choosing = *slot;
            cx.notify();
        });
        self.chooser = Rc::new(move |slot, w, cx| pick(&slot, w, cx));
        self.asker = self.make_asker(cx);
        if let Some(text) = self.demo_search.take() {
            self.open_search(SearchFor::Battler(true, "Sparky".into()), window, cx);
            if let Some(input) = &self.search {
                input.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.ambiguous_teams.len() >= 4)
            && self.picker_search.is_none()
        {
            let input = cx
                .new(|cx| InputState::new(window, cx).placeholder("Filter teams, tags or species"));
            let sub = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            self.picker_search = Some(input);
            self._picker_changes = Some(sub);
        } else if self
            .preview
            .as_ref()
            .is_none_or(|p| p.ambiguous_teams.len() < 4)
        {
            self.picker_search = None;
            self._picker_changes = None;
        }
        let bp = Breakpoint::for_width(window.viewport_size().width);
        let (body, bar) = if let Some(p) = self.preview.clone() {
            let format = if p.doubles { "Doubles" } else { "Singles" };
            let info = match &p.trainer {
                Some(name) => div()
                    .flex()
                    .items_baseline()
                    .gap(space::S2)
                    .child(format!("{format} against"))
                    .child(
                        div()
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child(name.clone()),
                    ),
                None => div().child(format),
            };
            let bar = AppBar::new(Step::Preview, info).narrow(bp == Breakpoint::Narrow);
            (self.preview_view(&p, cx), bar)
        } else {
            match self.shown() {
                Some((data, demo)) => {
                    let body = match bp {
                        Breakpoint::Narrow => self.narrow(bp, &data, demo, cx),
                        Breakpoint::Compact => self.compact(bp, &data, demo, cx),
                        Breakpoint::Standard | Breakpoint::Wide => {
                            self.standard(bp, &data, demo, cx)
                        }
                    };
                    let bar = AppBar::new(Step::Battle, match_info(&data))
                        .narrow(bp == Breakpoint::Narrow);
                    (body, bar)
                }
                None => {
                    let last = self.waiting.last.clone().unwrap_or_default();
                    let last_id = self.waiting.last_id;
                    let on_review = self.on_review.clone();
                    let info = if !last.is_empty()
                        && let (Some(id), Some(open)) = (last_id, on_review)
                    {
                        div()
                            .id("waiting-last-link")
                            .cursor_pointer()
                            .px(space::S3)
                            .py(px(2.))
                            .rounded(radius::PILL)
                            .hover(|s| s.bg(color::HOVER_ON_CLEAR).text_color(color::YOU))
                            .on_click(move |_, w, cx| open(id, w, cx))
                            .child(last)
                            .into_any_element()
                    } else {
                        div().child(last).into_any_element()
                    };
                    let bar = AppBar::new(Step::Preview, info)
                        .page(Page::Live)
                        .narrow(bp == Breakpoint::Narrow);
                    (self.waiting_view(cx).into_any_element(), bar)
                }
            }
        };
        backdrop()
            .id("live")
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(color::TEXT)
            .text_size(text::BODY)
            .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                if ev.click_count() == 3 {
                    this.epoch += 1;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(bar)
                    .child(body),
            )
            .when_some(
                self.battle_picker_open
                    .then(|| self.data.as_ref().map(|d| d.ambiguous_teams.clone()))
                    .flatten()
                    .filter(|list| !list.is_empty()),
                |el, list| {
                    el.child(self.team_picker_modal(
                        &list,
                        "Still tracking the battle in background",
                        cx,
                    ))
                },
            )
    }
}

/// Stable chronological id for a spine event within a turn so adding newer
/// lines above never shifts earlier lines' animation keys.
fn spine_event_key(turn: u16, chronological_index: usize) -> u64 {
    ((turn as u64) << 16) | (chronological_index as u64 & 0xffff)
}

/// Unique target names across all options, preserving first-seen order.
fn unique_targets(options: &[OptionData]) -> Vec<&str> {
    let mut targets: Vec<&str> = Vec::new();
    for o in options {
        for t in &o.targets {
            if !targets.contains(&t.target.as_str()) {
                targets.push(t.target.as_str());
            }
        }
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::{search_species, spine_event_key, unique_targets};
    use crate::model::{OptionData, TargetData};

    #[test]
    fn search_puts_names_starting_with_the_text_first() {
        let all: Vec<(String, String)> = [
            "Incineroar",
            "Metagross",
            "Rotom-Wash",
            "Garchomp",
            "Rotom-Heat",
        ]
        .map(|n| (n.to_lowercase(), n.to_string()))
        .into();
        let found: Vec<String> = search_species(&all, "ro")
            .into_iter()
            .map(|f| f.1)
            .collect();
        assert_eq!(
            found,
            ["Rotom-Wash", "Rotom-Heat", "Incineroar", "Metagross"]
        );
        assert_eq!(search_species(&all, "").len(), 5);
    }

    #[test]
    fn spine_keys_stay_stable_when_newer_lines_arrive() {
        let first_before = spine_event_key(6, 0);
        let first_after = spine_event_key(6, 0);
        let second = spine_event_key(6, 1);
        let next_turn = spine_event_key(7, 0);
        assert_eq!(first_before, first_after);
        assert_ne!(first_before, second);
        assert_ne!(first_before, next_turn);
    }

    #[test]
    fn unique_targets_deduplicates_non_consecutive_doubles_targets() {
        let target = |name: &str| TargetData {
            target: name.into(),
            low: 0.2,
            high: 0.3,
            health: Some(1.0),
            knocks_out: false,
            if_mega: None,
        };
        let opt = |name: &str| OptionData {
            name: name.into(),
            targets: vec![target("Farigiraf"), target("Heatran")],
            verdict: String::new(),
            best: false,
            idle: false,
        };
        let options = vec![opt("Scald"), opt("Surf"), opt("Psychic")];
        assert_eq!(unique_targets(&options), vec!["Farigiraf", "Heatran"]);
    }
}
