use std::{path::PathBuf, rc::Rc};

use super::primitives::{Backing, Pressable};
use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{
    Button, Side, TextStyleExt, TypeChip, picture, picture_facing, veil_panel,
};
use crate::{
    motion::{self, MotionLevel},
    theme::{color, glow, radius, space, text},
};

type Choose = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A damage range as fractions of the target's maximum health.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub low: f32,
    pub high: f32,
}

impl Range {
    pub fn new(low: f32, high: f32) -> Self {
        Self { low, high }
    }

    pub fn label(&self) -> String {
        format!(
            "{}–{}",
            (self.low * 100.).floor() as i32,
            (self.high * 100.).floor() as i32
        )
    }
}

/// Range bar with a tick at the target's current health.
fn gauge(range: Option<Range>, tick: Option<f32>, fill: Rgba) -> Div {
    let mut el = div().relative().h(px(6.)).rounded(px(3.)).bg(color::TRACK);
    if let Some(r) = range {
        let lo = r.low.clamp(0., 1.);
        let hi = r.high.clamp(lo, 1.);
        el = el.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(lo))
                .w(relative((hi - lo).max(0.015)))
                .rounded(px(3.))
                .bg(Rgba { a: 0.85, ..fill }),
        );
    }
    if let Some(t) = tick {
        el = el.child(
            div()
                .absolute()
                .top(px(-4.))
                .bottom(px(-4.))
                .left(relative(t.clamp(0., 1.)))
                .w(px(2.))
                .rounded(px(1.))
                .bg(color::TEXT),
        );
    }
    el
}

/// Damage into one target, for doubles option cards.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetRange {
    pub target: SharedString,
    pub range: Option<Range>,
    pub knocks_out: bool,
    pub if_mega: Option<Range>,
}

/// One of your moves this turn.
#[derive(IntoElement)]
pub struct OptionCard {
    id: ElementId,
    name: SharedString,
    kind: SharedString,
    type_name: Option<SharedString>,
    range: Option<Range>,
    if_mega: Option<Range>,
    tick: Option<f32>,
    targets: Vec<TargetRange>,
    verdict: SharedString,
    best: bool,
    idle: bool,
    row: bool,
    summary: bool,
    motion: MotionLevel,
}

impl OptionCard {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: "".into(),
            type_name: None,
            range: None,
            if_mega: None,
            tick: None,
            targets: Vec::new(),
            verdict: "".into(),
            best: false,
            idle: false,
            row: false,
            summary: false,
            motion: MotionLevel::Full,
        }
    }

    /// The move's type, shown as a type chip, and an optional note after it.
    pub fn kind(mut self, type_name: Option<&str>, note: &str) -> Self {
        self.type_name = type_name.map(|t| t.to_string().into());
        self.kind = note.to_string().into();
        self
    }

    /// Singles: one range, with the target's current health as the tick.
    pub fn range(mut self, range: Option<Range>, target_health: Option<f32>) -> Self {
        self.range = range;
        self.tick = target_health;
        self
    }

    /// Singles: secondary damage range if an un-Mega'd opponent Mega Evolves.
    pub fn if_mega(mut self, range: Option<Range>) -> Self {
        self.if_mega = range;
        self
    }

    /// Doubles: a range per target.
    pub fn targets(mut self, targets: Vec<TargetRange>) -> Self {
        self.targets = targets;
        self
    }

    pub fn verdict(mut self, verdict: impl Into<SharedString>) -> Self {
        self.verdict = verdict.into();
        self
    }

    pub fn best(mut self, best: bool) -> Self {
        self.best = best;
        self
    }

    /// The move can't do anything useful this turn.
    pub fn idle(mut self, idle: bool) -> Self {
        self.idle = idle;
        self
    }

    /// The list form for Narrow: name and verdict on the left, range on the right.
    pub fn row(mut self, row: bool) -> Self {
        self.row = row;
        self
    }

    /// A look back (review): no gauge, and the best card isn't lifted.
    pub fn summary(mut self, summary: bool) -> Self {
        self.summary = summary;
        self
    }

    fn render_row(self) -> AnyElement {
        let figure = if let Some(t) = self.targets.first() {
            t.range.map(|r| format!("{}%", r.label()))
        } else {
            self.range.map(|r| format!("{}%", r.label()))
        };
        let mut card = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(space::S5)
            .rounded(radius::THREAT)
            .bg(color::VEIL)
            .px(space::S9)
            .py(space::S5);
        if self.best {
            card = card
                .bg(color::KO_WASH)
                .shadow(vec![glow::ring(color::KO_EDGE, 1.)]);
        }
        card.when(self.idle, |el| el.opacity(0.55))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .type_style(px(15.), text::STRONG, color::TEXT)
                            .child(self.name),
                    )
                    .child(
                        div()
                            .type_style(
                                text::CAPTION,
                                if self.best {
                                    text::STRONG
                                } else {
                                    text::REGULAR
                                },
                                if self.best { color::KO } else { color::SOFT },
                            )
                            .child(self.verdict),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .type_style(px(22.), text::STRONG, color::TEXT)
                    .child(figure.unwrap_or("—".into())),
            )
            .into_any_element()
    }

    pub fn motion(mut self, motion: MotionLevel) -> Self {
        self.motion = motion;
        self
    }
}

