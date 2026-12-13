//! Team cards, the unsaved-team banner and the team detail panel.

use super::primitives::{Backing, Pressable};
use std::rc::Rc;

use gpui_component::scroll::ScrollableElement;
use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{Button, Side, TextStyleExt, picture, species_picture};
use crate::{
    model::{MemberData, TeamTagData},
    theme::{color, radius, space, text},
};

/// One muted Direction I coloured tag pill reused across team cards, detail,
/// the team builder, and the Team Preview match picker.
pub fn team_tag_pill(name: impl Into<SharedString>, tag_color: &str) -> Div {
    let (fg, wash, border) = color::tag_palette(tag_color);
    div()
        .flex()
        .items_center()
        .gap(space::S1)
        .px(space::S3)
        .py(px(2.))
        .rounded(radius::PILL)
        .bg(wash)
        .border_1()
        .border_color(border)
        .child(div().size(px(6.)).rounded(radius::PILL).bg(fg))
        .child(
            div()
                .type_style(text::PILL, text::STRONG, fg)
                .child(name.into()),
        )
}

type Click = Rc<dyn Fn(&mut Window, &mut App)>;

/// Two letters for a species without a picture: "Garchomp" -> "Ga".
fn initials(name: &str) -> String {
    name.chars().take(2).collect()
}

/// A round member chip: the species' initials, or "?" for one not seen yet.
#[derive(IntoElement)]
pub struct MemberChip {
    name: Option<SharedString>,
    size: Pixels,
    side: Side,
}

impl MemberChip {
    pub fn new(name: Option<impl Into<SharedString>>) -> Self {
        Self {
            name: name.map(Into::into),
            size: px(30.),
            side: Side::You,
        }
    }

    /// Their members take their colour.
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
}

impl RenderOnce for MemberChip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let chip = div()
            .size(self.size)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::PILL);
        match self.name {
            Some(name) => {
                if let Some(path) = species_picture(&name, cx) {
                    div()
                        .size(self.size)
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(picture(&path, self.size))
                } else {
                    chip.bg(match self.side {
                        Side::You => color::YOU_TINT,
                        Side::Them => color::THEM_TINT,
                    })
                    .type_style(text::PILL, text::STRONG, self.side.color())
                    .child(initials(&name))
                }
            }
            None => chip
                .border_1()
                .border_color(color::VEIL_2)
                .type_style(text::PILL, text::STRONG, color::MUTE)
                .child("?"),
        }
    }
}

fn star(on: bool) -> Div {
    div()
        .type_style(
            text::NAME_COMPACT,
            text::REGULAR,
            if on { color::HP_WARN } else { color::MUTE },
        )
        .child(if on { "★" } else { "☆" })
}

/// One team in a list: name, star or Save, members, format, record and when.
#[derive(IntoElement)]
pub struct TeamCard {
    id: ElementId,
    name: SharedString,
    members: Vec<Option<String>>,
    tags: Vec<TeamTagData>,
    meta: Vec<SharedString>,
    record: Option<(u32, u32)>,
    favourite: bool,
    saved: bool,
    selected: bool,
    on_click: Option<Click>,
    on_star: Option<Click>,
    on_save: Option<Click>,
}

