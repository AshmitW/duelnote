//! Stats: your records by team and by lead on the left, the overall record
//! on the spine, and how you do against their battlers on the right.

use std::rc::Rc;

use gpui_kit::*;

use gpui_component::scroll::ScrollableElement;

use crate::{
    components::*,
    model::{Backend, RecordRow, StatsData, StatsFilter},
    theme::{color, layout, layout::Breakpoint, space, text},
};

pub struct StatsView {
    backend: Rc<dyn Backend>,
    filter: StatsFilter,
    data: StatsData,
}

fn lines(rows: &[RecordRow]) -> Vec<RecordLine> {
    rows.iter()
        .map(|r| {
            let games = (r.wins + r.losses).max(1);
            RecordLine {
                name: r.name.clone().into(),
                figure: format!("{}–{}", r.wins, r.losses).into(),
                fill: Some(r.wins as f32 / games as f32),
                warn: false,
            }
        })
        .collect()
}

impl StatsView {
    pub fn new(backend: Rc<dyn Backend>) -> Self {
        let filter = StatsFilter {
            current_regulation: true,
            ..StatsFilter::default()
        };
        let data = backend.stats(&filter);
        Self {
            backend,
            filter,
            data,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.data = self.backend.stats(&self.filter);
        cx.notify();
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let format = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            this.filter.doubles = match i {
                1 => Some(false),
                2 => Some(true),
                _ => None,
            };
            this.refresh(cx);
        });
        let mode = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            this.filter.mode = match i {
                1 => Some("casual".into()),
                2 => Some("ranked".into()),
                _ => None,
            };
            this.refresh(cx);
        });
        let regulation = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            this.filter.current_regulation = *i == 0;
            this.refresh(cx);
        });
        let format_at = match self.filter.doubles {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        let mode_at = match self.filter.mode.as_deref() {
            Some("casual") => 1,
            Some("ranked") => 2,
            _ => 0,
        };
        let current = self
            .data
            .regulation
            .clone()
            .unwrap_or_else(|| "This regulation".into());
        div()
            .flex()
            .flex_wrap()
            .gap(space::S4)
            .child(
                Segmented::new("stats-format", &["All", "Singles", "Doubles"], format_at)
                    .on_select(move |i, w, cx| format(&i, w, cx)),
            )
            .child(
                Segmented::new(
                    "stats-mode",
                    &["Casual and Ranked", "Casual", "Ranked"],
                    mode_at,
                )
                .on_select(move |i, w, cx| mode(&i, w, cx)),
            )
            .child(
                Segmented::new(
                    "stats-regulation",
                    &[current.as_str(), "All regulations"],
                    if self.filter.current_regulation { 0 } else { 1 },
                )
                .on_select(move |i, w, cx| regulation(&i, w, cx)),
            )
    }
}

impl Render for StatsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bp = Breakpoint::for_width(window.viewport_size().width);
        let narrow = bp == Breakpoint::Narrow;
        let d = self.data.clone();
        let played = d.wins + d.losses;
        let share = if played > 0 {
            d.wins as f32 / played as f32
        } else {
            0.
        };
        let yours = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(space::S5)
            .child(RecordList::new(
                "By team",
                "win rate",
                Side::You,
                lines(&d.by_team),
            ))
            .child(RecordList::new(
                "By lead",
                "win rate",
                Side::You,
                lines(&d.by_lead),
            ));
        let spine = div()
            .w(space::SPINE_WIDTH)
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S5)
            .child(TurnDial::custom(
                "",
                &format!("{}–{}", d.wins, d.losses),
                &format!("{:.0}% won", share * 100.),
                share,
                color::TEXT,
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(space::S4)
                    .child(stat_tile(d.battles.to_string(), "battles"))
                    .child(stat_tile(
                        format!("{:.1}", d.average_turns),
                        "turns on average",
                    )),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(space::S4)
                    .child(stat_tile(
                        if d.streak.is_empty() {
                            "—".to_string()
                        } else {
                            d.streak.clone()
                        },
                        "current streak",
                    ))
                    .child(stat_tile(
                        d.most_played.clone().unwrap_or_else(|| "—".into()),
                        "most played",
                    )),
            );
        let damage: Vec<RecordLine> = d
            .most_damaging
            .iter()
            .map(|r| RecordLine {
                name: r.name.clone().into(),
                figure: format!(
                    "{:.0}% in {} {}",
                    r.per_battle * 100.,
                    r.battles,
                    if r.battles == 1 { "battle" } else { "battles" }
                )
                .into(),
                fill: None,
                warn: true,
            })
            .collect();
        let theirs = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(space::S5)
            .child(RecordList::new(
                "Against",
                "your win rate",
                Side::Them,
                lines(&d.against),
            ))
            .child(RecordList::new(
                "Most damaging",
                "damage to you, per battle",
                Side::Them,
                damage,
            ));
        let edge = if narrow {
            layout::EDGE_NARROW
        } else {
            layout::EDGE
        };
        let body = if d.battles == 0 {
            div()
                .pt(space::S12)
                .flex()
                .justify_center()
                .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                .child("No battles match these filters yet.")
                .into_any_element()
        } else if bp >= Breakpoint::Standard {
            div()
                .flex()
                .gap(space::S10)
                .child(yours)
                .child(spine)
                .child(theirs)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(space::S8)
                .child(spine)
                .child(yours)
                .child(theirs)
                .into_any_element()
        };
        let filters = self.filters(cx);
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
                            .page(Page::Stats)
                            .narrow(narrow),
                    )
                    .child(div().px(edge).pt(space::S9).child(filters))
                    .child(
                        div()
                            .id("stats-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .px(edge)
                            .pt(space::S8)
                            .pb(space::S10)
                            .child(body),
                    ),
            )
    }
}