impl RenderOnce for OptionCard {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.motion = self.motion.with_setting(cx);
        if self.row {
            return self.render_row();
        }
        let mut card = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .flex_col()
            .rounded(radius::OPTION)
            .bg(color::VEIL)
            .px(space::S8)
            .py(space::S7);
        if self.best {
            card = card.bg(color::KO_WASH).shadow(vec![
                glow::ring(color::KO_EDGE, 1.),
                glow::lifted(color::KO_GLOW),
            ]);
        }
        if self.idle {
            card = card.opacity(0.55);
        }

        let kind = div()
            .flex()
            .items_center()
            .gap(space::S2)
            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
            .when_some(self.type_name, |el, t| el.child(TypeChip::new(t)))
            .when(!self.kind.is_empty(), |el| el.child(self.kind.clone()));

        let figure = if !self.targets.is_empty() {
            div()
                .flex()
                .gap(space::S3)
                .mt(space::S3)
                .children(self.targets.iter().map(|t| {
                    let fg = if t.knocks_out { color::KO } else { color::TEXT };
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .type_style(
                            px(11.),
                            text::REGULAR,
                            if t.knocks_out { color::KO } else { color::SOFT },
                        )
                        .child(t.target.clone())
                        .child(
                            div().type_style(px(20.), text::STRONG, fg).child(
                                t.range
                                    .map(|r| format!("{}%", r.label()))
                                    .unwrap_or("—".into()),
                            ),
                        )
                        .when_some(t.if_mega, |el, mr| {
                            el.child(
                                div()
                                    .type_style(px(11.), text::REGULAR, color::MUTE)
                                    .child(format!("if Mega: {}%", mr.label())),
                            )
                        })
                }))
        } else {
            let range = self.range;
            div()
                .flex()
                .flex_col()
                .mt(space::S3)
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(space::S1)
                        .child(
                            div()
                                .type_style(text::RANGE, text::STRONG, color::TEXT)
                                .child(range.map(|r| r.label()).unwrap_or("—".into())),
                        )
                        .when(range.is_some(), |el| {
                            el.child(
                                div()
                                    .type_style(text::LABEL, text::REGULAR, color::SOFT)
                                    .child("%"),
                            )
                        }),
                )
                .when_some(self.if_mega, |el, mr| {
                    el.child(
                        div()
                            .type_style(px(11.), text::REGULAR, color::MUTE)
                            .child(format!("if Mega: {}%", mr.label())),
                    )
                })
        };

        let card = card
            .child(
                div()
                    .type_style(text::TITLE, text::STRONG, color::TEXT)
                    .child(self.name),
            )
            .child(kind)
            .child(figure)
            .when(self.targets.is_empty() && !self.summary, |el| {
                el.child(gauge(self.range, self.tick, color::YOU).mt(space::S4))
            })
            .child(
                div()
                    .mt(space::S4)
                    .type_style(
                        text::SECONDARY,
                        if self.best {
                            text::STRONG
                        } else {
                            text::REGULAR
                        },
                        if self.best { color::KO } else { color::SOFT },
                    )
                    .child(self.verdict),
            );

        if self.summary || !self.best {
            card.into_any_element()
        } else if self.motion.allows_movement() {
            card.with_animation(
                ElementId::NamedInteger(format!("{:?}-lift", self.id).into(), 0),
                Animation::new(motion::duration::ARRIVE + std::time::Duration::from_millis(1000)),
                |el, t| el.top(px(-6. * motion::delayed(t, 0.66))),
            )
            .into_any_element()
        } else {
            card.top(px(-6.)).into_any_element()
        }
    }
}

