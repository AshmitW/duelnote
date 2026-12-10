//! Team preview rows: a member with its usual set, or an unsure slot asking
//! which species it is.

use super::primitives::{Backing, Pressable};
use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use super::{
    primitives::{Side, TextStyleExt},
    teams::MemberChip,
};
use crate::theme::{color, radius, space, text};

type Pick = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// One preview row. Yours read left to right, theirs right to left.
#[derive(IntoElement)]
pub struct PreviewRow {
    id: ElementId,
    side: Side,
    name: Option<SharedString>,
    line: SharedString,
    choices: Vec<(String, String)>,
    on_pick: Option<Pick>,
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
}

impl RenderOnce for PreviewRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let theirs = self.side == Side::Them;
        let asking = self.name.is_none() && !self.choices.is_empty();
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
        let pick = self.on_pick.clone();
        let chips = div().flex_1().flex().flex_wrap().gap(space::S2).children(
            self.choices
                .into_iter()
                .enumerate()
                .map(|(i, (value, label))| {
                    let pick = pick.clone();
                    div()
                        .id(("choice", i))
                        .px(space::S5)
                        .py(px(5.))
                        .rounded(radius::PILL)
                        .bg(if i == 0 { color::CHECK } else { color::VEIL_2 })
                        .type_style(
                            text::CAPTION,
                            if i == 0 { text::STRONG } else { text::REGULAR },
                            if i == 0 { color::NIGHT } else { color::TEXT },
                        )
                        .map(|el| {
                            if i == 0 {
                                el.pressable_tint()
                            } else {
                                el.pressable(Backing::Raised)
                            }
                        })
                        .when_some(pick, move |el, f| {
                            el.on_click(move |_, w, cx| f(value.clone(), w, cx))
                        })
                        .child(label)
                }),
        );
        let chip = MemberChip::new(initials).side(self.side);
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
                .child(chip)
        } else {
            row.child(chip).child(text_col)
        };
        row
    }
}
