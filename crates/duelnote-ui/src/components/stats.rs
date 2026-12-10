//! Stats pieces: lists of records with win-rate bars, and small tiles.

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{Side, TextStyleExt};
use crate::theme::{color, radius, space, text};

/// One line of a record list.
pub struct RecordLine {
    pub name: SharedString,
    /// "14–9", or "142%" for damage.
    pub figure: SharedString,
    /// Bar length, 0 to 1; `None` for no bar.
    pub fill: Option<f32>,
    /// Shown in the low colour (damage figures).
    pub warn: bool,
}

/// A titled panel of records. Theirs read right to left.
#[derive(IntoElement)]
pub struct RecordList {
    title: SharedString,
    note: SharedString,
    side: Side,
    lines: Vec<RecordLine>,
    empty: SharedString,
}

impl RecordList {
    pub fn new(
        title: impl Into<SharedString>,
        note: impl Into<SharedString>,
        side: Side,
        lines: Vec<RecordLine>,
    ) -> Self {
        Self {
            title: title.into(),
            note: note.into(),
            side,
            lines,
            empty: "Nothing yet".into(),
        }
    }

    pub fn empty(mut self, text: impl Into<SharedString>) -> Self {
        self.empty = text.into();
        self
    }
}

impl RenderOnce for RecordList {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let theirs = self.side == Side::Them;
        let title = div()
            .type_style(text::LABEL, text::STRONG, color::TEXT)
            .child(self.title);
        let note = div()
            .type_style(text::CAPTION, text::REGULAR, color::MUTE)
            .child(self.note);
        let head = div()
            .flex()
            .items_baseline()
            .justify_between()
            .pb(space::S2)
            .map(|el| {
                if theirs {
                    el.child(note).child(title)
                } else {
                    el.child(title).child(note)
                }
            });
        let mut panel = div()
            .flex()
            .flex_col()
            .px(space::S8)
            .py(space::S6)
            .rounded(radius::PANEL)
            .bg(color::VEIL)
            .child(head);
        if self.lines.is_empty() {
            panel = panel.child(
                div()
                    .py(space::S3)
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child(self.empty),
            );
        }
        for (i, l) in self.lines.into_iter().enumerate() {
            let name = div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(theirs, |el| el.text_right())
                .type_style(text::SECONDARY, text::REGULAR, color::TEXT)
                .child(l.name);
            let figure = div()
                .w(if l.fill.is_some() { px(76.) } else { px(130.) })
                .flex_none()
                .when(!theirs, |el| el.text_right())
                .type_style(
                    text::SECONDARY,
                    if l.warn { text::STRONG } else { text::REGULAR },
                    if l.warn { color::HP_LOW } else { color::SOFT },
                )
                .child(l.figure);
            let bar = l.fill.map(|f| {
                div()
                    .w(px(90.))
                    .flex_none()
                    .h(px(6.))
                    .rounded(radius::PILL)
                    .bg(color::TRACK)
                    .flex()
                    .when(theirs, |el| el.justify_end())
                    .child(
                        div()
                            .h_full()
                            .w(relative(f.clamp(0., 1.)))
                            .rounded(radius::PILL)
                            .bg(self.side.color()),
                    )
            });
            let row = div()
                .flex()
                .items_center()
                .gap(space::S5)
                .py(space::S3)
                .when(i > 0, |el| el.border_t_1().border_color(color::HAIR));
            panel = panel.child(if theirs {
                row.children(bar).child(figure).child(name)
            } else {
                row.child(name).child(figure).children(bar)
            });
        }
        panel
    }
}

/// A small figure with a label under it.
pub fn stat_tile(figure: impl Into<SharedString>, label: impl Into<SharedString>) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .px(space::S6)
        .py(space::S4)
        .rounded(radius::THREAT)
        .bg(color::VEIL)
        .child(
            div()
                .type_style(text::TITLE, text::STRONG, color::TEXT)
                .child(figure.into()),
        )
        .child(
            div()
                .type_style(text::PILL, text::REGULAR, color::SOFT)
                .child(label.into()),
        )
}
