use std::f32::consts::PI;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::TextStyleExt;
use crate::theme::{color, radius, space, text};

/// The turn timer: a ring that empties as time runs out.
#[derive(IntoElement)]
pub struct TurnDial {
    above: SharedString,
    figure: SharedString,
    below: SharedString,
    remaining: f32,
    ring: Rgba,
    size: Pixels,
}

impl TurnDial {
    /// A turn timer. Under 10 seconds the ring and figure turn the low colour.
    pub fn turn(turn: u32, seconds_left: u32, turn_length: u32) -> Self {
        let urgent = seconds_left < 10;
        Self {
            above: format!("Turn {turn}").into(),
            figure: format!("{}:{:02}", seconds_left / 60, seconds_left % 60).into(),
            below: "to choose".into(),
            remaining: seconds_left as f32 / turn_length.max(1) as f32,
            ring: if urgent { color::HP_LOW } else { color::TEXT },
            size: px(132.),
        }
    }

    /// A free-form dial (team preview, replay position).
    pub fn custom(above: &str, figure: &str, below: &str, remaining: f32, ring: Rgba) -> Self {
        Self {
            above: above.to_string().into(),
            figure: figure.to_string().into(),
            below: below.to_string().into(),
            remaining,
            ring,
            size: px(132.),
        }
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for TurnDial {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let remaining = self.remaining.clamp(0., 1.);
        let ring = self.ring;
        let figure_color = if ring == color::HP_LOW {
            color::HP_LOW
        } else {
            color::TEXT
        };
        let stroke = 6.;
        div()
            .relative()
            .size(self.size)
            .flex_none()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let c = bounds.center();
                        let r = bounds.size.width.as_f32() / 2. - stroke / 2. - 1.;
                        let at = |a: f32| point(c.x + px(r * a.cos()), c.y + px(r * a.sin()));
                        let style = || {
                            PathStyle::Stroke(StrokeOptions {
                                line_width: stroke,
                                line_cap: LineCap::Round,
                                ..Default::default()
                            })
                        };
                        let mut track = PathBuilder::stroke(px(stroke)).with_style(style());
                        track.move_to(at(-PI / 2.));
                        track.arc_to(point(px(r), px(r)), px(0.), false, true, at(PI / 2.));
                        track.arc_to(
                            point(px(r), px(r)),
                            px(0.),
                            false,
                            true,
                            at(-PI / 2. + 0.0001),
                        );
                        if let Ok(p) = track.build() {
                            window.paint_path(p, color::TRACK);
                        }
                        if remaining > 0.005 {
                            let start = -PI / 2.;
                            let end = start + 2. * PI * remaining.min(0.9999);
                            let mut arc = PathBuilder::stroke(px(stroke)).with_style(style());
                            arc.move_to(at(start));
                            arc.arc_to(point(px(r), px(r)), px(0.), remaining > 0.5, true, at(end));
                            if let Ok(p) = arc.build() {
                                window.paint_path(p, ring);
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(1.))
                    .child(
                        div()
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child(self.above),
                    )
                    .child(
                        div()
                            .type_style(text::DIAL, text::STRONG, figure_color)
                            .line_height(relative(1.1))
                            .child(self.figure),
                    )
                    .child(
                        div()
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .mt(space::S1)
                            .child(self.below),
                    ),
            )
    }
}

/// Both players' remaining battle clocks, under the turn dial.
#[derive(IntoElement)]
pub struct Clocks {
    you: SharedString,
    them: SharedString,
}

impl Clocks {
    pub fn new(you: impl Into<SharedString>, them: impl Into<SharedString>) -> Self {
        Self {
            you: you.into(),
            them: them.into(),
        }
    }
}

impl RenderOnce for Clocks {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let one = |who: &'static str, time: SharedString| {
            div()
                .flex()
                .items_baseline()
                .gap(space::S2)
                .child(who)
                .child(
                    div()
                        .type_style(text::LABEL, text::STRONG, color::TEXT)
                        .child(time),
                )
        };
        div()
            .flex()
            .gap(space::S9)
            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
            .child(one("You", self.you))
            .child(one("Them", self.them))
    }
}

/// The one-line timer for Narrow: "Turn 7, 0:17 to choose".
#[derive(IntoElement)]
pub struct InlineTimer {
    turn: u32,
    seconds_left: u32,
}

impl InlineTimer {
    pub fn new(turn: u32, seconds_left: u32) -> Self {
        Self { turn, seconds_left }
    }
}

impl RenderOnce for InlineTimer {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let urgent = self.seconds_left < 10;
        div()
            .flex()
            .justify_center()
            .items_baseline()
            .gap(space::S2)
            .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
            .child(format!("Turn {},", self.turn))
            .child(
                div()
                    .type_style(
                        px(18.),
                        text::STRONG,
                        if urgent { color::HP_LOW } else { color::TEXT },
                    )
                    .child(format!(
                        "{}:{:02}",
                        self.seconds_left / 60,
                        self.seconds_left % 60
                    )),
            )
            .child("to choose")
    }
}

/// The ring shown while waiting for a battle, with a dot that is green when
/// the source is being read.
pub fn waiting_ring(reading: bool) -> Div {
    let dot = if reading { color::HP_OK } else { color::MUTE };
    div()
        .size(px(150.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::PILL)
        .border(px(6.))
        .border_color(color::TRACK)
        .child(
            div()
                .size(px(12.))
                .rounded(radius::PILL)
                .bg(dot)
                .when(reading, |el| {
                    el.shadow(vec![crate::theme::glow::soft(dot, 14.)])
                }),
        )
}

/// A thin ring round a round button that fills clockwise from the top, in
/// a blue-to-green gradient: a recording's progress on the top bar's button.
pub fn progress_ring(progress: f32, stroke: f32) -> impl IntoElement {
    let progress = progress.clamp(0., 1.);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let c = bounds.center();
            let r = bounds.size.width.as_f32() / 2. - stroke / 2.;
            let at = |a: f32| point(c.x + px(r * a.cos()), c.y + px(r * a.sin()));
            let style = || {
                PathStyle::Stroke(StrokeOptions {
                    line_width: stroke,
                    line_cap: LineCap::Round,
                    ..Default::default()
                })
            };
            let mut track = PathBuilder::stroke(px(stroke)).with_style(style());
            track.move_to(at(-PI / 2.));
            track.arc_to(point(px(r), px(r)), px(0.), false, true, at(PI / 2.));
            track.arc_to(
                point(px(r), px(r)),
                px(0.),
                false,
                true,
                at(-PI / 2. + 0.0001),
            );
            if let Ok(p) = track.build() {
                window.paint_path(p, color::TRACK);
            }
            if progress > 0.005 {
                let start = -PI / 2.;
                let end = start + 2. * PI * progress.min(0.9999);
                let mut arc = PathBuilder::stroke(px(stroke)).with_style(style());
                arc.move_to(at(start));
                arc.arc_to(point(px(r), px(r)), px(0.), progress > 0.5, true, at(end));
                if let Ok(p) = arc.build() {
                    window.paint_path(
                        p,
                        linear_gradient(
                            135.,
                            linear_color_stop(color::YOU, 0.),
                            linear_color_stop(color::HP_OK, 1.),
                        ),
                    );
                }
            }
        },
    )
    .absolute()
    .inset_0()
}
