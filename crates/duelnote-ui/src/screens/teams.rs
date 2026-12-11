//! Teams: saved teams (favourites pinned to the top) and teams played
//! lately, with the selected one, or the paste editor, on the right.

use std::rc::Rc;

use gpui_kit::{
    component::input::{Input, InputEvent, InputState, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};

use gpui_component::scroll::ScrollableElement;

use crate::{
    components::*,
    model::{Backend, PasteCheck, ScanData, TeamAction, TeamCardData, TeamRef, TeamsData},
    theme::{color, layout, layout::Breakpoint, radius, space, text},
};

/// Width of the detail and editor panel.
const PANEL_W: Pixels = px(384.);

struct Editor {
    /// The team being changed; `None` for a new one.
    id: Option<i64>,
    name: Entity<InputState>,
    paste: Entity<TextareaState>,
    doubles: bool,
    check: Option<PasteCheck>,
    error: Option<String>,
    _subscription: Subscription,
}

pub struct TeamsView {
    backend: Rc<dyn Backend>,
    data: TeamsData,
    /// 0 saved, 1 recent.
    tab: usize,
    /// 0 all, 1 favourites, 2 singles, 3 doubles.
    filter: usize,
    search: Entity<InputState>,
    selected: Option<TeamRef>,
    editor: Option<Editor>,
    /// Scan from game, while it runs.
    scan: Option<ScanData>,
    scan_poll: Option<Task<()>>,
    confirm_delete: Option<i64>,
    error: Option<String>,
    _subscription: Subscription,
}

impl TeamsView {
    pub fn new(backend: Rc<dyn Backend>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Team name or species"));
        let _subscription = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let data = backend.teams();
        Self {
            backend,
            data,
            tab: 0,
            filter: 0,
            search,
            selected: None,
            editor: None,
            scan: None,
            scan_poll: None,
            confirm_delete: None,
            error: None,
            _subscription,
        }
    }

    pub fn show_recent(&mut self, cx: &mut Context<Self>) {
        self.tab = 1;
        cx.notify();
    }

    pub fn paste_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_editor(None, window, cx);
    }

    /// Reads the teams again, after a battle or a change elsewhere.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.data = self.backend.teams();
        cx.notify();
    }

    fn act(&mut self, action: TeamAction, cx: &mut Context<Self>) -> bool {
        match self.backend.team_action(action) {
            Ok(data) => {
                self.data = data;
                self.error = None;
                cx.notify();
                true
            }
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                false
            }
        }
    }

    fn open_editor(
        &mut self,
        team: Option<&TeamCardData>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_editor_with(team, None, window, cx);
    }

    /// Opens the editor, with `paste` in place of the team's own when given.
    fn open_editor_with(
        &mut self,
        team: Option<&TeamCardData>,
        paste: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, name, own_paste, doubles) = match team {
            Some(t) => match t.team {
                TeamRef::Saved(id) => (Some(id), t.name.clone(), t.paste.clone(), t.doubles),
                TeamRef::Unsaved(_) => (None, String::new(), t.paste.clone(), t.doubles),
            },
            None => (None, String::new(), String::new(), false),
        };
        let paste = paste.unwrap_or(own_paste);
        let name_state = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Name (optional)");
            s.set_value(name, window, cx);
            s
        });
        let paste_state = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx)
                .placeholder("Paste from Showdown or the team builder");
            s.set_value(paste.clone(), window, cx);
            s
        });
        let _subscription = cx.subscribe(&paste_state, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                if let Some(e) = this.editor.as_mut() {
                    e.check = (!text.trim().is_empty()).then(|| this.backend.check_paste(&text));
                }
                cx.notify();
            }
        });
        let check = (!paste.trim().is_empty()).then(|| self.backend.check_paste(&paste));
        self.editor = Some(Editor {
            id,
            name: name_state,
            paste: paste_state,
            doubles,
            check,
            error: None,
            _subscription,
        });
        cx.notify();
    }

    fn save_editor(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.editor else { return };
        let name = e.name.read(cx).value().to_string();
        let paste = e.paste.read(cx).value().to_string();
        let action = match e.id {
            Some(id) => TeamAction::Update {
                id,
                name,
                doubles: e.doubles,
                paste,
            },
            None => TeamAction::Create {
                name,
                doubles: e.doubles,
                paste,
            },
        };
        match self.backend.team_action(action) {
            Ok(data) => {
                self.data = data;
                self.editor = None;
                self.tab = 0;
                cx.notify();
            }
            Err(err) => {
                if let Some(e) = self.editor.as_mut() {
                    e.error = Some(err);
                }
                cx.notify();
            }
        }
    }

    fn shown(&self, cx: &App) -> Vec<TeamCardData> {
        let search = self.search.read(cx).value().trim().to_lowercase();
        let list = if self.tab == 0 {
            &self.data.saved
        } else {
            &self.data.recent
        };
        list.iter()
            .filter(|t| match self.filter {
                1 => t.favourite,
                2 => !t.doubles,
                3 => t.doubles,
                _ => true,
            })
            .filter(|t| {
                search.is_empty()
                    || t.name.to_lowercase().contains(&search)
                    || t.members
                        .iter()
                        .flatten()
                        .any(|m| m.to_lowercase().contains(&search))
            })
            .cloned()
            .collect()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let tab = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            this.tab = *i;
            cx.notify();
        });
        let filter = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            this.filter = *i;
            cx.notify();
        });
        let paste = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
            this.selected = None;
            this.open_editor(None, window, cx);
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::S4)
            .child(
                Segmented::new("teams-tab", &["Saved", "Recent"], self.tab)
                    .on_select(move |i, w, cx| tab(&i, w, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(140.))
                    .max_w(px(240.))
                    .h(px(34.))
                    .px(space::S5)
                    .flex()
                    .items_center()
                    .rounded(radius::PILL)
                    .bg(color::VEIL)
                    .text_size(text::SECONDARY)
                    .child(Input::new(&self.search).appearance(false).cleanable(true)),
            )
            .child(
                Segmented::new(
                    "teams-filter",
                    &["All", "Favourites", "Singles", "Doubles"],
                    self.filter,
                )
                .on_select(move |i, w, cx| filter(&i, w, cx)),
            )
            .child(
                Button::new("scan-team", "Scan from game")
                    .compact()
                    .on_click(
                        cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.start_scan(cx)),
                    ),
            )
            .child(
                Button::new("paste-team", "Paste a team")
                    .primary()
                    .compact()
                    .on_click(paste),
            )
    }

    fn card(&self, t: &TeamCardData, key: &str, cx: &mut Context<Self>) -> TeamCard {
        let team = t.team;
        let select = cx.listener(move |this: &mut Self, _: &(), _, cx| {
            this.selected = Some(team);
            this.editor = None;
            this.confirm_delete = None;
            cx.notify();
        });
        let format = if t.doubles { "Doubles" } else { "Singles" };
        let id = match team {
            TeamRef::Saved(id) => format!("{key}-saved-{id}"),
            TeamRef::Unsaved(id) => format!("{key}-unsaved-{id}"),
        };
        let card = TeamCard::new(SharedString::from(id), t.name.clone())
            .members(t.members.clone())
            .meta(format, Some((t.wins, t.losses)), &t.when)
            .favourite(t.favourite)
            .selected(self.selected == Some(team))
            .on_click(move |w, cx| select(&(), w, cx));
        match team {
            TeamRef::Saved(id) => {
                let on = !t.favourite;
                let star = cx.listener(move |this: &mut Self, _: &(), _, cx| {
                    this.act(TeamAction::Favourite { id, on }, cx);
                });
                card.on_star(move |w, cx| star(&(), w, cx))
            }
            TeamRef::Unsaved(battle) => {
                let save = cx.listener(move |this: &mut Self, _: &(), _, cx| {
                    this.act(TeamAction::SaveUnsaved(battle), cx);
                });
                card.unsaved().on_save(move |w, cx| save(&(), w, cx))
            }
        }
    }

    fn grid(&self, cards: Vec<TeamCard>, cols: usize) -> Div {
        div()
            .grid()
            .grid_cols(cols as u16)
            .gap(space::S5)
            .children(cards)
    }

    fn list(&self, cols: usize, cx: &mut Context<Self>) -> Div {
        let shown = self.shown(cx);
        let mut list = div().flex().flex_col().gap(space::S5);
        if let Some(b) = self.data.banner.clone() {
            let battle = b.battle;
            let save = cx.listener(move |this: &mut Self, _: &(), _, cx| {
                this.act(TeamAction::SaveUnsaved(battle), cx);
            });
            let dismiss = cx.listener(move |this: &mut Self, _: &(), _, cx| {
                this.act(TeamAction::Dismiss(battle), cx);
            });
            list = list.child(
                UnsavedTeamBanner::new(b.text, b.members)
                    .on_save(move |w, cx| save(&(), w, cx))
                    .on_dismiss(move |w, cx| dismiss(&(), w, cx)),
            );
        }
        if let Some(e) = &self.error {
            list = list.child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                    .child(e.clone()),
            );
        }
        if shown.is_empty() {
            let message = match (
                self.tab,
                self.data.saved.is_empty(),
                self.data.recent.is_empty(),
            ) {
                (0, true, _) => {
                    "No saved teams yet. Paste one, or save a team you played from Recent."
                }
                (1, _, true) => "No battles in the last 30 days.",
                _ => "No teams match these filters.",
            };
            return list.child(
                div()
                    .pt(space::S12)
                    .flex()
                    .justify_center()
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child(message),
            );
        }
        let heading =
            |title: &str, note: &str| SectionLabel::new(title.to_string()).note(note.to_string());
        if self.tab == 0 {
            let (fav, rest): (Vec<_>, Vec<_>) = shown.into_iter().partition(|t| t.favourite);
            if !fav.is_empty() {
                let cards = fav.iter().map(|t| self.card(t, "fav", cx)).collect();
                list = list
                    .child(heading("Favourites", "pinned to the top"))
                    .child(self.grid(cards, cols));
            }
            if !rest.is_empty() {
                let cards = rest.iter().map(|t| self.card(t, "all", cx)).collect();
                list = list
                    .child(heading("All saved", "sorted by last used"))
                    .child(self.grid(cards, cols));
            }
        } else {
            let cards = shown.iter().map(|t| self.card(t, "recent", cx)).collect();
            list = list
                .child(heading("Played recently", "last 30 days"))
                .child(self.grid(cards, cols));
        }
        list
    }

    fn selected_card(&self) -> Option<TeamCardData> {
        let team = self.selected?;
        self.data
            .saved
            .iter()
            .chain(&self.data.recent)
            .find(|t| t.team == team)
            .cloned()
    }

    fn detail(&self, t: TeamCardData, cx: &mut Context<Self>) -> AnyElement {
        let mut detail = TeamDetail::new(t.name.clone(), t.about.clone())
            .sets(t.sets.clone())
            .record(t.wins, t.losses);
        let paste = t.paste.clone();
        let copy = Button::new("team-copy", "Copy paste")
            .compact()
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(paste.clone()))
            });
        match t.team {
            TeamRef::Saved(id) => {
                let card = t.clone();
                let edit = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                    this.open_editor(Some(&card), window, cx);
                });
                let card = t.clone();
                let rename = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                    this.open_editor(Some(&card), window, cx);
                });
                let duplicate = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                    this.act(TeamAction::Duplicate(id), cx);
                });
                let confirming = self.confirm_delete == Some(id);
                let delete = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                    if this.confirm_delete == Some(id) {
                        if this.act(TeamAction::Delete(id), cx) {
                            this.selected = None;
                        }
                        this.confirm_delete = None;
                    } else {
                        this.confirm_delete = Some(id);
                    }
                    cx.notify();
                });
                detail = detail
                    .favourite(t.favourite)
                    .action(
                        Button::new("team-rename", "Rename")
                            .compact()
                            .on_click(rename),
                    )
                    .action(
                        Button::new("team-edit", "Edit paste")
                            .compact()
                            .on_click(edit),
                    )
                    .action(copy)
                    .action(
                        Button::new("team-duplicate", "Duplicate")
                            .compact()
                            .on_click(duplicate),
                    )
                    .action(
                        Button::new(
                            "team-delete",
                            if confirming {
                                "Delete for good"
                            } else {
                                "Delete"
                            },
                        )
                        .compact()
                        .on_click(delete),
                    );
            }
            TeamRef::Unsaved(battle) => {
                let save = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                    this.act(TeamAction::SaveUnsaved(battle), cx);
                });
                detail = detail
                    .action(
                        Button::new("team-save", "Save as a team")
                            .primary()
                            .compact()
                            .on_click(save),
                    )
                    .action(copy);
            }
        }
        detail.into_any_element()
    }

    fn editor_panel(&self, e: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let format = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            if let Some(e) = this.editor.as_mut() {
                e.doubles = *i == 1;
            }
            cx.notify();
        });
        let cancel = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.editor = None;
            cx.notify();
        });
        let save = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.save_editor(cx));
        let field = |child: AnyElement| {
            div()
                .px(space::S5)
                .py(space::S3)
                .rounded(radius::EVENT)
                .bg(color::VEIL)
                .text_size(text::SECONDARY)
                .child(child)
        };
        let read_back = match &e.check {
            None => div(),
            Some(Ok(members)) => div()
                .flex()
                .flex_col()
                .gap(space::S2)
                .child(
                    div()
                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                        .child(format!("{} read", members.len())),
                )
                .children(members.iter().map(|m| {
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .type_style(text::CAPTION, text::STRONG, color::TEXT)
                                .child(m.title.clone()),
                        )
                        .child(
                            div()
                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                .truncate()
                                .child(m.line.clone()),
                        )
                })),
            Some(Err(err)) => div()
                .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                .child(err.clone()),
        };
        let can_save = matches!(e.check, Some(Ok(_)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::S5)
            .p(space::S9)
            .rounded(radius::SIDE_CARD)
            .bg(color::VEIL)
            .child(
                div()
                    .type_style(px(22.), text::STRONG, color::TEXT)
                    .child(if e.id.is_some() {
                        "Edit team"
                    } else {
                        "Paste a team"
                    }),
            )
            .child(field(
                Input::new(&e.name).appearance(false).into_any_element(),
            ))
            .child(
                Segmented::new("team-format", &["Singles", "Doubles"], e.doubles as usize)
                    .on_select(move |i, w, cx| format(&i, w, cx)),
            )
            .child(field(
                Textarea::new(&e.paste)
                    .appearance(false)
                    .h(px(200.))
                    .into_any_element(),
            ))
            .child(
                div()
                    .id("read-back")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(read_back),
            )
            .when_some(e.error.clone(), |el, err| {
                el.child(
                    div()
                        .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                        .child(err),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(space::S3)
                    .child(
                        Button::new("editor-cancel", "Cancel")
                            .compact()
                            .on_click(cancel),
                    )
                    .when(can_save, |el| {
                        el.child(
                            Button::new("editor-save", "Save team")
                                .primary()
                                .compact()
                                .on_click(save),
                        )
                    }),
            )
            .into_any_element()
    }

    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.editor = None;
        self.scan = Some(self.backend.scan(true));
        self.scan_poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(700))
                    .await;
                let going = this
                    .update(cx, |this, cx| {
                        if this.scan.is_none() {
                            return false;
                        }
                        this.scan = Some(this.backend.scan_state());
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !going {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn stop_scan(&mut self, cx: &mut Context<Self>) {
        self.backend.scan(false);
        self.scan = None;
        self.scan_poll = None;
        cx.notify();
    }

    fn scan_panel(&self, d: &ScanData, cx: &mut Context<Self>) -> AnyElement {
        let cancel = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.stop_scan(cx));
        let paste = d.paste.clone();
        let save = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
            this.stop_scan(cx);
            this.open_editor_with(None, Some(paste.clone()), window, cx);
        });
        let tick = |done: bool, label: &str| {
            div()
                .type_style(
                    text::PILL,
                    text::REGULAR,
                    if done { color::HP_OK } else { color::SOFT },
                )
                .child(if done {
                    format!("{label} ✓")
                } else {
                    format!("{label}…")
                })
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::S4)
            .p(space::S9)
            .rounded(radius::SIDE_CARD)
            .bg(color::VEIL)
            .child(
                div()
                    .type_style(px(22.), text::STRONG, color::TEXT)
                    .child("Scan from game"),
            )
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child("In the game, open Box, pick a member of your team and choose Check Summary. Then use the arrows to go through the rest. Duelnote reads each one as it shows. Held items aren't on that screen: add them in the paste before saving."),
            )
            .children(d.members.iter().map(|m| {
                div()
                    .flex()
                    .items_center()
                    .gap(space::S5)
                    .px(space::S4)
                    .py(space::S3)
                    .child(MemberChip::new(Some(m.species.clone())))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                    .child(m.species.clone()),
                            )
                            .when_some(m.ability.clone(), |el, a| {
                                el.child(
                                    div()
                                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                        .child(a),
                                )
                            }),
                    )
                    .child(tick(m.stats, "Stats"))
                    .child(tick(m.moves, "Moves"))
            }))
            .child(div().flex_1())
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child(d.note.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S3)
                    .child(Button::new("scan-cancel", "Cancel").compact().on_click(cancel))
                    .when(!d.members.is_empty(), |el| {
                        el.child(
                            Button::new("scan-save", "Save team")
                                .primary()
                                .compact()
                                .on_click(save),
                        )
                    }),
            )
            .into_any_element()
    }

    fn side_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(d) = &self.scan {
            return Some(self.scan_panel(d, cx));
        }
        if let Some(e) = &self.editor {
            return Some(self.editor_panel(e, cx));
        }
        let t = self.selected_card()?;
        Some(self.detail(t, cx))
    }
}

