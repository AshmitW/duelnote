use std::path::PathBuf;

use gpui_kit::{prelude::FluentBuilder, *};

use super::{
    health::HealthBar,
    primitives::{Side, Tag, TextStyleExt, picture, picture_facing},
};
use crate::{
    motion::MotionLevel,
    theme::{color, glow, radius, space, text},
};

/// How health is shown: exact for your side, a whole percent for theirs.
#[derive(Clone, Debug, PartialEq)]
pub enum HealthFigure {
    Exact { current: u16, max: u16 },
    Percent(u8),
}

impl HealthFigure {
    pub fn fraction(&self) -> f32 {
        match self {
            HealthFigure::Exact { current, max } if *max > 0 => *current as f32 / *max as f32,
            HealthFigure::Exact { .. } => 0.,
            HealthFigure::Percent(p) => *p as f32 / 100.,
        }
    }
}

/// A teammate waiting on the bench.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchMate {
    pub name: SharedString,
    /// None when health isn't known.
    pub percent: Option<u8>,
    pub fainted: bool,
    /// Not seen yet: an opponent's member that hasn't come out.
    pub unseen: bool,
    pub picture: Option<PathBuf>,
}

impl BenchMate {
    pub fn new(name: impl Into<SharedString>, percent: Option<u8>) -> Self {
        Self {
            name: name.into(),
            percent,
            fainted: false,
            unseen: false,
            picture: None,
        }
    }

    pub fn unseen() -> Self {
        Self {
            name: "Not seen yet".into(),
            percent: None,
            fainted: false,
            unseen: true,
            picture: None,
        }
    }

    pub fn fainted(mut self) -> Self {
        self.fainted = true;
        self.percent = Some(0);
        self
    }

    pub fn picture(mut self, picture: Option<PathBuf>) -> Self {
        self.picture = picture;
        self
    }
}

#[derive(IntoElement)]
struct BenchChip(BenchMate);

impl RenderOnce for BenchChip {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mate = self.0;
        let label: SharedString = match (&mate.picture, mate.percent) {
            _ if mate.unseen => mate.name.clone(),
            (Some(_), Some(p)) => format!("{p}%").into(),
            (Some(_), None) => "".into(),
            _ if mate.fainted => mate.name.clone(),
            (None, Some(p)) if p < 100 => format!("{} {p}%", mate.name).into(),
            (None, _) => mate.name.clone(),
        };
        let has_pic = mate.picture.is_some() && !mate.unseen;
        div()
            .flex()
            .items_center()
            .gap(space::S1)
            .h(px(30.))
            .px(space::S4)
            .rounded(radius::PILL)
            .whitespace_nowrap()
            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
            .when(has_pic, |el| {
                if label.is_empty() {
                    el.px(px(2.))
                } else {
                    el.pl(px(2.))
                }
            })
            .shadow(vec![glow::ring(color::HAIR, 1.)])
            .when(mate.fainted, |el| el.opacity(0.45).line_through())
            .when_some(mate.picture.filter(|_| !mate.unseen), |el, p| {
                el.child(picture(&p, px(28.)))
            })
            .when(!label.is_empty(), |el| el.child(label))
    }
}

/// One battler on the stage: who it is, its health, what is known, its bench.
#[derive(IntoElement)]
pub struct SideCard {
    id: ElementId,
    side: Side,
    role: SharedString,
    name: SharedString,
    health: HealthFigure,
    previous: Option<f32>,
    tags: Vec<Tag>,
    bench: Vec<BenchMate>,
    picture: Option<PathBuf>,
    /// A small line under the name ("Shown as Sparky").
    shown: Option<SharedString>,
    /// Shown under the health bar: the question about a nickname.
    extra: Option<AnyElement>,
    selected: bool,
    compact: bool,
    dense: bool,
    motion: MotionLevel,
}

impl SideCard {
    pub fn new(
        id: impl Into<ElementId>,
        side: Side,
        role: impl Into<SharedString>,
        name: impl Into<SharedString>,
        health: HealthFigure,
    ) -> Self {
        Self {
            id: id.into(),
            side,
            role: role.into(),
            name: name.into(),
            health,
            previous: None,
            tags: Vec::new(),
            bench: Vec::new(),
            picture: None,
            shown: None,
            extra: None,
            selected: false,
            compact: false,
            dense: false,
            motion: MotionLevel::Full,
        }
    }

    pub fn previous(mut self, fraction: Option<f32>) -> Self {
        self.previous = fraction;
        self
    }

    pub fn tag(mut self, tag: Tag) -> Self {
        self.tags.push(tag);
        self
    }

    pub fn tags(mut self, tags: impl IntoIterator<Item = Tag>) -> Self {
        self.tags.extend(tags);
        self
    }

    pub fn bench(mut self, bench: Vec<BenchMate>) -> Self {
        self.bench = bench;
        self
    }

    pub fn picture(mut self, picture: Option<PathBuf>) -> Self {
        self.picture = picture;
        self
    }

    pub fn shown(mut self, line: Option<impl Into<SharedString>>) -> Self {
        self.shown = line.map(Into::into);
        self
    }

    pub fn extra(mut self, element: Option<AnyElement>) -> Self {
        self.extra = element;
        self
    }

    /// The slot you are choosing for (doubles).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Half-width cards for doubles and narrow windows.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// The one-column strip: name and health on one row, the bar under them,
    /// no tags or bench. Both sides read left to right.
    pub fn dense(mut self, dense: bool) -> Self {
        self.dense = dense;
        self
    }

    pub fn motion(mut self, motion: MotionLevel) -> Self {
        self.motion = motion;
        self
    }

