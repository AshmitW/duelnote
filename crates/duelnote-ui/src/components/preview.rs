//! Team preview rows: a member with its usual set, or an unsure slot asking
//! which species it is.

use super::primitives::{Backing, Pressable};
use std::rc::Rc;

use gpui_kit::{
    component::input::{Input, InputState},
    prelude::FluentBuilder,
    *,
};

use super::{
    primitives::{Side, TextStyleExt, picture, picture_facing, species_picture},
    teams::MemberChip,
};
use crate::theme::{color, radius, space, text};

type Pick = Rc<dyn Fn(String, &mut Window, &mut App)>;
type Action = Rc<dyn Fn(&mut Window, &mut App)>;
/// A species search: its box, the matches so far, and what closes it.
type Search = (Entity<InputState>, Vec<(String, String)>, Action);

/// Species chips, the best guess first and filled, then "Something else…"
/// when the full list is offered.
fn choice_chips(
    choices: Vec<(String, String)>,
    pick: Option<Pick>,
    other: Option<Action>,
    cx: &App,
) -> Div {
    let chip =
        |id: ElementId, label: SharedString, pic: Option<std::path::PathBuf>, first: bool| {
            let has_pic = pic.is_some();
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(space::S1)
                .px(space::S5)
                .py(if has_pic { px(2.) } else { px(5.) })
                .when(has_pic, |el| el.pl(space::S1).pr(space::S4))
                .rounded(radius::PILL)
                .bg(if first { color::CHECK } else { color::VEIL_2 })
                .type_style(
                    text::CAPTION,
                    if first { text::STRONG } else { text::REGULAR },
                    if first { color::NIGHT } else { color::TEXT },
                )
                .map(|el| {
                    if first {
                        el.pressable_tint()
                    } else {
                        el.pressable(Backing::Raised)
                    }
                })
                .when_some(pic, |el, p| el.child(picture(&p, px(22.))))
                .child(label)
        };
    div()
        .flex_1()
        .flex()
        .flex_wrap()
        .gap(space::S2)
        .children(choices.into_iter().enumerate().map(|(i, (value, label))| {
            let pick = pick.clone();
            let pic = species_picture(&value, cx).or_else(|| species_picture(&label, cx));
            chip(("choice", i).into(), label.into(), pic, i == 0).when_some(pick, move |el, f| {
                el.on_click(move |_, w, cx| f(value.clone(), w, cx))
            })
        }))
        .when_some(other, |el, f| {
            el.child(
                chip("choice-other".into(), "Something else…".into(), None, false)
                    .on_click(move |_, w, cx| f(w, cx)),
            )
        })
}

/// The search over every species: its box, the matches so far, and Cancel.
fn search_body(
    input: Entity<InputState>,
    found: Vec<(String, String)>,
    pick: Option<Pick>,
    close: Action,
    theirs: bool,
    cx: &App,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap(space::S3)
        .child(
            div()
                .rounded(radius::PILL)
                .bg(color::VEIL_2)
                .px(space::S5)
                .child(Input::new(&input).appearance(false).cleanable(true)),
        )
        .child(
            choice_chips(found, pick, None, cx)
                .when(theirs, |el| el.justify_end())
                .child(
                    div()
                        .id("choice-cancel")
                        .px(space::S5)
                        .py(px(5.))
                        .rounded(radius::PILL)
                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                        .pressable(Backing::Clear)
                        .on_click(move |_, w, cx| close(w, cx))
                        .child("Cancel"),
                ),
        )
}

/// "Which one is <nickname>?": a battler whose species isn't known, with
/// chips for the likely ones, or a search over every species.
#[derive(IntoElement)]
pub struct AskBox {
    id: ElementId,
    theirs: bool,
    title: SharedString,
    line: SharedString,
    choices: Vec<(String, String)>,
    on_pick: Option<Pick>,
    on_other: Option<Action>,
    search: Option<Search>,
}

impl AskBox {
    pub fn new(
        id: impl Into<ElementId>,
        theirs: bool,
        title: impl Into<SharedString>,
        line: impl Into<SharedString>,
        choices: Vec<(String, String)>,
    ) -> Self {
        Self {
            id: id.into(),
            theirs,
            title: title.into(),
            line: line.into(),
            choices,
            on_pick: None,
            on_other: None,
            search: None,
        }
    }

    pub fn on_pick(mut self, f: Pick) -> Self {
        self.on_pick = Some(f);
        self
    }

    pub fn on_other(mut self, f: Action) -> Self {
        self.on_other = Some(f);
        self
    }

    /// Shows the search instead of the chips: its box, the species that
    /// match so far, and what closes it.
    pub fn search(
        mut self,
        input: Entity<InputState>,
        found: Vec<(String, String)>,
        close: Action,
    ) -> Self {
        self.search = Some((input, found, close));
        self
    }
}

