//! Motion tokens: easing curves, durations and the reduced-motion setting.

use std::time::Duration;

use gpui_kit::{Animation, App, Global};

/// The user's motion setting, for the whole window.
#[derive(Clone, Copy, Debug, Default)]
pub struct MotionSetting(pub MotionLevel);

impl Global for MotionSetting {}

/// Durations, in milliseconds.
pub mod duration {
    use super::Duration;

    pub const QUICK: Duration = Duration::from_millis(120);
    pub const BASE: Duration = Duration::from_millis(240);
    pub const PANEL: Duration = Duration::from_millis(300);
    pub const ARRIVE: Duration = Duration::from_millis(500);
    pub const DRAIN: Duration = Duration::from_millis(700);
    pub const TRAIL: Duration = Duration::from_millis(900);
}

/// How much the UI animates. Set from Appearance and motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum MotionLevel {
    #[default]
    Full,
    /// No sliding or lifting; fades and bars only, at most 150 ms; no trail.
    Reduced,
    /// Every change is instant.
    Off,
}

impl MotionLevel {
    /// The calmer of this level and the user's setting.
    pub fn with_setting(self, cx: &App) -> Self {
        self.max(cx.try_global::<MotionSetting>().map_or(Self::Full, |m| m.0))
    }

    /// The duration to use for an animation of `full` length at this level,
    /// or `None` when the change should be instant.
    pub fn scale(self, full: Duration) -> Option<Duration> {
        match self {
            MotionLevel::Full => Some(full),
            MotionLevel::Reduced => Some(full.min(Duration::from_millis(150))),
            MotionLevel::Off => None,
        }
    }

    pub fn allows_movement(self) -> bool {
        self == MotionLevel::Full
    }
}

/// A CSS-style cubic Bézier easing curve from (0, 0) to (1, 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicBezier {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

impl CubicBezier {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    fn sample(a1: f32, a2: f32, t: f32) -> f32 {
        let u = 1. - t;
        3. * u * u * t * a1 + 3. * u * t * t * a2 + t * t * t
    }

    fn slope(a1: f32, a2: f32, t: f32) -> f32 {
        let u = 1. - t;
        3. * u * u * a1 + 6. * u * t * (a2 - a1) + 3. * t * t * (1. - a2)
    }

    /// Eased progress for linear progress `x` in 0..=1.
    pub fn ease(&self, x: f32) -> f32 {
        let x = x.clamp(0., 1.);
        if x == 0. || x == 1. {
            return x;
        }
        // Find the curve parameter whose x matches, by Newton steps with a
        // bisection fallback where the slope is too flat.
        let mut t = x;
        for _ in 0..8 {
            let err = Self::sample(self.x1, self.x2, t) - x;
            if err.abs() < 1e-5 {
                return Self::sample(self.y1, self.y2, t);
            }
            let d = Self::slope(self.x1, self.x2, t);
            if d.abs() < 1e-6 {
                break;
            }
            t = (t - err / d).clamp(0., 1.);
        }
        let (mut lo, mut hi) = (0f32, 1f32);
        t = x;
        for _ in 0..30 {
            let v = Self::sample(self.x1, self.x2, t);
            if (v - x).abs() < 1e-5 {
                break;
            }
            if v < x {
                lo = t;
            } else {
                hi = t;
            }
            t = (lo + hi) / 2.;
        }
        Self::sample(self.y1, self.y2, t)
    }
}

/// Most things: bars, arrivals, lifting.
pub const SETTLE: CubicBezier = CubicBezier::new(0.2, 0., 0., 1.);
/// Things leaving.
pub const LEAVE: CubicBezier = CubicBezier::new(0.4, 0., 1., 1.);

/// A one-shot animation with the settle curve.
pub fn settle(length: Duration) -> Animation {
    Animation::new(length).with_easing(|t| SETTLE.ease(t))
}

/// A one-shot animation with the leave curve.
pub fn leave(length: Duration) -> Animation {
    Animation::new(length).with_easing(|t| LEAVE.ease(t))
}

/// Delays the start of an eased curve: returns 0 until `delay` (a fraction of
/// the whole animation) has passed, then runs the curve over the rest.
pub fn delayed(t: f32, delay: f32) -> f32 {
    if t <= delay {
        0.
    } else {
        SETTLE.ease((t - delay) / (1. - delay))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_hits_its_ends() {
        assert_eq!(SETTLE.ease(0.), 0.);
        assert_eq!(SETTLE.ease(1.), 1.);
    }

    #[test]
    fn settle_is_fast_then_slow() {
        assert!(SETTLE.ease(0.2) > 0.5);
        assert!(SETTLE.ease(0.5) > 0.85);
    }

    #[test]
    fn bezier_is_monotonic() {
        let mut last = 0.;
        for i in 1..=100 {
            let v = SETTLE.ease(i as f32 / 100.);
            assert!(v >= last - 1e-4);
            last = v;
        }
    }

    #[test]
    fn linear_bezier_is_identity() {
        let linear = CubicBezier::new(0.25, 0.25, 0.75, 0.75);
        for i in 0..=10 {
            let x = i as f32 / 10.;
            assert!((linear.ease(x) - x).abs() < 1e-3);
        }
    }

    #[test]
    fn reduced_motion_caps_length() {
        assert_eq!(
            MotionLevel::Reduced.scale(duration::DRAIN),
            Some(Duration::from_millis(150))
        );
        assert_eq!(MotionLevel::Off.scale(duration::DRAIN), None);
        assert_eq!(
            MotionLevel::Full.scale(duration::BASE),
            Some(duration::BASE)
        );
    }
}