/// One of the opponent's moves into your active member.
#[derive(IntoElement)]
pub struct ThreatCard {
    name: SharedString,
    type_name: Option<SharedString>,
    note: SharedString,
    range: Option<Range>,
    unseen: bool,
}

impl ThreatCard {
    pub fn new(name: impl Into<SharedString>, range: Option<Range>) -> Self {
        Self {
            name: name.into(),
            type_name: None,
            note: "".into(),
            range,
            unseen: false,
        }
    }

    pub fn kind(mut self, type_name: Option<&str>, note: &str) -> Self {
        self.type_name = type_name.map(|t| t.to_string().into());
        self.note = note.to_string().into();
        self
    }

    /// Not seen in this battle yet.
    pub fn unseen(mut self, unseen: bool) -> Self {
        self.unseen = unseen;
        self
    }
}

impl RenderOnce for ThreatCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let card = div()
            .flex()
            .items_center()
            .gap(space::S5)
            .rounded(radius::THREAT)
            .px(space::S8)
            .py(space::S6);
        let card = if self.unseen {
            card.shadow(vec![glow::ring(color::HAIR, 1.)])
        } else {
            card.bg(color::VEIL)
        };
        card.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .type_style(text::TITLE, text::STRONG, color::TEXT)
                        .child(self.name),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(space::S3)
                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                        .when_some(self.type_name, |el, t| el.child(TypeChip::new(t)))
                        .child(self.note),
                ),
        )
        .child(
            div()
                .flex_none()
                .type_style(text::RANGE_SMALL, text::STRONG, color::TEXT)
                .whitespace_nowrap()
                .child(
                    self.range
                        .map(|r| format!("{}%", r.label()))
                        .unwrap_or("—".into()),
                ),
        )
    }
}

/// A line in the "so far" panel: a seen fact, or a candidate with how often it appears.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub name: SharedString,
    /// None for a fact seen in battle.
    pub percent: Option<u8>,
    pub picture: Option<PathBuf>,
    pub ruled_out: bool,
}

impl Known {
    pub fn seen(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            percent: None,
            picture: None,
            ruled_out: false,
        }
    }

    pub fn likely(name: impl Into<SharedString>, percent: u8) -> Self {
        Self {
            name: name.into(),
            percent: Some(percent),
            picture: None,
            ruled_out: false,
        }
    }

    pub fn picture(mut self, picture: Option<PathBuf>) -> Self {
        self.picture = picture;
        self
    }
}

/// What is known about the opponent's active member.
#[derive(IntoElement)]
pub struct SoFarPanel {
    title: SharedString,
    lines: Vec<Known>,
}

impl SoFarPanel {
    pub fn new(title: impl Into<SharedString>, lines: Vec<Known>) -> Self {
        Self {
            title: title.into(),
            lines,
        }
    }
}