impl Render for TeamsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bp = Breakpoint::for_width(window.viewport_size().width);
        let narrow = bp == Breakpoint::Narrow;
        let edge = if narrow {
            layout::EDGE_NARROW
        } else {
            layout::EDGE
        };
        let side_by_side = bp >= Breakpoint::Standard;
        if side_by_side && self.editor.is_none() && self.selected_card().is_none() {
            self.selected = self.shown(cx).first().map(|t| t.team);
        }
        let toolbar = self.toolbar(cx);
        let panel = self.side_panel(cx);
        let cols = if narrow { 1 } else { 2 };
        let body = if side_by_side || panel.is_none() {
            let list = self.list(cols, cx);
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap(space::S10)
                .px(edge)
                .pt(space::S7)
                .pb(space::S10)
                .child(
                    div()
                        .id("teams-list")
                        .flex_1()
                        .min_w_0()
                        .overflow_y_scrollbar()
                        .child(list),
                )
                .when_some(panel, |el, p| {
                    el.child(div().w(PANEL_W).flex_none().child(p))
                })
                .into_any_element()
        } else {
            // Narrower windows show the panel in place of the list.
            let back = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                this.selected = None;
                this.editor = None;
                cx.notify();
            });
            div()
                .id("teams-panel")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .gap(space::S5)
                .px(edge)
                .pt(space::S7)
                .pb(space::S10)
                .child(div().child(Button::new("teams-back", "Back").compact().on_click(back)))
                .children(panel)
                .into_any_element()
        };
        backdrop()
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(color::TEXT)
            .text_size(text::BODY)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(
                        AppBar::new(Step::Review, div())
                            .page(Page::Teams)
                            .narrow(narrow),
                    )
                    .child(div().px(edge).pt(space::S9).child(toolbar))
                    .child(body),
            )
    }
}
