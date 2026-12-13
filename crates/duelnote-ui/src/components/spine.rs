use std::path::PathBuf;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{Rich, Side, TextStyleExt, picture};
use crate::{
    motion::{self, MotionLevel},
    theme::{color, glow, radius, space, text},
};

/// One line on the spine.
#[derive(Clone, Debug, PartialEq)]
pub enum SpineItem {
    /// A turn marker.
    Turn(SharedString),
    Event(SpineEvent),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpineEvent {
    /// Who acted; `None` for field events (weather, terrain), which sit on the line.
    pub side: Option<Side>,
    pub text: Rich,
    /// A reading to check.
    pub check: bool,
    /// Part of the newest turn.
    pub newest: bool,
    /// Selected in the replay.
    pub selected: bool,
    pub picture: Option<PathBuf>,
    /// Stable chronological id so adding newer lines above doesn't replay this
    /// line's arrival animation.
    pub key: Option<u64>,
}

impl SpineEvent {
    pub fn new(side: Option<Side>, text: Rich) -> Self {
        Self {
            side,
            text,
            check: false,
            newest: false,
            selected: false,
            picture: None,
            key: None,
        }
    }

    pub fn key(mut self, key: u64) -> Self {
        self.key = Some(key);
        self
    }

    pub fn check(mut self) -> Self {
        self.check = true;
        self
    }

    pub fn newest(mut self) -> Self {
        self.newest = true;
        self
    }

    pub fn selected(mut self) -> Self {
        self.selected = true;
        self
    }

    pub fn picture(mut self, picture: Option<PathBuf>) -> Self {
        self.picture = picture;
        self
    }
}

/// The battle log as a spine between the two sides.
#[derive(IntoElement)]
pub struct Spine {
    id: ElementId,
    items: Vec<SpineItem>,
    motion: MotionLevel,
    fade: bool,
    fill: bool,
}

impl Spine {
    pub fn new(id: impl Into<ElementId>, items: Vec<SpineItem>) -> Self {
        Self {
            id: id.into(),
            items,
            motion: MotionLevel::Full,
            fade: true,
            fill: true,
        }
    }

    pub fn motion(mut self, motion: MotionLevel) -> Self {
        self.motion = motion;
        self
    }

    /// Fill the column's height (Standard and Wide). Off, it is as tall as its events.
    pub fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }

    /// Fade the log out at the bottom (on by default).
    pub fn fade(mut self, fade: bool) -> Self {
        self.fade = fade;
        self
    }
}

const DOT: f32 = 8.;
const GAP_TO_LINE: f32 = 14.;
/// Keeps event lines short when the spine is full width.
const BUBBLE_MAX: Pixels = px(360.);

fn turn_pill(label: SharedString) -> Div {
    div().flex().justify_center().my(space::S3).child(
        div()
            .px(space::S4)
            .py(px(3.))
            .rounded(radius::PILL)
            .bg(color::DEEP)
            .shadow(vec![glow::ring(color::HAIR, 1.)])
            .type_style(text::PILL, text::REGULAR, color::SOFT)
            .child(label),
    )
}