impl RenderOnce for SoFarPanel {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        veil_panel(radius::OPTION)
            .px(space::S9)
            .py(space::S7)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .pb(space::S2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space::S2)
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child(super::primitives::icon(
                                crate::assets::Icon::Known,
                                px(15.),
                                color::SOFT,
                            ))
                            .child(self.title),
                    )
                    .child(
                        div()
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child("how often"),
                    ),
            )
            .when(self.lines.is_empty(), |el| {
                el.child(
                    div()
                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                        .child(
                            "Nothing seen yet. Likely moves and items appear once it's recognised.",
                        ),
                )
            })
            .children(self.lines.into_iter().map(|k| {
                let fact = k.percent.is_none();
                div()
                    .flex()
                    .items_center()
                    .gap(space::S4)
                    .py(space::S1)
                    .type_style(
                        text::SECONDARY,
                        if fact { text::STRONG } else { text::REGULAR },
                        if fact { color::TEXT } else { color::SOFT },
                    )
                    .when(k.ruled_out, |el| el.opacity(0.38).line_through())
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(space::S3)
                            .when_some(k.picture, |el, p| el.child(picture(&p, px(20.))))
                            .child(k.name),
                    )
                    .when_some(k.percent, |el, p| {
                        el.child(
                            div()
                                .w(px(110.))
                                .h(px(5.))
                                .rounded(px(3.))
                                .bg(color::TRACK)
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(p as f32 / 100.))
                                        .rounded(px(3.))
                                        .bg(color::THEM),
                                ),
                        )
                    })
                    .child(
                        div()
                            .w(px(34.))
                            .text_right()
                            .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                            .child(k.percent.map(|p| p.to_string()).unwrap_or("seen".into())),
                    )
            }))
    }
}

/// A result pill: win or loss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Loss,
}

/// In team preview: what happened last time against this opponent.
#[derive(IntoElement)]
pub struct LastTimeCard {
    opponent: SharedString,
    when: SharedString,
    outcome: Outcome,
    result: SharedString,
    rows: Vec<(SharedString, SharedString)>,
}

impl LastTimeCard {
    pub fn new(
        opponent: impl Into<SharedString>,
        when: impl Into<SharedString>,
        outcome: Outcome,
        result: impl Into<SharedString>,
        rows: Vec<(SharedString, SharedString)>,
    ) -> Self {
        Self {
            opponent: opponent.into(),
            when: when.into(),
            outcome,
            result: result.into(),
            rows,
        }
    }
}

impl RenderOnce for LastTimeCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (pill_bg, pill_fg) = match self.outcome {
            Outcome::Win => (
                Rgba {
                    a: 0.15,
                    ..color::HP_OK
                },
                color::HP_OK,
            ),
            Outcome::Loss => (color::LOW_WASH, color::HP_LOW),
        };
        veil_panel(radius::PANEL)
            .w_full()
            .px(space::S9)
            .py(space::S8)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S2)
                    .type_style(text::LABEL, text::STRONG, color::TEXT)
                    .child(super::primitives::icon(
                        crate::assets::Icon::History,
                        px(15.),
                        color::SOFT,
                    ))
                    .child(format!("Last time against {}", self.opponent)),
            )
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .mb(space::S3)
                    .child(self.when),
            )
            .child(
                div().flex().child(
                    div()
                        .px(space::S4)
                        .py(px(3.))
                        .rounded(radius::PILL)
                        .bg(pill_bg)
                        .type_style(text::CAPTION, text::STRONG, pill_fg)
                        .child(self.result),
                ),
            )
            .child(
                div()
                    .mt(space::S4)
                    .children(self.rows.into_iter().map(|(k, v)| {
                        div()
                            .flex()
                            .justify_between()
                            .gap(space::S4)
                            .py(px(7.))
                            .border_t_1()
                            .border_color(color::HAIR)
                            .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                            .child(div().flex_none().child(k))
                            .child(
                                div()
                                    .text_right()
                                    .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                    .child(v),
                            )
                    })),
            )
    }
}

/// What an unsure reading came from: the cut-out of the game's screen.
#[derive(IntoElement)]
pub struct EvidenceCrop {
    caption: SharedString,
    image: Option<PathBuf>,
    placeholder: SharedString,
}

impl EvidenceCrop {
    pub fn new(caption: impl Into<SharedString>, image: Option<PathBuf>) -> Self {
        Self {
            caption: caption.into(),
            image,
            placeholder: "".into(),
        }
    }

    /// Text shown where the image would be, for demos and missing crops.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }
}

