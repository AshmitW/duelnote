//! Practice: a past turn as it stood. You pick a move, then see the calc for
//! each option, the best one and what you did in the battle.

use gpui_kit::{prelude::FluentBuilder, *};

use gpui_component::scroll::ScrollableElement;

use crate::{
    components::*,
    model::{OptionData, PracticeData, PracticeTurn, SnapshotRow},
    theme::{color, layout, layout::Breakpoint, space, text},
};

#[derive(Default)]
pub struct PracticeView {
    data: Option<PracticeData>,
    at: usize,
    picked: Option<String>,
}

fn snapshot(side: Side, title: &str, rows: &[SnapshotRow], cx: &App) -> SideSnapshot {
    rows.iter()
        .fold(SideSnapshot::new(side, title.to_string()), |s, r| {
            let fraction = if r.fainted { 0. } else { r.fraction };
            s.row(&r.name, fraction, &r.label, species_picture(&r.name, cx))
        })
}

/// The option's biggest hit, as the card's range.
fn card(o: &OptionData, i: usize, picked: &str, used: &str) -> OptionCard {
    let top = o.targets.iter().max_by(|a, b| a.high.total_cmp(&b.high));
    let mut note = top
        .map(|t| format!("into {}", t.target))
        .unwrap_or_default();
    if o.name == picked {
        note = format!("You picked. {note}");
    } else if o.name == used {
        note = format!("You used it in the battle. {note}");
    }
    OptionCard::new(("practice-option", i), o.name.clone())
        .kind(None, note.trim())
        .range(
            top.filter(|t| t.high > 0.)
                .map(|t| Range::new(t.low, t.high)),
            top.and_then(|t| t.health),
        )
        .verdict(o.verdict.clone())
        .best(o.best)
        .idle(o.idle)
}

impl PracticeView {
    pub fn set_data(&mut self, data: PracticeData, cx: &mut Context<Self>) {
        self.data = Some(data);
        self.at = 0;
        self.picked = None;
        cx.notify();
    }

    fn turn(&self) -> Option<&PracticeTurn> {
        self.data.as_ref()?.turns.get(self.at)
    }

    fn options(&self, t: &PracticeTurn, cx: &mut Context<Self>) -> Div {
        let grid = div().grid().grid_cols(2).gap(space::S5);
        match &self.picked {
            None => grid.children(t.options.iter().enumerate().map(|(i, o)| {
                let name = o.name.clone();
                let pick = cx.listener(move |this: &mut Self, _: &(), _, cx| {
                    this.picked = Some(name.clone());
                    cx.notify();
                });
                ChoiceCard::new(("practice-pick", i), o.name.clone(), "")
                    .on_click(move |w, cx| pick(&(), w, cx))
            })),
            Some(p) => grid.children(
                t.options
                    .iter()
                    .enumerate()
                    .map(|(i, o)| card(o, i, p, &t.used)),
            ),
        }
    }

    fn result(&self, t: &PracticeTurn, picked: &str, cx: &mut Context<Self>) -> Div {
        let best = t
            .options
            .iter()
            .find(|o| o.best)
            .map_or("—".to_string(), |o| o.name.clone());
        let again = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.picked = None;
            cx.notify();
        });
        let last = self
            .data
            .as_ref()
            .map_or(0, |d| d.turns.len().saturating_sub(1));
        let next = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
            this.at = (this.at + 1).min(last);
            this.picked = None;
            cx.notify();
        });
        let row = |k: &str, v: String, ko: bool| {
            div()
                .flex()
                .justify_between()
                .py(space::S3)
                .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                .child(k.to_string())
                .child(
                    div()
                        .type_style(
                            text::SECONDARY,
                            text::STRONG,
                            if ko { color::KO } else { color::TEXT },
                        )
                        .child(v),
                )
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S5)
            .child(
                veil_panel(crate::theme::radius::PANEL)
                    .w_full()
                    .px(space::S8)
                    .py(space::S4)
                    .child(row("You picked", picked.to_string(), false))
                    .child(row("Best here", best, true))
                    .child(row("In the battle", t.used.clone(), false)),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S3)
                    .child(
                        Button::new("practice-again", "Try again")
                            .compact()
                            .on_click(again),
                    )
                    .when(self.at < last, |el| {
                        el.child(
                            Button::new("practice-next", "Next turn")
                                .primary()
                                .compact()
                                .on_click(next),
                        )
                    }),
            )
    }
}

impl Render for PracticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bp = Breakpoint::for_width(window.viewport_size().width);
        let narrow = bp == Breakpoint::Narrow;
        let edge = if narrow {
            layout::EDGE_NARROW
        } else {
            layout::EDGE
        };
        let info = self.data.as_ref().map(|d| {
            format!(
                "Practice: {} against {}",
                if d.doubles { "doubles" } else { "singles" },
                d.opponent
            )
        });
        let body = match (self.turn().cloned(), self.data.as_ref().map(|d| d.turns.len())) {
            (Some(t), Some(count)) => {
                let yours = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(space::S5)
                    .child(snapshot(
                        Side::You,
                        &format!("{} choosing", t.choosing),
                        &t.yours,
                        cx,
                    ))
                    .child(
                        div()
                            .type_style(text::TITLE, text::STRONG, color::TEXT)
                            .child("What would you click?"),
                    )
                    .child(self.options(&t, cx));
                let spine = div()
                    .w(space::SPINE_WIDTH)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(space::S5)
                    .child(TurnDial::custom(
                        "Turn",
                        &format!("{} / {}", self.at + 1, count),
                        "practice",
                        (self.at + 1) as f32 / count as f32,
                        color::CHECK,
                    ))
                    .when_some(self.picked.clone(), |el, p| el.child(self.result(&t, &p, cx)));
                let theirs = div()
                    .flex_1()
                    .min_w_0()
                    .child(snapshot(Side::Them, "Them, at that point", &t.theirs, cx));
                div()
                    .flex()
                    .gap(space::S10)
                    .child(yours)
                    .child(spine)
                    .child(theirs)
                    .into_any_element()
            }
            _ => div()
                .pt(space::S12)
                .flex()
                .justify_center()
                .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                .child("No turns to practise: save the team you played with this battle on the Teams page first.")
                .into_any_element(),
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
                        AppBar::new(Step::Review, div().children(info))
                            .page(Page::History)
                            .back(Page::History)
                            .narrow(narrow),
                    )
                    .child(
                        div()
                            .id("practice-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .px(edge)
                            .pt(space::S9)
                            .pb(space::S10)
                            .child(body),
                    ),
            )
    }
}