fn bubble(
    ev: SpineEvent,
    index: usize,
    spine: &ElementId,
    motion_level: MotionLevel,
) -> AnyElement {
    let Some(side) = ev.side else {
        if ev.check || ev.selected {
            let ring_color = if ev.selected {
                color::CHECK
            } else {
                color::CHECK_EDGE
            };
            let ring_w = if ev.selected { 1.5 } else { 1. };
            return div()
                .w_full()
                .flex()
                .justify_center()
                .px(space::S1)
                .my(space::S1)
                .child(
                    div()
                        .w_full()
                        .max_w(BUBBLE_MAX)
                        .min_w_0()
                        .px(space::S4)
                        .py(space::S2)
                        .rounded(radius::EVENT)
                        .bg(color::CHECK_WASH)
                        .shadow(vec![glow::ring(ring_color, ring_w)])
                        .text_center()
                        .type_style(text::CAPTION, text::REGULAR, color::CHECK)
                        .child(ev.text.render(color::CHECK)),
                )
                .into_any_element();
        }
        return div()
            .w_full()
            .py(px(2.))
            .text_center()
            .type_style(text::CAPTION, text::REGULAR, color::MUTE)
            .child(ev.text.render(color::SOFT))
            .into_any_element();
    };

    let accent = if ev.check { color::CHECK } else { side.color() };
    let (fg, strong) = if ev.check {
        (color::CHECK, color::CHECK)
    } else if ev.newest {
        (color::TEXT, color::TEXT)
    } else {
        (color::SOFT, color::TEXT)
    };

    let mut body = div()
        .flex()
        .items_start()
        .gap(space::S3)
        .px(space::S5)
        .py(space::S3)
        .rounded(radius::EVENT)
        .bg(if ev.newest {
            color::VEIL_2
        } else {
            color::VEIL
        })
        .type_style(text::CAPTION, text::REGULAR, fg)
        .line_height(relative(1.4));
    let mut shadows = Vec::new();
    if ev.check {
        body = body.bg(color::CHECK_WASH);
        shadows.push(glow::ring(
            if ev.selected {
                color::CHECK
            } else {
                color::CHECK_EDGE
            },
            if ev.selected { 1.5 } else { 1. },
        ));
    } else if ev.selected {
        shadows.push(glow::ring(color::TEXT, 1.5));
    }
    if ev.newest {
        shadows.push(glow::lifted(side.glow()));
    }
    let body = body
        .shadow(shadows)
        .when_some(ev.picture.clone(), |el, p| {
            el.child(picture(&p, px(22.)).mt(px(-2.)))
        })
        .child(div().flex_1().min_w_0().child(ev.text.render(strong)));

    let dot = div()
        .absolute()
        .top(px(11.))
        .size(px(DOT))
        .rounded(radius::PILL)
        .bg(accent)
        .shadow(vec![glow::soft(accent, 10.)]);
    let dot = match side {
        Side::You => dot.right(px(-(GAP_TO_LINE + DOT / 2.))),
        Side::Them => dot.left(px(-(GAP_TO_LINE + DOT / 2.))),
    };

    let lane = div()
        .relative()
        .w(relative(0.5))
        .map(|el| match side {
            Side::You => el.pr(px(GAP_TO_LINE)),
            Side::Them => el.pl(px(GAP_TO_LINE)).ml(relative(0.5)),
        })
        .flex()
        .when(side == Side::You, |el| el.justify_end())
        .child(
            div()
                .relative()
                .w_full()
                .max_w(BUBBLE_MAX)
                .child(body)
                .child(dot),
        );

    let wrapper = div().w_full().mb(space::S3);
    if ev.newest && motion_level.allows_movement() {
        let from = match side {
            Side::You => -24.,
            Side::Them => 24.,
        };
        // Their event lands first, then yours, as in the turn-arriving sequence.
        let delay = if side == Side::Them { 0.35 } else { 0.5 };
        wrapper
            .child(lane.with_animation(
                ElementId::NamedInteger(
                    format!("{spine:?}-ev").into(),
                    ev.key.unwrap_or(index as u64),
                ),
                Animation::new(motion::duration::ARRIVE + std::time::Duration::from_millis(650)),
                move |el, t| {
                    let p = motion::delayed(t, delay);
                    el.relative().left(px(from * (1. - p))).opacity(p)
                },
            ))
            .into_any_element()
    } else {
        wrapper.child(lane).into_any_element()
    }
}

impl RenderOnce for Spine {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.motion = self.motion.with_setting(cx);
        let id = self.id.clone();
        let motion_level = self.motion;
        let rows: Vec<AnyElement> = self
            .items
            .into_iter()
            .enumerate()
            .map(|(i, item)| match item {
                SpineItem::Turn(label) => turn_pill(label).into_any_element(),
                SpineItem::Event(ev) => bubble(ev, i, &id, motion_level),
            })
            .collect();

        div()
            .id(self.id)
            .relative()
            .w_full()
            .when(self.fill, |el| el.flex_1().min_h_0().overflow_hidden())
            .pt(space::S2)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(0.5))
                    .ml(px(-1.))
                    .w(px(2.))
                    .rounded(px(1.))
                    .bg(color::HAIR),
            )
            .child(div().relative().flex().flex_col().children(rows))
            .when(self.fade, |el| {
                el.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(relative(0.22))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(
                                Rgba {
                                    a: 0.,
                                    ..color::NIGHT
                                },
                                0.,
                            ),
                            linear_color_stop(color::NIGHT, 1.),
                        )),
                )
            })
    }
}