impl RenderOnce for EvidenceCrop {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let frame = div()
            .h(px(52.))
            .mt(space::S1)
            .rounded(radius::CROP)
            .overflow_hidden()
            .bg(color::DEEP)
            .flex()
            .items_center()
            .justify_center();
        let frame = match self.image {
            Some(p) => frame.child(img(p).h_full().object_fit(ObjectFit::Contain)),
            None => frame.child(
                div()
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child(self.placeholder),
            ),
        };
        div()
            .mt(space::S4)
            .child(
                div()
                    .type_style(px(11.), text::REGULAR, color::MUTE)
                    .child(self.caption),
            )
            .child(frame)
    }
}

/// The "what did it use?" check for an unsure reading.
#[derive(IntoElement)]
pub struct CorrectionCard {
    question: SharedString,
    explain: SharedString,
    status: Option<SharedString>,
    read_as: Option<SharedString>,
    crop: EvidenceCrop,
    choices: Vec<SharedString>,
    chosen: Option<usize>,
    /// A text field under the choices, for "Something else".
    field: Option<AnyElement>,
    on_choose: Option<Choose>,
    on_save: Option<Act>,
    on_skip: Option<Act>,
}

impl CorrectionCard {
    pub fn new(
        question: impl Into<SharedString>,
        crop: EvidenceCrop,
        choices: Vec<SharedString>,
    ) -> Self {
        Self {
            question: question.into(),
            explain: "This reading was unsure. Pick what the game said.".into(),
            status: None,
            read_as: None,
            crop,
            choices,
            chosen: Some(0),
            field: None,
            on_choose: None,
            on_save: None,
            on_skip: None,
        }
    }

    pub fn chosen(mut self, chosen: Option<usize>) -> Self {
        self.chosen = chosen;
        self
    }

    pub fn explain(mut self, explain: impl Into<SharedString>) -> Self {
        self.explain = explain.into();
        self
    }

    pub fn read_as(mut self, text: impl Into<SharedString>) -> Self {
        self.read_as = Some(text.into());
        self
    }

    pub fn status(mut self, status: Option<SharedString>) -> Self {
        self.status = status;
        self
    }

    pub fn field(mut self, field: impl IntoElement) -> Self {
        self.field = Some(field.into_any_element());
        self
    }