impl RenderOnce for AskBox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let body = match self.search {
            Some((input, found, close)) => {
                search_body(input, found, self.on_pick, close, self.theirs, cx)
            }
            None => choice_chips(self.choices, self.on_pick, self.on_other, cx)
                .when(self.theirs, |el| el.justify_end()),
        };
        div()
            .id(self.id)
            .mt(space::S6)
            .px(space::S7)
            .py(space::S6)
            .rounded(radius::OPTION)
            .bg(color::CHECK_WASH)
            .border_1()
            .border_color(color::CHECK_EDGE)
            .when(self.theirs, |el| el.text_right())
            .child(
                div()
                    .type_style(text::TITLE, text::STRONG, color::TEXT)
                    .child(self.title),
            )
            .child(
                div()
                    .mb(space::S4)
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child(self.line),
            )
            .child(body)
    }
}

/// One preview row. Yours read left to right, theirs right to left.
#[derive(IntoElement)]
pub struct PreviewRow {
    id: ElementId,
    side: Side,
    name: Option<SharedString>,
    line: SharedString,
    choices: Vec<(String, String)>,
    on_pick: Option<Pick>,
    on_other: Option<Action>,
    search: Option<Search>,
    tag: Option<(SharedString, TagStyle)>,
}

/// How a row's tag looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagStyle {
    /// Yours, suggested to bring: filled with your colour.
    Bring,
    /// Theirs, a threat: red.
    Threat,
    /// Theirs, plain information such as how often it leads.
    Note,
}

impl PreviewRow {
    pub fn new(
        id: impl Into<ElementId>,
        side: Side,
        name: Option<impl Into<SharedString>>,
        line: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            side,
            name: name.map(Into::into),
            line: line.into(),
            choices: Vec::new(),
            on_pick: None,
            on_other: None,
            search: None,
            tag: None,
        }
    }

    pub fn tag(mut self, label: impl Into<SharedString>, style: TagStyle) -> Self {
        self.tag = Some((label.into(), style));
        self
    }

    /// An unsure slot: offer these (value, label) choices.
    pub fn choices(mut self, choices: Vec<(String, String)>) -> Self {
        self.choices = choices;
        self
    }

    pub fn on_pick(mut self, f: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }

    /// Adds a "Something else…" chip that opens the full list.
    pub fn on_other(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_other = Some(Rc::new(f));
        self
    }

    /// Shows the search over every species in place of the chips.
    pub fn search(
        mut self,
        input: Entity<InputState>,
        found: Vec<(String, String)>,
        close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.search = Some((input, found, Rc::new(close)));
        self
    }
}

impl RenderOnce for PreviewRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theirs = self.side == Side::Them;
        let asking = self.name.is_none()
            && (!self.choices.is_empty() || self.on_other.is_some() || self.search.is_some());
        let initials = self.name.clone().map(|n| n.to_string());
        let title = self.name.clone().unwrap_or_else(|| {
            if asking {
                "Which one is this?".into()
            } else {
                "Not known yet".into()
            }
        });
        let text_col = div()
            .flex()
            .flex_col()
            .when(theirs, |el| el.items_end())
            .when(!theirs, |el| el.items_start())
            .child(
                div()
                    .type_style(text::TITLE, text::STRONG, color::TEXT)
                    .child(title),
            )
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child(self.line),
            )
            .when_some(self.tag, |el, (label, style)| {
                let (bg, fg, weight) = match style {
                    TagStyle::Bring => (color::YOU, color::NIGHT, text::STRONG),
                    TagStyle::Threat => (color::LOW_WASH, color::HP_LOW, text::STRONG),
                    TagStyle::Note => (color::VEIL_2, color::SOFT, text::REGULAR),
                };
                el.child(
                    div()
                        .mt(space::S1)
                        .px(space::S3)
                        .py(px(2.))
                        .rounded(radius::PILL)
                        .bg(bg)
                        .type_style(text::PILL, weight, fg)
                        .child(label),
                )
            });
        let chips = match self.search {
            Some((input, found, close)) => {
                search_body(input, found, self.on_pick.clone(), close, theirs, cx)
            }
            None => choice_chips(
                self.choices,
                self.on_pick.clone(),
                self.on_other.clone(),
                cx,
            ),
        };
        let avatar = match self.name.as_deref().and_then(|n| species_picture(n, cx)) {
            Some(path) => div()
                .size(px(48.))
                .my(px(-6.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(picture_facing(&path, px(48.), !theirs, cx))
                .into_any_element(),
            None => MemberChip::new(initials).side(self.side).into_any_element(),
        };
        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(space::S6)
            .px(space::S8)
            .py(space::S5)
            .rounded(radius::OPTION)
            .bg(color::VEIL)
            .when(asking, |el| {
                el.bg(color::CHECK_WASH)
                    .border_1()
                    .border_color(color::CHECK_EDGE)
            });
        row = if theirs {
            row.when(asking, |el| el.child(chips))
                .when(!asking, |el| el.child(div().flex_1()))
                .child(text_col)
                .child(avatar)
        } else {
            row.child(avatar).child(text_col)
        };
        row
    }
}
