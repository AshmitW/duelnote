//! Teams: saved teams (favourites pinned to the top), teams played lately,
//! guided empty state, and the full-width Visual Team Builder.

use std::rc::Rc;

use gpui_component::scroll::ScrollableElement;
use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    prelude::FluentBuilder,
    *,
};

use crate::{
    assets::Icon,
    components::*,
    model::{Backend, ScanData, TeamAction, TeamCardData, TeamRef, TeamsData},
    screens::team_builder::{BuilderMode, TeamBuilderView},
    theme::{color, glow, layout, layout::Breakpoint, radius, space, text},
};

/// Width of the detail and scan panel beside the library grid.
const PANEL_W: Pixels = px(400.);

pub struct TeamsView {
    backend: Rc<dyn Backend>,
    data: TeamsData,
    /// 0 saved, 1 recent.
    tab: usize,
    /// Show favourites only.
    fav_only: bool,
    /// Active custom tag filter (`None` = all tags).
    tag_filter: Option<i64>,
    search: Entity<InputState>,
    selected: Option<TeamRef>,
    /// Full-width visual / paste team builder when open.
    builder: Option<Entity<TeamBuilderView>>,
    /// Scan from game, while it runs.
    scan: Option<ScanData>,
    scan_poll: Option<Task<()>>,
    /// `Manage tags…` modal/popover open.
    manage_tags: bool,
    new_tag_name: Entity<InputState>,
    new_tag_color: String,
    editing_tag: Option<(i64, String)>,
    edit_tag_name: Entity<InputState>,
    confirm_delete: Option<i64>,
    error: Option<String>,
    _subscription: Subscription,
}