impl TeamCard {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            members: Vec::new(),
            tags: Vec::new(),
            meta: Vec::new(),
            record: None,
            favourite: false,
            saved: true,
            selected: false,
            on_click: None,
            on_star: None,
            on_save: None,
        }
    }

    pub fn members(mut self, members: Vec<Option<String>>) -> Self {
        self.members = members;
        self
    }

    pub fn tags(mut self, tags: Vec<TeamTagData>) -> Self {
        self.tags = tags;
        self
    }

    /// Format, then when it was used.
    pub fn meta(mut self, format: &str, record: Option<(u32, u32)>, when: &str) -> Self {
        self.meta = vec![format.to_string().into(), when.to_string().into()];
        self.record = record;
        self
    }

    pub fn favourite(mut self, on: bool) -> Self {
        self.favourite = on;
        self
    }

    /// Not saved: a Save button takes the star's place.
    pub fn unsaved(mut self) -> Self {
        self.saved = false;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    pub fn on_star(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_star = Some(Rc::new(f));
        self
    }

    pub fn on_save(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_save = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for TeamCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let corner = if self.saved {
            let on_star = self.on_star.clone();
            div()
                .id(("star", id_hash(&id)))
                .px(space::S2)
                .rounded(radius::PILL)
                .pressable(Backing::Clear)
                .child(star(self.favourite))
                .when_some(on_star, |el, f| {
                    el.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        f(window, cx)
                    })
                })
                .into_any_element()
        } else {
            let on_save = self.on_save.clone();
            Button::new(("save", id_hash(&id)), "Save")
                .primary()
                .compact()
                .when_some(on_save, |b, f| {
                    b.on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        f(window, cx)
                    })
                })
                .into_any_element()
        };
        let mut meta =
            div()
                .flex()
                .gap(space::S5)
                .type_style(text::CAPTION, text::REGULAR, color::SOFT);
        if let Some(format) = self.meta.first().filter(|s| !s.is_empty()) {
            meta = meta.child(format.clone());
        }
        if let Some((w, l)) = self.record.filter(|(w, l)| w + l > 0) {
            meta = meta.child(
                div()
                    .flex()
                    .child(
                        div()
                            .type_style(text::CAPTION, text::STRONG, color::TEXT)
                            .child(w.to_string()),
                    )
                    .child(format!("–{l}")),
            );
        }
        if let Some(when) = self.meta.get(1) {
            meta = meta.child(when.clone());
        }
        let on_click = self.on_click.clone();
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap(space::S3)
            .px(space::S8)
            .py(space::S6)
            .rounded(radius::OPTION)
            .bg(if self.selected {
                color::VEIL_2
            } else {
                color::VEIL
            })
            .when(self.selected, |el| el.border_1().border_color(color::YOU))
            .map(|el| {
                if self.selected {
                    el.pressable_tint()
                } else {
                    el.pressable(Backing::Veil)
                }
            })
            .when_some(on_click, |el, f| {
                el.on_click(move |_, window, cx| f(window, cx))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space::S3)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .type_style(text::TITLE, text::STRONG, color::TEXT)
                            .child(self.name),
                    )
                    .child(div().flex_none().child(corner)),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S2)
                    .children(self.members.into_iter().map(MemberChip::new)),
            )
            .when(!self.tags.is_empty(), |el| {
                el.child(
                    div().flex().flex_wrap().gap(space::S2).children(
                        self.tags
                            .into_iter()
                            .map(|t| team_tag_pill(t.name, &t.color)),
                    ),
                )
            })
            .child(meta)
    }
}

fn id_hash(id: &ElementId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{id:?}").hash(&mut h);
    h.finish()
}

/// The offer to save a team played without a saved one.
#[derive(IntoElement)]
pub struct UnsavedTeamBanner {
    text: SharedString,
    members: Vec<Option<String>>,
    on_save: Option<Click>,
    on_dismiss: Option<Click>,
}

impl UnsavedTeamBanner {
    pub fn new(text: impl Into<SharedString>, members: Vec<Option<String>>) -> Self {
        Self {
            text: text.into(),
            members,
            on_save: None,
            on_dismiss: None,
        }
    }

    pub fn on_save(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_save = Some(Rc::new(f));
        self
    }

    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for UnsavedTeamBanner {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let save = self.on_save.clone();
        let dismiss = self.on_dismiss.clone();
        div()
            .flex()
            .items_center()
            .gap(space::S9)
            .px(space::S8)
            .py(space::S6)
            .rounded(radius::OPTION)
            .bg(color::CHECK_WASH)
            .border_1()
            .border_color(color::CHECK_EDGE)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(space::S2)
                    .child(
                        div()
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child("You played a team that isn't saved"),
                    )
                    .child(
                        div()
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child(self.text),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(space::S2)
                            .children(self.members.into_iter().map(MemberChip::new)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S3)
                    .child(
                        Button::new("banner-dismiss", "Dismiss")
                            .compact()
                            .when_some(dismiss, |b, f| b.on_click(move |_, w, cx| f(w, cx))),
                    )
                    .child(
                        Button::new("banner-save", "Save as a team")
                            .primary()
                            .compact()
                            .when_some(save, |b, f| b.on_click(move |_, w, cx| f(w, cx))),
                    ),
            )
    }
}

/// The selected team on the right: its sets, record and actions.
#[derive(IntoElement)]
pub struct TeamDetail {
    name: SharedString,
    favourite: Option<bool>,
    about: SharedString,
    tags_row: Option<AnyElement>,
    sets: Vec<MemberData>,
    record: Option<(u32, u32)>,
    actions: Vec<AnyElement>,
}

impl TeamDetail {
    pub fn new(name: impl Into<SharedString>, about: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            favourite: None,
            about: about.into(),
            tags_row: None,
            sets: Vec::new(),
            record: None,
            actions: Vec::new(),
        }
    }

    pub fn tags_row(mut self, el: impl IntoElement) -> Self {
        self.tags_row = Some(el.into_any_element());
        self
    }

    /// Saved teams show their star.
    pub fn favourite(mut self, on: bool) -> Self {
        self.favourite = Some(on);
        self
    }

    pub fn sets(mut self, sets: Vec<MemberData>) -> Self {
        self.sets = sets;
        self
    }

    pub fn record(mut self, wins: u32, losses: u32) -> Self {
        self.record = Some((wins, losses));
        self
    }

    /// Buttons along the bottom.
    pub fn action(mut self, button: impl IntoElement) -> Self {
        self.actions.push(button.into_any_element());
        self
    }
}