    pub fn on_choose(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Rc::new(f));
        self
    }

    pub fn on_save(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_save = Some(Rc::new(f));
        self
    }

    pub fn on_skip(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_skip = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for CorrectionCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let chosen = self.chosen;
        let choose = self.on_choose;
        let save = self.on_save;
        let skip = self.on_skip;
        div()
            .rounded(radius::PANEL)
            .bg(color::CHECK_WASH)
            .shadow(vec![glow::ring(color::CHECK_EDGE, 1.5)])
            .px(space::S9)
            .py(space::S8)
            .when_some(self.status, |el, msg| {
                el.child(
                    div().mb(space::S3).flex().child(
                        div()
                            .px(space::S4)
                            .py(space::S1)
                            .rounded(radius::PILL)
                            .bg(color::OK_WASH)
                            .shadow(vec![glow::ring(color::OK_EDGE, 1.)])
                            .type_style(text::PILL, text::STRONG, color::HP_OK)
                            .child(msg),
                    ),
                )
            })
            .child(
                div()
                    .type_style(text::TITLE, text::STRONG, color::TEXT)
                    .child(self.question),
            )
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child(self.explain),
            )
            .child(self.crop)
            .when_some(self.read_as, |el, text| {
                el.child(
                    div()
                        .mt(space::S3)
                        .px(space::S4)
                        .py(space::S2)
                        .rounded(radius::CROP)
                        .bg(color::DEEP)
                        .flex()
                        .flex_wrap()
                        .gap(space::S2)
                        .child(
                            div()
                                .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                                .child("Read as:"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .type_style(text::CAPTION, text::STRONG, color::TEXT)
                                .child(text),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(space::S2)
                    .mt(space::S4)
                    .children(self.choices.into_iter().enumerate().map(move |(i, c)| {
                        let on = chosen == Some(i);
                        let choose = choose.clone();
                        div()
                            .id(("choice", i))
                            .map(|el| {
                                if on {
                                    el.pressable_tint()
                                } else {
                                    el.pressable(Backing::Raised)
                                }
                            })
                            .when_some(choose, |el, f| {
                                el.on_click(move |_, window, cx| f(i, window, cx))
                            })
                            .px(space::S5)
                            .py(space::S2)
                            .rounded(radius::PILL)
                            .bg(if on { color::CHECK } else { color::VEIL_2 })
                            .type_style(
                                text::SECONDARY,
                                if on { text::STRONG } else { text::REGULAR },
                                if on { color::NIGHT } else { color::TEXT },
                            )
                            .child(c)
                    })),
            )
            .when_some(self.field, |el, field| {
                el.child(
                    div()
                        .mt(space::S4)
                        .h(px(34.))
                        .px(space::S5)
                        .flex()
                        .items_center()
                        .rounded(radius::PILL)
                        .bg(color::VEIL_2)
                        .text_size(text::SECONDARY)
                        .child(field),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(space::S3)
                    .mt(space::S5)
                    .when_some(save, |el, f| {
                        el.child(
                            Button::new("save-fix", "Save fix")
                                .primary()
                                .compact()
                                .on_click(move |_, w, cx| f(w, cx)),
                        )
                    })
                    .child(
                        Button::new("skip-fix", "Skip")
                            .compact()
                            .when_some(skip, |b, f| b.on_click(move |_, w, cx| f(w, cx))),
                    ),
            )
    }
}

/// A side's members at one moment (review).
#[derive(IntoElement)]
pub struct SideSnapshot {
    side: Side,
    title: SharedString,
    rows: Vec<(SharedString, f32, SharedString, Option<PathBuf>)>,
}

impl SideSnapshot {
    pub fn new(side: Side, title: impl Into<SharedString>) -> Self {
        Self {
            side,
            title: title.into(),
            rows: Vec::new(),
        }
    }

    /// A member: name, health fraction, figure to show, optional picture.
    pub fn row(
        mut self,
        name: &str,
        fraction: f32,
        figure: &str,
        picture: Option<PathBuf>,
    ) -> Self {
        self.rows.push((
            name.to_string().into(),
            fraction,
            figure.to_string().into(),
            picture,
        ));
        self
    }
}

impl RenderOnce for SideSnapshot {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let them = self.side == Side::Them;
        div()
            .rounded(radius::SIDE_CARD)
            .bg(color::VEIL)
            .px(px(26.))
            .py(space::S9)
            .when(them, |el| el.text_right())
            .child(
                div()
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child(self.title),
            )
            .child(div().mt(space::S5).children(self.rows.into_iter().map(
                move |(name, f, fig, pic)| {
                    let out = f <= 0.;
                    let label = div()
                        .w(px(140.))
                        .flex()
                        .items_center()
                        .gap(space::S2)
                        .whitespace_nowrap()
                        .when(them, |el| el.justify_end())
                        .when(out, |el| el.line_through().text_color(color::MUTE))
                        .when_some(pic.clone().filter(|_| !them), |el, p| {
                            el.child(picture_facing(&p, px(26.), true, cx))
                        })
                        .child(name)
                        .when_some(pic.filter(|_| them), |el, p| {
                            el.child(picture_facing(&p, px(26.), false, cx))
                        });
                    let bar = div()
                        .flex_1()
                        .h(px(8.))
                        .rounded(px(4.))
                        .bg(color::TRACK)
                        .flex()
                        .when(them, |el| el.justify_end())
                        .child(
                            div()
                                .h_full()
                                .w(relative(f.clamp(0., 1.)))
                                .rounded(px(4.))
                                .bg(color::health(f)),
                        );
                    let figure = div()
                        .w(px(46.))
                        .when(!them, |el| el.text_right())
                        .when(out, |el| el.text_color(color::MUTE))
                        .child(fig);
                    let row = div()
                        .flex()
                        .items_center()
                        .gap(space::S4)
                        .py(space::S1)
                        .type_style(text::SECONDARY, text::REGULAR, color::TEXT);
                    if them {
                        row.child(figure).child(bar).child(label)
                    } else {
                        row.child(label).child(bar).child(figure)
                    }
                },
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::Range;

    #[test]
    fn range_label_floors() {
        assert_eq!(Range::new(0.468, 0.559).label(), "46–55");
        assert_eq!(Range::new(0.98, 1.163).label(), "98–116");
    }
}