    fn render_dense(self) -> AnyElement {
        let figure = match &self.health {
            HealthFigure::Exact { current, max } => (current.to_string(), format!("/ {max}")),
            HealthFigure::Percent(p) => (p.to_string(), "%".to_string()),
        };
        div()
            .id(self.id.clone())
            .rounded(radius::OPTION)
            .bg(color::VEIL)
            .px(space::S10)
            .py(space::S8)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_end()
                    .child(
                        div()
                            .child(
                                div()
                                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                                    .child(self.role),
                            )
                            .child(
                                div()
                                    .type_style(text::NAME_COMPACT, text::STRONG, color::TEXT)
                                    .child(self.name),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(space::S2)
                            .child(
                                div()
                                    .type_style(text::HEALTH_COMPACT, text::STRONG, color::TEXT)
                                    .child(figure.0),
                            )
                            .child(
                                div()
                                    .type_style(text::TITLE, text::REGULAR, color::SOFT)
                                    .child(figure.1),
                            ),
                    ),
            )
            .child(
                div().mt(space::S5).child(
                    HealthBar::new(self.id, Side::You, self.health.fraction())
                        .from(self.previous)
                        .height(px(9.))
                        .motion(self.motion),
                ),
            )
            .into_any_element()
    }
}

impl RenderOnce for SideCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.dense {
            return self.render_dense();
        }
        let them = self.side == Side::Them;
        let (name_size, hp_size, pic_size, pad) = if self.compact {
            (text::NAME_COMPACT, text::HEALTH_COMPACT, px(84.), space::S9)
        } else {
            (text::NAME, text::HEALTH, px(132.), px(26.))
        };

        let figure = match &self.health {
            HealthFigure::Exact { current, max } => (current.to_string(), format!("/ {max}")),
            HealthFigure::Percent(p) => (p.to_string(), "%".to_string()),
        };
        let health_row = div()
            .flex()
            .items_baseline()
            .gap(space::S2)
            .mt(if self.compact { space::S2 } else { space::S5 })
            .when(them, |el| el.justify_end())
            .child(
                div()
                    .type_style(hp_size, text::STRONG, color::TEXT)
                    .line_height(relative(1.))
                    .child(figure.0),
            )
            .child(
                div()
                    .type_style(text::TITLE, text::REGULAR, color::SOFT)
                    .child(figure.1),
            );

        let rows = |items: Vec<AnyElement>| {
            div()
                .flex()
                .flex_wrap()
                .gap(space::S2)
                .mt(space::S6)
                .when(them, |el| el.justify_end())
                .children(items)
        };

        let mut card = div()
            .id(self.id.clone())
            .relative()
            .overflow_hidden()
            .rounded(if self.compact {
                radius::SIDE_CARD_COMPACT
            } else {
                radius::SIDE_CARD
            })
            .bg(color::VEIL)
            .p(pad)
            .when(them, |el| el.text_right());

        if self.selected {
            card = card.shadow(vec![
                glow::ring(color::YOU, 1.5),
                glow::lifted(color::YOU_GLOW),
            ]);
        }

        if let Some(p) = self.picture.clone() {
            let (shade_size, shade_top, shade_edge, shade_blur, pic_top, pic_edge) = if self.compact
            {
                (px(64.), px(14.), px(14.), 56., px(4.), px(4.))
            } else {
                (px(100.), px(24.), px(26.), 80., px(6.), px(10.))
            };
            let shade = div()
                .absolute()
                .top(shade_top)
                .size(shade_size)
                .rounded(radius::PILL)
                .shadow(vec![glow::soft(self.side.glow(), shade_blur)]);
            let pic = picture_facing(&p, pic_size, !them, cx)
                .absolute()
                .top(pic_top);
            card = match self.side {
                Side::You => card
                    .child(shade.right(shade_edge))
                    .child(pic.right(pic_edge)),
                Side::Them => card.child(shade.left(shade_edge)).child(pic.left(pic_edge)),
            };
        }

        let tags: Vec<AnyElement> = self
            .tags
            .into_iter()
            .map(|t| t.into_any_element())
            .collect();
        let bench: Vec<AnyElement> = self
            .bench
            .into_iter()
            .map(|b| BenchChip(b).into_any_element())
            .collect();

        card.child(
            div()
                .relative()
                .child(
                    div()
                        .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                        .child(self.role),
                )
                .child(
                    div()
                        .type_style(name_size, text::STRONG, color::TEXT)
                        .line_height(relative(1.15))
                        .mt(px(2.))
                        .child(self.name),
                )
                .when_some(self.shown, |el, line| {
                    el.child(
                        div()
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child(line),
                    )
                })
                .child(health_row)
                .child(
                    div().mt(space::S5).child(
                        HealthBar::new(self.id, self.side, self.health.fraction())
                            .from(self.previous)
                            .height(if self.compact { px(9.) } else { px(12.) })
                            .motion(self.motion),
                    ),
                )
                .when_some(self.extra, |el, extra| el.child(extra))
                .when(!tags.is_empty(), |el| el.child(rows(tags)))
                .when(!bench.is_empty(), |el| el.child(rows(bench).mt(space::S3))),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::HealthFigure;

    #[test]
    fn health_fraction() {
        assert_eq!(
            HealthFigure::Exact {
                current: 50,
                max: 200
            }
            .fraction(),
            0.25
        );
        assert_eq!(HealthFigure::Exact { current: 0, max: 0 }.fraction(), 0.);
        assert_eq!(HealthFigure::Percent(48).fraction(), 0.48);
    }
}