impl TeamsView {
    pub fn new(backend: Rc<dyn Backend>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Team name, species or tag"));
        let new_tag_name = cx.new(|cx| InputState::new(window, cx).placeholder("New tag name"));
        let edit_tag_name = cx.new(|cx| InputState::new(window, cx).placeholder("Tag name"));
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
            fav_only: false,
            tag_filter: None,
            search,
            selected: None,
            builder: None,
            scan: None,
            scan_poll: None,
            manage_tags: false,
            new_tag_name,
            new_tag_color: "sky".into(),
            editing_tag: None,
            edit_tag_name,
            confirm_delete: None,
            error: None,
            _subscription,
        }
    }

    pub fn show_recent(&mut self, cx: &mut Context<Self>) {
        self.tab = 1;
        self.builder = None;
        cx.notify();
    }

    pub fn new_team(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_builder(None, None, BuilderMode::Visual, window, cx);
    }

    pub fn paste_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_builder(None, None, BuilderMode::Paste, window, cx);
    }

    /// Demo hook for deterministic DP-5 verification screenshots.
    pub fn demo_builder(&mut self, preset: &str, window: &mut Window, cx: &mut Context<Self>) {
        let demo_paste = match preset {
            "palafin" => concat!(
                "Palafin (M) @ Choice Band\n",
                "Ability: Zero to Hero\n",
                "SPs: 2 HP / 32 Atk / 32 Spe\n",
                "Adamant Nature\n",
                "- Jet Punch\n",
                "- Wave Crash\n",
                "- Flip Turn\n",
                "- Close Combat\n",
                "\n",
                "Garchomp (F) @ Garchompite Z\n",
                "Ability: Rough Skin\n",
                "SPs: 2 HP / 32 Atk / 32 Spe\n",
                "Jolly Nature\n",
                "- Earthquake\n",
                "- Scale Shot\n",
                "- Swords Dance\n",
                "- Protect\n",
                "\n",
                "Incineroar @ Sitrus Berry\n",
                "Ability: Intimidate\n",
                "SPs: 32 HP / 14 Def / 20 SpD\n",
                "Careful Nature\n",
                "- Fake Out\n",
                "- Flare Blitz\n",
                "- Darkest Lariat\n",
                "- Parting Shot\n",
            ),
            _ => concat!(
                "Garchomp (F) @ Garchompite Z\n",
                "Ability: Rough Skin\n",
                "SPs: 2 HP / 32 Atk / 32 Spe\n",
                "Jolly Nature\n",
                "- Earthquake\n",
                "- Scale Shot\n",
                "- Swords Dance\n",
                "- Protect\n",
                "\n",
                "Palafin (M) @ Choice Band\n",
                "Ability: Zero to Hero\n",
                "SPs: 2 HP / 32 Atk / 32 Spe\n",
                "Adamant Nature\n",
                "- Jet Punch\n",
                "- Wave Crash\n",
                "- Flip Turn\n",
                "- Close Combat\n",
                "\n",
                "Incineroar @ Sitrus Berry\n",
                "Ability: Intimidate\n",
                "SPs: 32 HP / 14 Def / 20 SpD\n",
                "Careful Nature\n",
                "- Fake Out\n",
                "- Flare Blitz\n",
                "- Darkest Lariat\n",
                "- Parting Shot\n",
                "\n",
                "Gardevoir @ Choice Scarf\n",
                "Ability: Trace\n",
                "SPs: 2 HP / 32 SpA / 32 Spe\n",
                "Timid Nature\n",
                "- Moonblast\n",
                "- Psychic\n",
                "- Shadow Ball\n",
                "- Trick\n",
            ),
        };
        let mode = if preset == "paste" {
            BuilderMode::Paste
        } else {
            BuilderMode::Visual
        };
        let name = if preset == "palafin" {
            "Palafin Balance".to_string()
        } else {
            "Mega Garchomp Balance".to_string()
        };
        self.open_builder_raw(
            None,
            name,
            true,
            Vec::new(),
            demo_paste.to_string(),
            mode,
            window,
            cx,
        );
        if let Some(b) = &self.builder {
            b.update(cx, |view, cx| match preset {
                "base" => view.preview_form_for_demo(None, cx),
                "megaz" => view.preview_form_for_demo(Some("Garchomp-Mega-Z"), cx),
                "palafin" => view.preview_form_for_demo(Some("Palafin-Hero"), cx),
                "compare" => {
                    view.preview_form_for_demo(None, cx);
                    view.open_compare_for_demo(cx);
                }
                "typechart" => {
                    view.preview_form_for_demo(None, cx);
                    view.open_typechart_for_demo(cx);
                }
                "pasteset" => {
                    view.preview_form_for_demo(None, cx);
                    view.open_paste_set_for_demo(
                        concat!(
                            "Dragonite @ Choice Band\n",
                            "Ability: Multiscale\n",
                            "SPs: 2 HP / 32 Atk / 32 Spe\n",
                            "Adamant Nature\n",
                            "- Extreme Speed\n",
                            "- Outrage\n",
                            "- Earthquake\n",
                            "- Fire Punch",
                        ),
                        window,
                        cx,
                    );
                }
                "pasteset-err" => {
                    view.preview_form_for_demo(None, cx);
                    view.open_paste_set_for_demo(
                        concat!(
                            "Garchomp @ Garchompite Z\n",
                            "Ability: Rough Skin\n",
                            "SPs: 2 HP / 32 Atk / 32 Spe\n",
                            "Jolly Nature\n",
                            "- Earthquake\n",
                            "- Spore",
                        ),
                        window,
                        cx,
                    );
                }
                _ => {}
            });
        }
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

    fn open_builder(
        &mut self,
        team: Option<&TeamCardData>,
        paste_override: Option<String>,
        mode: BuilderMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, name, own_paste, doubles, tag_ids) = match team {
            Some(t) => match t.team {
                TeamRef::Saved(id) => (
                    Some(id),
                    t.name.clone(),
                    t.paste.clone(),
                    t.doubles,
                    t.tags.iter().map(|tag| tag.id).collect(),
                ),
                TeamRef::Unsaved(_) => {
                    (None, String::new(), t.paste.clone(), t.doubles, Vec::new())
                }
            },
            None => (None, String::new(), String::new(), true, Vec::new()),
        };
        let paste = paste_override.unwrap_or(own_paste);
        self.open_builder_raw(id, name, doubles, tag_ids, paste, mode, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn open_builder_raw(
        &mut self,
        id: Option<i64>,
        name: String,
        doubles: bool,
        tag_ids: Vec<i64>,
        paste: String,
        mode: BuilderMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scan = None;
        self.scan_poll = None;
        self.manage_tags = false;
        let weak = cx.entity().downgrade();
        let backend = self.backend.clone();
        let available_tags = self.data.tags.clone();
        let builder = cx.new(|cx| {
            let mut view = TeamBuilderView::new(
                backend,
                id,
                name,
                doubles,
                available_tags,
                tag_ids,
                paste,
                mode,
                window,
                cx,
            );
            let w_save = weak.clone();
            view.on_save(move |id, name, doubles, paste, tag_ids, _window, cx| {
                let _ = w_save.update(cx, |this, cx| {
                    let action = match id {
                        Some(id) => TeamAction::Update {
                            id,
                            name,
                            doubles,
                            paste,
                            tag_ids,
                        },
                        None => TeamAction::Create {
                            name,
                            doubles,
                            paste,
                            tag_ids,
                        },
                    };
                    match this.backend.team_action(action) {
                        Ok(data) => {
                            this.data = data;
                            this.builder = None;
                            this.tab = 0;
                            if let Some(id) = id {
                                this.selected = Some(TeamRef::Saved(id));
                            } else {
                                this.selected = this.data.saved.first().map(|t| t.team);
                            }
                            cx.notify();
                        }
                        Err(err) => {
                            if let Some(b) = &this.builder {
                                b.update(cx, |view, cx| view.set_error(err, cx));
                            }
                        }
                    }
                });
            });
            let w_cancel = weak.clone();
            view.on_cancel(move |_window, cx| {
                let _ = w_cancel.update(cx, |this, cx| {
                    this.builder = None;
                    cx.notify();
                });
            });
            view
        });
        self.builder = Some(builder);
        cx.notify();
    }

    fn shown(&self, cx: &App) -> Vec<TeamCardData> {
        let search = self.search.read(cx).value().trim().to_lowercase();
        let list = if self.tab == 0 {
            &self.data.saved
        } else {
            &self.data.recent
        };
        list.iter()
            .filter(|t| !self.fav_only || t.favourite)
            .filter(|t| {
                self.tag_filter
                    .is_none_or(|tid| t.tags.iter().any(|tag| tag.id == tid))
            })
            .filter(|t| {
                search.is_empty()
                    || t.name.to_lowercase().contains(&search)
                    || t.members
                        .iter()
                        .flatten()
                        .any(|m| m.to_lowercase().contains(&search))
                    || t.tags
                        .iter()
                        .any(|tag| tag.name.to_lowercase().contains(&search))
            })
            .cloned()
            .collect()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let tab = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            this.tab = *i;
            cx.notify();
        });
        let new_team = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
            this.selected = None;
            this.open_builder(None, None, BuilderMode::Visual, window, cx);
        });
        let toggle_manage = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.manage_tags = !this.manage_tags;
            this.editing_tag = None;
            cx.notify();
        });
        let all_active = !self.fav_only && self.tag_filter.is_none();
        let pill_btn = |id: ElementId, label: String, active: bool| {
            div()
                .id(id)
                .cursor_pointer()
                .px(space::S4)
                .py(space::S2)
                .rounded(radius::PILL)
                .bg(if active { color::VEIL_2 } else { color::VEIL })
                .when(active, |el| {
                    el.border_1().border_color(color::YOU_SOFT_EDGE)
                })
                .type_style(
                    text::CAPTION,
                    if active { text::STRONG } else { text::REGULAR },
                    if active { color::TEXT } else { color::SOFT },
                )
                .child(label)
        };
        let mut filters = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::S2)
            .child(
                pill_btn("filter-all".into(), "All".into(), all_active).on_click(cx.listener(
                    |this: &mut Self, _: &ClickEvent, _, cx| {
                        this.fav_only = false;
                        this.tag_filter = None;
                        cx.notify();
                    },
                )),
            )
            .child(
                pill_btn("filter-fav".into(), "★ Favourites".into(), self.fav_only).on_click(
                    cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                        this.fav_only = !this.fav_only;
                        cx.notify();
                    }),
                ),
            );
        for tag in &self.data.tags {
            let tid = tag.id;
            let active = self.tag_filter == Some(tid);
            let (fg, wash, border) = color::tag_palette(&tag.color);
            filters = filters.child(
                div()
                    .id(("filter-tag", tid as usize))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(space::S2)
                    .px(space::S4)
                    .py(space::S2)
                    .rounded(radius::PILL)
                    .bg(if active { wash } else { color::VEIL })
                    .border_1()
                    .border_color(if active { border } else { color::HAIR })
                    .on_click(cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                        this.tag_filter = if this.tag_filter == Some(tid) {
                            None
                        } else {
                            Some(tid)
                        };
                        cx.notify();
                    }))
                    .child(div().size(px(7.)).rounded(radius::PILL).bg(fg))
                    .child(
                        div()
                            .type_style(
                                text::CAPTION,
                                if active { text::STRONG } else { text::REGULAR },
                                if active { fg } else { color::SOFT },
                            )
                            .child(tag.name.clone()),
                    ),
            );
        }
        filters = filters.child(
            Button::new("manage-tags", "Manage tags…")
                .compact()
                .on_click(toggle_manage),
        );

        div()
            .flex()
            .flex_col()
            .gap(space::S4)
            .child(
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
                            .min_w(px(180.))
                            .max_w(px(280.))
                            .h(px(34.))
                            .px(space::S5)
                            .flex()
                            .items_center()
                            .rounded(radius::PILL)
                            .bg(color::VEIL)
                            .text_size(text::SECONDARY)
                            .child(Input::new(&self.search).appearance(false).cleanable(true)),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("scan-team", "Scan from game")
                            .compact()
                            .on_click(cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                                this.start_scan(cx)
                            })),
                    )
                    .child(
                        Button::new("new-team", "New team")
                            .primary()
                            .compact()
                            .on_click(new_team),
                    ),
            )
            .child(filters)
    }

    fn manage_tags_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let close_backdrop = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.manage_tags = false;
            this.editing_tag = None;
            cx.notify();
        });
        let close = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.manage_tags = false;
            this.editing_tag = None;
            cx.notify();
        });
        let create = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
            let name = this.new_tag_name.read(cx).value().trim().to_string();
            let color = this.new_tag_color.clone();
            if this.act(TeamAction::CreateTag { name, color }, cx) {
                this.new_tag_name
                    .update(cx, |s, cx| s.set_value(String::new(), window, cx));
            }
        });
        type PickColor = Rc<dyn Fn(String, &mut Window, &mut App)>;
        let swatches = |prefix: &'static str, selected: &str, on_pick: PickColor| {
            let mut row = div().flex().items_center().gap(space::S2);
            for (idx, (key, _label)) in color::TAG_COLORS.iter().enumerate() {
                let (fg, _, _) = color::tag_palette(key);
                let active = selected == *key;
                let cb = on_pick.clone();
                let k = (*key).to_string();
                row = row.child(
                    div()
                        .id((prefix, idx))
                        .cursor_pointer()
                        .size(px(18.))
                        .rounded(radius::PILL)
                        .bg(fg)
                        .when(active, |el| el.border_2().border_color(color::TEXT))
                        .on_click(move |_, w, cx| cb(k.clone(), w, cx)),
                );
            }
            row
        };
        let weak = cx.entity().downgrade();
        let pick_new_color: PickColor = Rc::new(move |c, _w, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.new_tag_color = c;
                cx.notify();
            });
        });

        let mut rows = div().flex().flex_col().gap(space::S3);
        if self.data.tags.is_empty() {
            rows = rows.child(
                div()
                    .py(space::S4)
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child("No tags yet. Create one below to organise your teams."),
            );
        }
        for tag in &self.data.tags {
            let tid = tag.id;
            let is_editing = self
                .editing_tag
                .as_ref()
                .is_some_and(|(eid, _)| *eid == tid);
            if is_editing {
                let cur_color = self
                    .editing_tag
                    .as_ref()
                    .map(|(_, c)| c.clone())
                    .unwrap_or_else(|| tag.color.clone());
                let w_color = cx.entity().downgrade();
                let pick_edit_color: PickColor = Rc::new(move |c, _w, cx| {
                    let _ = w_color.update(cx, |this, cx| {
                        if let Some((eid, _)) = &this.editing_tag {
                            this.editing_tag = Some((*eid, c));
                            cx.notify();
                        }
                    });
                });
                let save_edit = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                    let name = this.edit_tag_name.read(cx).value().trim().to_string();
                    let color = this
                        .editing_tag
                        .as_ref()
                        .map(|(_, c)| c.clone())
                        .unwrap_or_else(|| "slate".into());
                    if this.act(
                        TeamAction::UpdateTag {
                            id: tid,
                            name,
                            color,
                        },
                        cx,
                    ) {
                        this.editing_tag = None;
                    }
                });
                let cancel_edit = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                    this.editing_tag = None;
                    cx.notify();
                });
                rows = rows.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(space::S3)
                        .p(space::S4)
                        .rounded(radius::EVENT)
                        .bg(color::VEIL)
                        .border_1()
                        .border_color(color::HAIR)
                        .child(
                            div()
                                .h(px(32.))
                                .px(space::S4)
                                .flex()
                                .items_center()
                                .rounded(radius::PILL)
                                .bg(color::DEEP)
                                .border_1()
                                .border_color(color::HAIR)
                                .text_size(text::SECONDARY)
                                .child(Input::new(&self.edit_tag_name).appearance(false)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(space::S3)
                                .child(swatches("edit-tag-color", &cur_color, pick_edit_color))
                                .child(
                                    div()
                                        .flex()
                                        .gap(space::S2)
                                        .child(
                                            Button::new("tag-edit-cancel", "Cancel")
                                                .compact()
                                                .on_click(cancel_edit),
                                        )
                                        .child(
                                            Button::new("tag-edit-save", "Save")
                                                .primary()
                                                .compact()
                                                .on_click(save_edit),
                                        ),
                                ),
                        ),
                );
            } else {
                let tag_name = tag.name.clone();
                let tag_color = tag.color.clone();
                let start_edit = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                    this.editing_tag = Some((tid, tag_color.clone()));
                    this.edit_tag_name.update(cx, |s, cx| {
                        s.set_value(tag_name.clone(), window, cx);
                    });
                    cx.notify();
                });
                let delete = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                    if this.tag_filter == Some(tid) {
                        this.tag_filter = None;
                    }
                    this.act(TeamAction::DeleteTag(tid), cx);
                });
                let count_label = if tag.count == 1 {
                    "1 team".to_string()
                } else {
                    format!("{} teams", tag.count)
                };
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(space::S3)
                        .px(space::S4)
                        .py(space::S3)
                        .rounded(radius::EVENT)
                        .bg(color::VEIL)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(space::S3)
                                .child(team_tag_pill(tag.name.clone(), &tag.color))
                                .child(
                                    div()
                                        .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                                        .child(count_label),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(space::S2)
                                .child(
                                    Button::new(("tag-edit", tid as usize), "Edit")
                                        .compact()
                                        .on_click(start_edit),
                                )
                                .child(
                                    Button::new(("tag-del", tid as usize), "Delete")
                                        .compact()
                                        .on_click(delete),
                                ),
                        ),
                );
            }
        }

        div()
            .id("manage-tags-backdrop")
            .absolute()
            .inset_0()
            .bg(color::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            .on_click(close_backdrop)
            .child(
                div()
                    .id("manage-tags-card")
                    .w(px(460.))
                    .max_h(px(560.))
                    .p(space::S8)
                    .rounded(radius::PANEL)
                    .bg(color::DEEP)
                    .border_1()
                    .border_color(color::HAIR)
                    .flex()
                    .flex_col()
                    .gap(space::S5)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .type_style(text::TITLE, text::STRONG, color::TEXT)
                                    .child("Manage tags"),
                            )
                            .child(
                                Button::new("manage-tags-close", "Done")
                                    .compact()
                                    .on_click(close),
                            ),
                    )
                    .when_some(self.error.clone(), |el, e| {
                        el.child(
                            div()
                                .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                                .child(e),
                        )
                    })
                    .child(
                        div()
                            .id("manage-tags-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(rows),
                    )
                    .child(
                        div()
                            .pt(space::S3)
                            .border_t_1()
                            .border_color(color::HAIR)
                            .flex()
                            .flex_col()
                            .gap(space::S3)
                            .child(
                                div()
                                    .h(px(34.))
                                    .px(space::S4)
                                    .flex()
                                    .items_center()
                                    .rounded(radius::PILL)
                                    .bg(color::NIGHT)
                                    .border_1()
                                    .border_color(color::HAIR)
                                    .text_size(text::SECONDARY)
                                    .child(Input::new(&self.new_tag_name).appearance(false)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(space::S3)
                                    .child(swatches(
                                        "new-tag-color",
                                        &self.new_tag_color,
                                        pick_new_color,
                                    ))
                                    .child(
                                        Button::new("tag-create", "+ Add")
                                            .primary()
                                            .compact()
                                            .on_click(create),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn empty_state(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let scan = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.start_scan(cx));
        let build = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
            this.open_builder(None, None, BuilderMode::Visual, window, cx);
        });
        let paste = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| {
            this.open_builder(None, None, BuilderMode::Paste, window, cx);
        });

        let hero_card = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::S9)
            .px(space::S10)
            .py(space::S9)
            .rounded(radius::SIDE_CARD)
            .bg(color::YOU_TINT)
            .border_1()
            .border_color(color::YOU_EDGE)
            .shadow(vec![glow::lifted(color::YOU_GLOW)])
            .child(
                div()
                    .size(px(56.))
                    .rounded(radius::THREAT)
                    .bg(color::YOU_TINT)
                    .border_1()
                    .border_color(color::YOU_SOFT_EDGE)
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .child(
                        svg()
                            .path(Icon::Phone.path())
                            .size(px(26.))
                            .text_color(color::YOU),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .flex()
                    .flex_col()
                    .gap(space::S2)
                    .child(
                        div()
                            .self_start()
                            .px(space::S4)
                            .py(px(2.))
                            .rounded(radius::PILL)
                            .bg(color::YOU)
                            .type_style(text::PILL, text::STRONG, color::NIGHT)
                            .child("Recommended"),
                    )
                    .child(
                        div()
                            .type_style(px(20.), text::STRONG, color::TEXT)
                            .child("Scan from game"),
                    )
                    .child(
                        div()
                            .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                            .child("Open Box → Check Summary on your phone or console and flip through your six. Duelnote reads each one's moves, ability, nature and Stat Points automatically."),
                    ),
            )
            .child(
                Button::new("empty-scan", "Start scanning")
                    .primary()
                    .on_click(scan),
            );

        type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
        let sub_card = |id: &'static str,
                        glyph: &'static str,
                        title: &'static str,
                        desc: &'static str,
                        btn_label: &'static str,
                        handler: ClickHandler| {
            div()
                .flex()
                .flex_col()
                .gap(space::S4)
                .p(space::S8)
                .rounded(radius::OPTION)
                .bg(color::VEIL)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::S4)
                        .child(
                            div()
                                .size(px(38.))
                                .rounded(radius::EVENT)
                                .bg(color::VEIL_2)
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_none()
                                .type_style(px(18.), text::STRONG, color::SOFT)
                                .child(glyph),
                        )
                        .child(
                            div()
                                .type_style(px(16.), text::STRONG, color::TEXT)
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                        .child(desc),
                )
                .child(
                    div().pt(space::S2).flex().child(
                        Button::new(id, btn_label)
                            .compact()
                            .on_click(move |ev, w, cx| handler(ev, w, cx)),
                    ),
                )
        };

        let sub_grid = div()
            .grid()
            .grid_cols(if narrow { 1 } else { 2 })
            .gap(space::S5)
            .child(sub_card(
                "empty-build",
                "+",
                "Build a team",
                "Pick your six visually — search species, items, abilities and moves, and tune Stat Points with live level 50 numbers.",
                "Build visually",
                Box::new(build),
            ))
            .child(sub_card(
                "empty-paste",
                "¶",
                "Paste a team",
                "Already have a Showdown or team builder paste? Drop it in and edit it visually or as text anytime.",
                "Paste text",
                Box::new(paste),
            ));

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(space::S8)
            .px(space::S8)
            .py(space::S10)
            .child(
                div()
                    .max_w(px(540.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(space::S3)
                    .child(
                        div()
                            .type_style(px(28.), text::STRONG, color::TEXT)
                            .child("Add your first team"),
                    )
                    .child(
                        div()
                            .text_center()
                            .type_style(text::BODY, text::REGULAR, color::SOFT)
                            .child("Duelnote needs your team's moves, abilities, items and Stat Points for accurate live damage ranges and threat warnings."),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(760.))
                    .flex()
                    .flex_col()
                    .gap(space::S5)
                    .child(hero_card)
                    .child(sub_grid),
            )
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                    .child("You can save as many teams as you like and star your favourites."),
            )
    }

    fn card(&self, t: &TeamCardData, key: &str, cx: &mut Context<Self>) -> TeamCard {
        let team = t.team;
        let select = cx.listener(move |this: &mut Self, _: &(), _, cx| {
            this.selected = Some(team);
            this.confirm_delete = None;
            cx.notify();
        });
        let format = match team {
            TeamRef::Saved(_) => "",
            TeamRef::Unsaved(_) => {
                if t.doubles {
                    "Doubles"
                } else {
                    "Singles"
                }
            }
        };
        let id = match team {
            TeamRef::Saved(id) => format!("{key}-saved-{id}"),
            TeamRef::Unsaved(id) => format!("{key}-unsaved-{id}"),
        };
        let card = TeamCard::new(SharedString::from(id), t.name.clone())
            .members(t.members.clone())
            .tags(t.tags.clone())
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

    fn list(&self, cols: usize, narrow: bool, cx: &mut Context<Self>) -> Div {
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
            if self.tab == 0 && self.data.saved.is_empty() {
                return list.child(self.empty_state(narrow, cx));
            }
            let message = match (self.tab, self.data.recent.is_empty()) {
                (1, true) => "No battles in the last 30 days.",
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
                let edit_visual =
                    cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                        this.open_builder(Some(&card), None, BuilderMode::Visual, window, cx);
                    });
                let card = t.clone();
                let edit_paste = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                    this.open_builder(Some(&card), None, BuilderMode::Paste, window, cx);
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
                if !self.data.tags.is_empty() {
                    let assigned: Vec<i64> = t.tags.iter().map(|tag| tag.id).collect();
                    let mut tag_row = div().flex().flex_wrap().items_center().gap(space::S2);
                    for tag in &self.data.tags {
                        let tid = tag.id;
                        let on = assigned.contains(&tid);
                        let (fg, wash, border) = color::tag_palette(&tag.color);
                        let mut next_ids = assigned.clone();
                        if on {
                            next_ids.retain(|&x| x != tid);
                        } else {
                            next_ids.push(tid);
                        }
                        let toggle = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                            this.act(
                                TeamAction::SetTeamTags {
                                    id,
                                    tag_ids: next_ids.clone(),
                                },
                                cx,
                            );
                        });
                        tag_row = tag_row.child(
                            div()
                                .id(("detail-tag", (id as usize) * 1000 + tid as usize))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(space::S1)
                                .px(space::S3)
                                .py(px(2.))
                                .rounded(radius::PILL)
                                .bg(if on { wash } else { color::DEEP })
                                .border_1()
                                .border_color(if on { border } else { color::HAIR })
                                .on_click(toggle)
                                .child(div().size(px(6.)).rounded(radius::PILL).bg(fg))
                                .child(
                                    div()
                                        .type_style(
                                            text::PILL,
                                            if on { text::STRONG } else { text::REGULAR },
                                            if on { fg } else { color::MUTE },
                                        )
                                        .child(tag.name.clone()),
                                ),
                        );
                    }
                    detail = detail.tags_row(tag_row);
                }
                detail = detail
                    .favourite(t.favourite)
                    .action(
                        Button::new("team-edit", "Edit")
                            .primary()
                            .compact()
                            .on_click(edit_visual),
                    )
                    .action(
                        Button::new("team-edit-paste", "Edit paste")
                            .compact()
                            .on_click(edit_paste),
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
                let card = t.clone();
                let open_builder =
                    cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                        this.open_builder(Some(&card), None, BuilderMode::Visual, window, cx);
                    });
                detail = detail
                    .action(
                        Button::new("team-save", "Save as a team")
                            .primary()
                            .compact()
                            .on_click(save),
                    )
                    .action(
                        Button::new("team-open-builder", "Open in builder")
                            .compact()
                            .on_click(open_builder),
                    )
                    .action(copy);
            }
        }
        detail.into_any_element()
    }

    pub fn start_scan(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.builder = None;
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
        let clear = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.scan = Some(this.backend.scan_clear());
            cx.notify();
        });
        let paste = d.paste.clone();
        let save = cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
            this.stop_scan(cx);
            this.open_builder(None, Some(paste.clone()), BuilderMode::Visual, window, cx);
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
                    .child("Open Box for held items, then flip through Check Summary (or Show Summary) for moves, ability, nature and Stat Points."),
            )
            .children(d.members.iter().enumerate().map(|(idx, m)| {
                let mut sub = Vec::new();
                if let Some(a) = &m.ability {
                    sub.push(a.clone());
                }
                if let Some(it) = &m.item {
                    sub.push(it.clone());
                }
                let sub_line = (!sub.is_empty()).then(|| sub.join(" · "));
                let sp_remove = m.species.clone();
                let on_remove = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                    this.scan = Some(this.backend.scan_remove(&sp_remove));
                    cx.notify();
                });
                div()
                    .flex()
                    .items_center()
                    .gap(space::S3)
                    .px(space::S3)
                    .py(space::S3)
                    .child(MemberChip::new(Some(m.species.clone())))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                    .truncate()
                                    .child(m.species.clone()),
                            )
                            .when_some(sub_line, |el, s| {
                                el.child(
                                    div()
                                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                        .truncate()
                                        .child(s),
                                )
                            }),
                    )
                    .child(tick(m.item.is_some(), "Item"))
                    .child(tick(m.stats, "Stats"))
                    .child(tick(m.moves, "Moves"))
                    .child(
                        div()
                            .id(("scan-remove", idx))
                            .cursor_pointer()
                            .px(space::S2)
                            .py(space::S1)
                            .rounded(radius::PILL)
                            .type_style(text::CAPTION, text::STRONG, color::SOFT)
                            .hover(|s| s.bg(color::HOVER_ON_VEIL).text_color(color::TEXT))
                            .on_click(on_remove)
                            .child("×"),
                    )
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
                    .flex_wrap()
                    .gap(space::S3)
                    .child(Button::new("scan-cancel", "Cancel").compact().on_click(cancel))
                    .when(!d.members.is_empty(), |el| {
                        el.child(
                            Button::new("scan-clear", "Clear all")
                                .compact()
                                .on_click(clear),
                        )
                        .child(
                            Button::new("scan-save", "Review & save")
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

        if let Some(builder) = &self.builder {
            return backdrop()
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
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .child(builder.clone()),
                        ),
                );
        }

        let totally_empty = self.tab == 0
            && self.data.saved.is_empty()
            && self.data.recent.is_empty()
            && self.data.banner.is_none()
            && self.scan.is_none();

        if totally_empty {
            return backdrop()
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
                        .child(
                            div()
                                .id("teams-empty-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .flex()
                                .flex_col()
                                .child(self.empty_state(narrow, cx)),
                        ),
                );
        }

        let side_by_side = bp >= Breakpoint::Standard;
        if side_by_side && self.selected_card().is_none() {
            self.selected = self.shown(cx).first().map(|t| t.team);
        }
        let toolbar = self.toolbar(cx);
        let panel = self.side_panel(cx);
        let cols = if narrow { 1 } else { 2 };
        let body = if side_by_side || panel.is_none() {
            let list = self.list(cols, narrow, cx);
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
                    el.child(div().w(PANEL_W).flex_none().min_h_0().child(p))
                })
                .into_any_element()
        } else {
            // Narrower windows show the panel in place of the list.
            let back = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                this.selected = None;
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
            .when(self.manage_tags, |el| el.child(self.manage_tags_modal(cx)))
    }
}