impl RenderOnce for TeamDetail {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(space::S6)
            .p(space::S9)
            .rounded(radius::SIDE_CARD)
            .bg(color::VEIL)
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(space::S4)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .type_style(px(21.), text::STRONG, color::TEXT)
                            .child(self.name),
                    )
                    .when_some(self.favourite, |el, on| {
                        el.child(div().flex_none().child(star(on)))
                    }),
            )
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child(self.about),
            )
            .when_some(self.tags_row, |el, row| el.child(row))
            .child(
                div()
                    .id("team-detail-sets")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(space::S4)
                    .children(self.sets.into_iter().map(|m| {
                        let species = if m.species.is_empty() {
                            m.title.split(" @ ").next().unwrap_or("").to_string()
                        } else {
                            m.species.clone()
                        };
                        let meta: Vec<String> = [m.ability.clone(), m.spread.clone()]
                            .into_iter()
                            .flatten()
                            .collect();
                        div()
                            .flex()
                            .items_start()
                            .gap(space::S4)
                            .px(space::S4)
                            .py(space::S3)
                            .rounded(radius::EVENT)
                            .bg(color::DEEP)
                            .child(div().pt(px(2.)).child(MemberChip::new(Some(species))))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(space::S1)
                                    .child(
                                        div()
                                            .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                            .child(m.title),
                                    )
                                    .when(!meta.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                                .child(meta.join(" · ")),
                                        )
                                    })
                                    .when(!m.moves.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(space::S1)
                                                .pt(px(2.))
                                                .children(m.moves.iter().cloned().map(|mv| {
                                                    div()
                                                        .px(space::S3)
                                                        .py(px(2.))
                                                        .rounded(radius::PILL)
                                                        .bg(color::VEIL_2)
                                                        .type_style(
                                                            text::PILL,
                                                            text::REGULAR,
                                                            color::TEXT,
                                                        )
                                                        .child(mv)
                                                })),
                                        )
                                    })
                                    .when(m.moves.is_empty() && !m.line.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                                .child(m.line),
                                        )
                                    }),
                            )
                    })),
            )
            .when_some(self.record.filter(|(w, l)| w + l > 0), |el, (w, l)| {
                el.child(
                    div()
                        .flex()
                        .gap(space::S2)
                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                        .child("Record")
                        .child(
                            div()
                                .type_style(text::CAPTION, text::STRONG, color::TEXT)
                                .child(format!("{w}–{l}")),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(space::S3)
                    .children(self.actions),
            )
    }
}

/// A notice with a title, a line and one action, outlined in the check colour.
#[derive(IntoElement)]
pub struct NoticeCard {
    title: SharedString,
    line: SharedString,
    action: Option<AnyElement>,
    detail: Vec<(SharedString, SharedString)>,
    note: Option<SharedString>,
    /// Outlined in the knock-out colour instead of the check colour.
    ko: bool,
}

impl NoticeCard {
    pub fn new(title: impl Into<SharedString>, line: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            line: line.into(),
            action: None,
            detail: Vec::new(),
            note: None,
            ko: false,
        }
    }

    /// Label and value rows under the line.
    pub fn detail(mut self, rows: Vec<(SharedString, SharedString)>) -> Self {
        self.detail = rows;
        self
    }

    /// A small note beside the title.
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn ko(mut self) -> Self {
        self.ko = true;
        self
    }

    pub fn action(mut self, button: impl IntoElement) -> Self {
        self.action = Some(button.into_any_element());
        self
    }
}

impl RenderOnce for NoticeCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (wash, edge) = if self.ko {
            (color::KO_WASH, color::KO_EDGE)
        } else {
            (color::CHECK_WASH, color::CHECK_EDGE)
        };
        let ko = self.ko;
        div()
            .flex()
            .items_center()
            .gap(space::S9)
            .px(space::S9)
            .py(space::S7)
            .rounded(radius::OPTION)
            .bg(wash)
            .border_1()
            .border_color(edge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(space::S1)
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .gap(space::S5)
                            .child(
                                div()
                                    .type_style(text::LABEL, text::STRONG, color::TEXT)
                                    .child(self.title),
                            )
                            .children(self.note.map(|n| {
                                div()
                                    .type_style(text::PILL, text::REGULAR, color::SOFT)
                                    .child(n)
                            })),
                    )
                    .child(
                        div()
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child(self.line),
                    )
                    .children(self.detail.into_iter().enumerate().map(move |(i, (k, v))| {
                        div()
                            .flex()
                            .gap(space::S5)
                            .child(
                                div()
                                    .w(px(64.))
                                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                    .child(k),
                            )
                            .child(
                                div()
                                    .type_style(
                                        text::CAPTION,
                                        text::STRONG,
                                        if ko && i > 0 { color::KO } else { color::TEXT },
                                    )
                                    .child(v),
                            )
                    })),
            )
            .children(self.action)
    }
}
