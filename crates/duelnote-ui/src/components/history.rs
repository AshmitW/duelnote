//! History pieces: segmented filter pills, day pills and battle rows.

use super::primitives::{Backing, Pressable};
use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::TextStyleExt;
use crate::{
    model::{BattleResult, HistoryEntry},
    theme::{color, glow, radius, space, text},
};

type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type Click = Rc<dyn Fn(&mut Window, &mut App)>;

/// A row of choices with one picked, on `veil` with the pick on `veil-2`.
#[derive(IntoElement)]
pub struct Segmented {
    id: SharedString,
    options: Vec<SharedString>,
    selected: usize,
    on_select: Option<Select>,
}

impl Segmented {
    pub fn new(id: impl Into<SharedString>, options: &[&str], selected: usize) -> Self {
        Self {
            id: id.into(),
            options: options
                .iter()
                .map(|o| SharedString::from(o.to_string()))
                .collect(),
            selected,
            on_select: None,
        }
    }

    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut row = div()
            .flex()
            .gap(px(2.))
            .p(space::S1)
            .rounded(radius::PILL)
            .bg(color::VEIL);
        for (i, label) in self.options.into_iter().enumerate() {
            let on = i == self.selected;
            let select = self.on_select.clone();
            row = row.child(
                div()
                    .id(SharedString::from(format!("{}-{i}", self.id)))
                    .px(space::S5)
                    .py(px(5.))
                    .rounded(radius::PILL)
                    .map(|el| {
                        if on {
                            el.cursor_pointer()
                        } else {
                            el.pressable(Backing::Clear)
                        }
                    })
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .when(on, |el| {
                        el.bg(color::VEIL_2)
                            .text_color(color::TEXT)
                            .font_weight(text::STRONG)
                    })
                    .when_some(select, |el, f| {
                        el.on_click(move |_, window, cx| f(i, window, cx))
                    })
                    .child(label),
            );
        }
        row
    }
}

/// "Today", "Yesterday": sits on the spine above that day's battles.
pub fn day_pill(label: impl Into<SharedString>) -> Div {
    div().flex().justify_center().py(space::S3).child(
        div()
            .px(space::S4)
            .py(px(3.))
            .rounded(radius::PILL)
            .bg(color::DEEP)
            .border_1()
            .border_color(color::HAIR)
            .type_style(text::PILL, text::REGULAR, color::SOFT)
            .child(label.into()),
    )
}

fn result_color(result: BattleResult) -> Rgba {
    match result {
        BattleResult::Won => color::HP_OK,
        BattleResult::Lost => color::HP_LOW,
        BattleResult::Unfinished => color::MUTE,
    }
}

fn result_pill(result: BattleResult) -> Div {
    let (label, bg, fg) = match result {
        BattleResult::Won => ("Won", color::HP_OK, color::NIGHT),
        BattleResult::Lost => ("Lost", color::HP_LOW, color::NIGHT),
        BattleResult::Unfinished => ("Unfinished", color::VEIL_2, color::SOFT),
    };
    div()
        .px(px(9.))
        .py(px(2.))
        .rounded(radius::PILL)
        .bg(bg)
        .type_style(text::PILL, text::STRONG, fg)
        .child(label)
}

/// One battle across the three columns: yours, a dot on the spine, theirs.
#[derive(IntoElement)]
pub struct HistoryRow {
    entry: HistoryEntry,
    selected: bool,
    spine_width: Pixels,
    stacked: bool,
    on_click: Option<Click>,
}

impl HistoryRow {
    pub fn new(entry: HistoryEntry, spine_width: Pixels) -> Self {
        Self {
            entry,
            selected: false,
            spine_width,
            stacked: false,
            on_click: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Narrow windows: their bubble under yours, no spine.
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.stacked = stacked;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for HistoryRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let e = &self.entry;
        let bubble = |selected: bool| {
            div()
                .min_w_0()
                .px(space::S7)
                .py(space::S4)
                .rounded(px(18.))
                .bg(if selected { color::VEIL_2 } else { color::VEIL })
                .when(selected, |el| el.border(px(1.5)).border_color(color::CHECK))
                .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
        };
        let team = |names: &[String]| {
            div()
                .mt(px(2.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(names.join(", "))
        };
        let format = if e.doubles { "Doubles" } else { "Singles" };
        let turns = if e.turns == 1 {
            "1 turn".to_string()
        } else {
            format!("{} turns", e.turns)
        };
        let yours = bubble(self.selected)
            .flex_1()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(space::S4)
                    .child(result_pill(e.result))
                    .child(
                        div()
                            .type_style(px(15.), text::STRONG, color::TEXT)
                            .child(turns),
                    )
                    .child(
                        div()
                            .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                            .child(format!("{format}, {}", e.time)),
                    ),
            )
            .child(team(&e.yours));
        let note = match (&e.note, e.to_check) {
            (_, n) if n > 0 => Some((
                format!("{n} reading{} to check", if n == 1 { "" } else { "s" }),
                color::CHECK,
            )),
            (Some(note), _) => Some((note.clone(), color::MUTE)),
            _ => None,
        };
        let theirs = bubble(self.selected)
            .flex_1()
            .text_right()
            .child(
                div()
                    .flex()
                    .justify_end()
                    .items_baseline()
                    .gap(space::S4)
                    .when_some(note, |el, (note, tint)| {
                        el.child(
                            div()
                                .type_style(text::CAPTION, text::REGULAR, tint)
                                .child(note),
                        )
                    })
                    .child(
                        div()
                            .type_style(px(15.), text::STRONG, color::TEXT)
                            .child(e.opponent.clone()),
                    ),
            )
            .child(team(&e.theirs));
        let dot = result_color(e.result);
        let row = div()
            .id(SharedString::from(format!("battle-{}", e.id)))
            .rounded(radius::OPTION)
            .pressable(Backing::Clear)
            .when_some(self.on_click, |el, f| {
                el.on_click(move |_, window, cx| f(window, cx))
            });
        if self.stacked {
            return row
                .flex()
                .flex_col()
                .gap(space::S2)
                .mb(space::S5)
                .child(yours)
                .child(theirs);
        }
        row.flex()
            .items_start()
            .mb(space::S4)
            .child(yours)
            .child(
                div()
                    .w(self.spine_width)
                    .flex_none()
                    .flex()
                    .justify_center()
                    .pt(space::S7)
                    .child(
                        div()
                            .size(px(10.))
                            .rounded(radius::PILL)
                            .bg(dot)
                            .when(e.result != BattleResult::Unfinished, |el| {
                                el.shadow(vec![glow::soft(dot, 12.)])
                            }),
                    ),
            )
            .child(theirs)
    }
}
