//! The speed spine at team preview: everyone in Speed order, yours on the
//! left and theirs on the right, with a switch for Tailwind and Trick Room.

use super::primitives::{Backing, Pressable};
use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::TextStyleExt;
use crate::{
    model::SpeedRow,
    theme::{color, radius, space, text},
};

/// How the order is worked out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpeedMode {
    #[default]
    Normal,
    /// Your side's Speed doubled.
    Tailwind,
    /// The slowest move first.
    TrickRoom,
}

/// The rows in the order the mode gives, with yours doubled under Tailwind.
pub fn ordered(rows: &[SpeedRow], mode: SpeedMode) -> Vec<SpeedRow> {
    let mut rows: Vec<SpeedRow> = rows
        .iter()
        .cloned()
        .map(|mut r| {
            if mode == SpeedMode::Tailwind && r.yours {
                r.low *= 2;
                r.high *= 2;
            }
            r
        })
        .collect();
    match mode {
        SpeedMode::TrickRoom => rows.sort_by_key(|r| r.low),
        _ => rows.sort_by(|a, b| b.high.cmp(&a.high).then(b.yours.cmp(&a.yours))),
    }
    rows
}

type Pick = Rc<dyn Fn(SpeedMode, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct SpeedPanel {
    rows: Vec<SpeedRow>,
    mode: SpeedMode,
    on_mode: Option<Pick>,
}

impl SpeedPanel {
    pub fn new(rows: Vec<SpeedRow>, mode: SpeedMode) -> Self {
        Self {
            rows,
            mode,
            on_mode: None,
        }
    }

    pub fn on_mode(mut self, f: impl Fn(SpeedMode, &mut Window, &mut App) + 'static) -> Self {
        self.on_mode = Some(Rc::new(f));
        self
    }
}

fn figure(r: &SpeedRow) -> String {
    if r.low == r.high {
        r.high.to_string()
    } else {
        format!("{}–{}", r.low, r.high)
    }
}

impl RenderOnce for SpeedPanel {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut switch = div()
            .flex()
            .gap(px(2.))
            .p(px(3.))
            .rounded(radius::PILL)
            .bg(color::VEIL_2);
        for (mode, label) in [
            (SpeedMode::Normal, "Normal"),
            (SpeedMode::Tailwind, "Tailwind"),
            (SpeedMode::TrickRoom, "Trick Room"),
        ] {
            let on = mode == self.mode;
            let pick = self.on_mode.clone();
            switch = switch.child(
                div()
                    .id(label)
                    .px(space::S3)
                    .py(px(3.))
                    .rounded(radius::PILL)
                    .map(|el| {
                        if on {
                            el.bg(color::TEXT).cursor_pointer()
                        } else {
                            el.pressable(Backing::Clear)
                        }
                    })
                    .type_style(
                        text::PILL,
                        if on { text::STRONG } else { text::REGULAR },
                        if on { color::NIGHT } else { color::SOFT },
                    )
                    .when_some(pick, move |el, f| {
                        el.on_click(move |_, w, cx| f(mode, w, cx))
                    })
                    .child(label),
            );
        }
        let rows = ordered(&self.rows, self.mode);
        let headers = div()
            .flex()
            .items_center()
            .pb(space::S1)
            .child(
                div()
                    .w(relative(0.5))
                    .pr(space::S4)
                    .text_right()
                    .type_style(text::PILL, text::REGULAR, color::YOU)
                    .opacity(0.8)
                    .child("Yours"),
            )
            .child(
                div()
                    .w(relative(0.5))
                    .pl(space::S4)
                    .type_style(text::PILL, text::REGULAR, color::THEM)
                    .opacity(0.8)
                    .child("Theirs"),
            );
        let mut ladder = div().relative().flex().flex_col().gap(space::S2).child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(0.5))
                .ml(px(-1.))
                .w(px(2.))
                .bg(color::HAIR),
        );
        for r in &rows {
            let value = div()
                .flex_none()
                .whitespace_nowrap()
                .px(if r.maybe { space::S2 } else { px(2.) })
                .py(if r.maybe { px(1.) } else { px(0.) })
                .rounded(px(6.))
                .when(r.maybe, |el| el.border_1().border_color(color::THEM))
                .type_style(
                    text::CAPTION,
                    text::STRONG,
                    if r.yours { color::YOU } else { color::THEM },
                )
                .child(figure(r));
            let name_el = div()
                .min_w_0()
                .truncate()
                .when(r.yours, |el| el.text_right())
                .type_style(text::PILL, text::REGULAR, color::TEXT)
                .child(r.name.clone());
            let label = if r.scarf {
                let tag = if r.maybe { "if Scarf" } else { "Scarf" };
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when(r.yours, |el| el.items_end())
                    .child(name_el)
                    .child(
                        div()
                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                            .child(tag),
                    )
                    .into_any_element()
            } else {
                name_el.into_any_element()
            };
            let half = div()
                .w(relative(0.5))
                .flex()
                .items_center()
                .gap(space::S3)
                .when(r.scarf, |el| el.py(px(1.)));
            ladder = ladder.child(
                if r.yours {
                    half.justify_end().pr(space::S4).child(label).child(value)
                } else {
                    half.ml(relative(0.5))
                        .pl(space::S4)
                        .child(value)
                        .child(label)
                }
                .when(r.maybe, |el| el.opacity(0.8)),
            );
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(space::S4)
            .px(space::S7)
            .py(space::S6)
            .rounded(radius::PANEL)
            .bg(color::VEIL)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child("Speed"),
                    )
                    .child(switch),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::S1)
                    .child(headers)
                    .child(ladder),
            )
            .child(
                div()
                    .type_style(text::PILL, text::REGULAR, color::MUTE)
                    .child(
                        "Theirs: from their likely spreads. Outlined: if they hold a Choice Scarf.",
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{SpeedMode, SpeedRow, ordered};

    fn row(yours: bool, name: &str, low: u16, high: u16) -> SpeedRow {
        SpeedRow {
            yours,
            name: name.into(),
            low,
            high,
            scarf: false,
            maybe: false,
        }
    }

    #[test]
    fn modes_reorder_the_spine() {
        let rows = [
            row(true, "Kingambit", 70, 70),
            row(false, "Garchomp", 154, 169),
        ];
        let names = |m| {
            ordered(&rows, m)
                .iter()
                .map(|r| r.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(SpeedMode::Normal), ["Garchomp", "Kingambit"]);
        assert_eq!(names(SpeedMode::TrickRoom), ["Kingambit", "Garchomp"]);
        let tailwind = ordered(&rows, SpeedMode::Tailwind);
        assert_eq!(
            (tailwind[0].name.as_str(), tailwind[0].high),
            ("Garchomp", 169)
        );
        assert_eq!(tailwind[1].high, 140, "yours doubled");
    }
}
