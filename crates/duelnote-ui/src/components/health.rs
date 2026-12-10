use gpui_kit::*;

use super::primitives::{Side, TextStyleExt};
use crate::{
    motion::{self, MotionLevel},
    theme::{color, glow, radius, space, text},
};

/// A health bar that drains toward its own side's edge. When `from` differs
/// from `fraction`, the coloured bar drains first and a pale trail catches up.
#[derive(IntoElement)]
pub struct HealthBar {
    id: ElementId,
    side: Side,
    fraction: f32,
    from: Option<f32>,
    height: Pixels,
    motion: MotionLevel,
}

impl HealthBar {
    pub fn new(id: impl Into<ElementId>, side: Side, fraction: f32) -> Self {
        Self {
            id: id.into(),
            side,
            fraction: fraction.clamp(0., 1.),
            from: None,
            height: px(12.),
            motion: MotionLevel::Full,
        }
    }

    /// The value before the latest change, to animate from.
    pub fn from(mut self, from: Option<f32>) -> Self {
        self.from = from.map(|f| f.clamp(0., 1.));
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = height;
        self
    }

    pub fn motion(mut self, motion: MotionLevel) -> Self {
        self.motion = motion;
        self
    }
}

fn segment(side: Side, width: f32, fill: Rgba) -> Div {
    let el = div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(relative(width))
        .rounded(radius::BAR)
        .bg(fill);
    match side {
        Side::You => el.left_0(),
        Side::Them => el.right_0(),
    }
}

impl RenderOnce for HealthBar {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.motion = self.motion.with_setting(cx);
        let target = self.fraction;
        let fill = color::health(target);
        let bar_glow = glow::soft(Rgba { a: 0.45, ..fill }, 16.);
        let track = div()
            .relative()
            .w_full()
            .h(self.height)
            .rounded(radius::BAR)
            .bg(color::TRACK);

        let animate = self.from.filter(|from| (from - target).abs() > 0.001).zip(
            self.motion
                .scale(motion::duration::DRAIN + motion::duration::TRAIL),
        );

        match animate {
            None => track
                .child(segment(self.side, target, fill).shadow(vec![bar_glow]))
                .into_any_element(),
            Some((from, length)) => {
                let side = self.side;
                let with_trail = self.motion.allows_movement();
                // One clock drives both phases: the bar drains over the first
                // part, then the trail catches up after a short hold.
                let drain_end = 0.54;
                let key = (target * 1000.) as usize;
                track
                    .child(div().size_full().with_animation(
                        ElementId::NamedInteger(format!("{:?}-hp", self.id).into(), key as u64),
                        Animation::new(length),
                        move |el, t| {
                            let bar_t = motion::SETTLE.ease((t / drain_end).min(1.));
                            let bar = from + (target - from) * bar_t;
                            let trail = if with_trail {
                                from + (target - from) * motion::delayed(t, drain_end + 0.08)
                            } else {
                                target
                            };
                            el.child(segment(side, trail.max(bar), color::TRAIL))
                                .child(segment(side, bar, fill).shadow(vec![bar_glow.clone()]))
                        },
                    ))
                    .into_any_element()
            }
        }
    }
}

/// One side's total health across a battle, with a turn marked.
#[derive(IntoElement)]
pub struct HealthCurve {
    side: Side,
    title: SharedString,
    /// Total health after each turn, 0..=1, starting before turn 1.
    points: Vec<f32>,
    marked: Option<usize>,
}

impl HealthCurve {
    pub fn new(side: Side, title: impl Into<SharedString>, points: Vec<f32>) -> Self {
        Self {
            side,
            title: title.into(),
            points,
            marked: None,
        }
    }

    /// The turn to mark, as an index into the points.
    pub fn marked(mut self, index: Option<usize>) -> Self {
        self.marked = index;
        self
    }
}

impl RenderOnce for HealthCurve {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let line = self.side.color();
        let points = self.points;
        let marked = self.marked;
        let note = marked.map(|m| format!("Turn {m} marked"));
        let chart = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let n = points.len().max(2) - 1;
                let w = bounds.size.width.as_f32();
                let h = bounds.size.height.as_f32();
                let x = |i: usize| bounds.origin.x + px(w * i as f32 / n as f32);
                let y = |v: f32| bounds.origin.y + px(4. + (h - 8.) * (1. - v.clamp(0., 1.)));
                if let Some(m) = marked.filter(|m| *m <= n) {
                    let band = px((w / n as f32).max(24.) * 0.8);
                    let mark = Bounds::new(
                        point(x(m) - band / 2., bounds.origin.y),
                        size(band, bounds.size.height),
                    );
                    window.paint_quad(fill(mark, color::VEIL_2).corner_radii(px(10.)));
                }
                let mut path =
                    PathBuilder::stroke(px(3.)).with_style(PathStyle::Stroke(StrokeOptions {
                        line_width: 3.,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    }));
                for (i, v) in points.iter().enumerate() {
                    if i == 0 {
                        path.move_to(point(x(i), y(*v)));
                    } else {
                        path.line_to(point(x(i), y(*v)));
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, line);
                }
            },
        )
        .w_full()
        .h(px(96.));
        let mut title = div().flex().justify_between().mb(space::S5).type_style(
            text::SECONDARY,
            text::REGULAR,
            color::SOFT,
        );
        title = match self.side {
            Side::You => title.child(self.title).children(note),
            Side::Them => title.children(note).child(self.title),
        };
        div()
            .rounded(radius::PANEL)
            .bg(color::VEIL)
            .px(space::S10)
            .py(space::S8)
            .child(title)
            .child(chart)
    }
}
