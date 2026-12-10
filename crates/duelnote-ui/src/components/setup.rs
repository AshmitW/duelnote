//! First-run setup pieces: choice cards and the step dots.

use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{TextStyleExt, icon};
use crate::{
    assets::Icon,
    theme::{color, radius, space, text},
};

type Click = Rc<dyn Fn(&mut Window, &mut App)>;

/// A large card to choose: an icon, a title and a line, with an optional
/// footer (a size and a tag). Selected or recommended cards have your outline.
#[derive(IntoElement)]
pub struct ChoiceCard {
    id: ElementId,
    icon: Option<Icon>,
    title: SharedString,
    line: SharedString,
    footer: Option<(SharedString, SharedString)>,
    selected: bool,
    on_click: Option<Click>,
}

impl ChoiceCard {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        line: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: None,
            title: title.into(),
            line: line.into(),
            footer: None,
            selected: false,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A note on the left and a tag on the right, along the bottom.
    pub fn footer(mut self, note: impl Into<SharedString>, tag: impl Into<SharedString>) -> Self {
        self.footer = Some((note.into(), tag.into()));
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
}

impl RenderOnce for ChoiceCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let on = self.selected;
        let click = self.on_click.clone();
        div()
            .id(self.id)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(space::S3)
            .p(space::S9)
            .rounded(radius::PANEL)
            .bg(if on { color::YOU_TINT } else { color::VEIL })
            .border_1()
            .border_color(if on { color::YOU } else { color::VEIL })
            .when(click.is_some(), |el| el.cursor_pointer())
            .when_some(click, |el, f| el.on_click(move |_, w, cx| f(w, cx)))
            .when_some(self.icon, |el, i| {
                el.child(icon(i, px(24.), if on { color::YOU } else { color::SOFT }))
            })
            .child(
                div()
                    .mt(space::S3)
                    .type_style(text::TITLE, text::STRONG, color::TEXT)
                    .child(self.title),
            )
            .child(
                div()
                    .flex_1()
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child(self.line),
            )
            .when_some(self.footer, |el, (note, tag)| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                                .child(note),
                        )
                        .child(
                            div()
                                .px(space::S4)
                                .py(px(3.))
                                .rounded(radius::PILL)
                                .bg(if on { color::YOU } else { color::VEIL_2 })
                                .type_style(
                                    text::CAPTION,
                                    if on { text::STRONG } else { text::REGULAR },
                                    if on { color::NIGHT } else { color::SOFT },
                                )
                                .child(tag),
                        ),
                )
            })
    }
}

/// Where you are in setup: one long dot for the current step.
pub fn step_dots(count: usize, current: usize) -> Div {
    div().flex().gap(space::S2).children((0..count).map(|i| {
        div()
            .h(px(8.))
            .w(if i == current { px(26.) } else { px(8.) })
            .rounded(radius::PILL)
            .bg(if i == current {
                color::TEXT
            } else {
                color::VEIL_2
            })
    }))
}
