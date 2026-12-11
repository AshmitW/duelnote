//! Layout profiles: where things are on the screen, as data.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::image::PixelRect;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    TopLeft,
    TopCenter,
    TopRight,
    Center,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Anchor {
    /// The anchor point on a screen of the given size.
    fn point(self, width: f32, height: f32) -> (f32, f32) {
        match self {
            Anchor::TopLeft => (0., 0.),
            Anchor::TopCenter => (width / 2., 0.),
            Anchor::TopRight => (width, 0.),
            Anchor::Center => (width / 2., height / 2.),
            Anchor::BottomLeft => (0., height),
            Anchor::BottomCenter => (width / 2., height),
            Anchor::BottomRight => (width, height),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub struct Region {
    pub anchor: Anchor,
    /// x, y, width, height on the reference frame.
    pub rect: [f32; 4],
}

/// The screens the reader tells apart.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum ScreenType {
    TeamPreview,
    BattleIdle,
    MoveMenu,
    TargetPanel,
    Switch,
    BattleInfo,
    /// The battle log, opened mid-turn: its lines are old messages.
    BattleLog,
    Results,
    /// Anything else: animations, menus, loading.
    Other,
}

/// A screen is recognised by a label reading as the given text.
#[derive(Clone, Debug, Deserialize)]
pub struct ScreenCheck {
    pub screen: ScreenType,
    pub region: String,
    pub text: String,
    #[serde(default)]
    pub prefix: bool,
    #[serde(default = "default_similarity")]
    pub min_similarity: f32,
}

fn default_similarity() -> f32 {
    0.75
}

#[derive(Clone, Debug, Deserialize)]
pub struct Profile {
    pub name: String,
    pub version: u32,
    pub reference: [f32; 2],
    /// Not yet checked against a real capture.
    #[serde(default)]
    pub beta: bool,
    /// Width of a menu icon on the reference frame.
    pub icon_size: f32,
    pub regions: BTreeMap<String, Region>,
    #[serde(default)]
    pub screens: Vec<ScreenCheck>,
    /// A correction worked out from labels found on screen, for screens
    /// shaped differently from the reference.
    #[serde(skip)]
    pub fit: Option<Fit>,
    /// How the game sizes its menus on a screen shaped differently from the
    /// reference. Worked out from labels found on screen.
    #[serde(skip)]
    pub scale_by: ScaleBy,
}

/// What a game's menus grow and shrink with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaleBy {
    /// The screen's height: wider screens get more room at the sides.
    #[default]
    Height,
    /// The screen's width: taller screens get more room above and below.
    Width,
}

impl ScaleBy {
    pub fn other(self) -> Self {
        match self {
            ScaleBy::Height => ScaleBy::Width,
            ScaleBy::Width => ScaleBy::Height,
        }
    }
}

/// Where the game's own area sits across the frame, when it doesn't fill it
/// (black bars, a screen cut-out, a different shape): regions are placed
/// within this area instead of the whole frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub left: f32,
    pub width: f32,
    /// The area's top and height, when it doesn't fill the frame's height
    /// (bars above and below).
    pub vertical: Option<(f32, f32)>,
}

impl Fit {
    /// The whole frame across, `left` to `left + width`.
    pub fn across(left: f32, width: f32) -> Self {
        Fit {
            left,
            width,
            vertical: None,
        }
    }
}

/// A label found on screen: its text and where it is, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("the layout profile is not valid: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("the layout profile has no region named {0}")]
    Missing(String),
}

impl Profile {
    pub fn parse(text: &str) -> Result<Self, ProfileError> {
        let profile: Profile = toml::from_str(text)?;
        for check in &profile.screens {
            profile.region(&check.region)?;
        }
        Ok(profile)
    }

    /// The profile built from the phone recordings.
    pub fn phone() -> Self {
        Self::parse(include_str!("../profiles/phone.toml"))
            .expect("the built-in phone profile parses")
    }

    /// The 16:9 profile (Switch), built from published footage.
    pub fn sixteen_nine() -> Self {
        Self::parse(include_str!("../profiles/switch.toml"))
            .expect("the built-in 16:9 profile parses")
    }

    /// The built-in profile closest to a frame's shape.
    pub fn for_frame(width: u32, height: u32) -> Self {
        // Phones run from about 18:9 (2.0) up; the Switch is 16:9 (1.78).
        if width as f32 / height as f32 > 1.9 {
            Self::phone()
        } else {
            Self::sixteen_nine()
        }
    }

    /// Works out a correction from labels found on screen: each screen label
    /// the profile knows, found where it doesn't expect it, says how far the
    /// layout is off. `None` when no label is recognised.
    pub fn calibrate(&self, found: &[Found], width: u32, height: u32) -> Option<Fit> {
        let pairs = self.matched(found, width, height);
        // Team preview's countdown looks like a battle clock: when the clocks
        // make no sense together with the rest, go without them.
        self.fit_from(&pairs, width, height).or_else(|| {
            let labels: Vec<_> = pairs
                .iter()
                .filter(|(_, r)| !self.is_clock_region(r))
                .copied()
                .collect();
            (labels.len() < pairs.len())
                .then(|| self.fit_from(&labels, width, height))
                .flatten()
        })
    }

    /// The ways the game could be laid out on this frame, for the labels
    /// found to choose from: menus sized by height (with any bars at the
    /// sides fitted from the labels), sized by width, or sized by width and
    /// centred with bars above and below. With the scaling each uses.
    pub fn layouts(&self, found: &[Found], width: u32, height: u32) -> Vec<(ScaleBy, Option<Fit>)> {
        let (w, h) = (width as f32, height as f32);
        let mut by_height = self.clone();
        by_height.scale_by = ScaleBy::Height;
        by_height.fit = None;
        let across = by_height
            .calibrate(found, width, height)
            .filter(|f| !(f.left == 0. && f.width == w));
        let mut out = vec![(ScaleBy::Height, across), (ScaleBy::Width, None)];
        let game_height = self.reference[1] * w / self.reference[0];
        if game_height < h * 0.98 {
            out.push((
                ScaleBy::Width,
                Some(Fit {
                    left: 0.,
                    width: w,
                    vertical: Some(((h - game_height) / 2., game_height)),
                }),
            ));
        }
        out
    }

    fn is_clock_region(&self, region: &Region) -> bool {
        ["own_clock", "opp_clock"]
            .iter()
            .any(|name| self.regions.get(*name) == Some(region))
    }

    fn fit_from(&self, pairs: &[(&Found, &Region)], width: u32, height: u32) -> Option<Fit> {
        let scale = self.scale(width as f32, height as f32);
        let mut rights = Vec::new();
        let mut middles = Vec::new();
        let mut lefts = Vec::new();
        for &(f, region) in pairs {
            let fx = f.x + f.width / 2.;
            let [x, _, w, _] = region.rect;
            let (ax, _) = region.anchor.point(self.reference[0], self.reference[1]);
            // The label's centre, measured from its anchor on the reference.
            let from_anchor = (x + w / 2. - ax) * scale;
            match region.anchor {
                Anchor::TopRight | Anchor::BottomRight => rights.push(fx - from_anchor),
                Anchor::TopCenter | Anchor::Center | Anchor::BottomCenter => {
                    middles.push(fx - from_anchor)
                }
                Anchor::TopLeft | Anchor::BottomLeft => lefts.push(fx - from_anchor),
            }
        }
        let mean = |v: &[f32]| (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32);
        let (left, right, middle) = (mean(&lefts), mean(&rights), mean(&middles));
        let w = width as f32;
        // Measured edges first; a missing one mirrors the other about the
        // middle, or about the frame's centre when no middle was seen.
        let (left, right) = match (left, right, middle) {
            (Some(l), Some(r), _) => (l, r),
            (None, Some(r), Some(m)) => (2. * m - r, r),
            (Some(l), None, Some(m)) => (l, 2. * m - l),
            (None, Some(r), None) => (w - r, r),
            (Some(l), None, None) => (l, w - l),
            // Only the middle: the game is as wide as on the reference, at
            // this size, as far as the frame allows.
            (None, None, Some(m)) => {
                let half = (self.reference[0] * scale / 2.).min(m).min(w - m);
                (m - half, m + half)
            }
            (None, None, None) => return None,
        };
        // A wild answer means a misread label; keep the layout as it is.
        let span = right - left;
        // Within reading error of the whole frame: the layout already fits.
        if left.abs() <= w * 0.015 && (span - w).abs() <= w * 0.015 {
            return Some(Fit::across(0., w));
        }
        (span > w * 0.6 && span <= w * 1.05 && left > -w * 0.05).then_some(Fit::across(left, span))
    }

    /// How much bigger than on the reference things are drawn, on an area
    /// of this size.
    /// How much bigger than on the reference frame the game draws things on
    /// a frame this size, inside the fitted game area when there is one.
    pub fn game_scale(&self, width: u32, height: u32) -> f32 {
        match self.fit {
            Some(f) => self.scale(f.width, f.vertical.map_or(height as f32, |v| v.1)),
            None => self.scale(width as f32, height as f32),
        }
    }

    fn scale(&self, width: f32, height: f32) -> f32 {
        match self.scale_by {
            ScaleBy::Height => height / self.reference[1],
            ScaleBy::Width => width / self.reference[0],
        }
    }

    /// How far, on average, the known labels found on screen are from where
    /// this layout puts them, as a share of the frame's height, and how many
    /// were compared. `None` when no label is recognised.
    pub fn label_error(&self, found: &[Found], width: u32, height: u32) -> Option<(f32, usize)> {
        let pairs = self.matched(found, width, height);
        if pairs.is_empty() {
            return None;
        }
        let total: f32 = pairs
            .iter()
            .map(|(f, region)| {
                let r = self.rect(region, width, height);
                let (ex, ey) = (
                    r.x as f32 + r.width as f32 / 2.,
                    r.y as f32 + r.height as f32 / 2.,
                );
                let (fx, fy) = (f.x + f.width / 2., f.y + f.height / 2.);
                ((fx - ex).powi(2) + (fy - ey).powi(2)).sqrt()
            })
            .sum();
        Some((total / pairs.len() as f32 / height as f32, pairs.len()))
    }

    pub fn region_names(&self) -> Vec<&str> {
        self.regions.keys().map(String::as_str).collect()
    }

    pub fn region(&self, name: &str) -> Result<&Region, ProfileError> {
        self.regions
            .get(name)
            .ok_or_else(|| ProfileError::Missing(name.into()))
    }

    /// Each found label the profile knows, with the region it belongs to.
    fn matched<'a>(
        &'a self,
        found: &'a [Found],
        width: u32,
        height: u32,
    ) -> Vec<(&'a Found, &'a Region)> {
        let norm = |t: &str| -> String {
            t.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect()
        };
        // The battle clocks ("06:41") have a fixed pattern, on both sides.
        let is_clock = |t: &str| {
            let t = t.trim();
            t.len() == 5
                && t.as_bytes()[2] == b':'
                && t.chars().filter(|c| c.is_ascii_digit()).count() == 4
        };
        let label_of = |f: &Found, check: &ScreenCheck| {
            let (got, want) = (norm(&f.text), norm(&check.text));
            if check.prefix {
                got.starts_with(&want)
            } else {
                got == want
            }
        };
        // Team preview's countdown looks like a battle clock but isn't one.
        let preview = found.iter().any(|f| {
            self.screens
                .iter()
                .any(|c| c.screen == ScreenType::TeamPreview && label_of(f, c))
        });
        let mut out = Vec::new();
        for f in found {
            let fy = f.y + f.height / 2.;
            let clocks: Vec<&str> = if is_clock(&f.text) && !preview {
                vec!["own_clock", "opp_clock"]
            } else {
                Vec::new()
            };
            let nearest = self
                .screens
                .iter()
                .filter(|check| label_of(f, check))
                .map(|check| check.region.as_str())
                .chain(clocks)
                .filter_map(|name| self.region(name).ok())
                // A label can belong to more than one region ("Battle Info"
                // sits in two places): take the nearest by height.
                .min_by(|a, b| {
                    let r = |reg: &Region| {
                        let r = self.unfitted(reg, width, height);
                        (r.y as f32 + r.height as f32 / 2. - fy).abs()
                    };
                    r(a).total_cmp(&r(b))
                });
            if let Some(region) = nearest {
                out.push((f, region));
            }
        }
        out
    }

    /// Where a region falls on a frame of the given size, before any fit.
    fn unfitted(&self, region: &Region, width: u32, height: u32) -> PixelRect {
        let [ref_w, ref_h] = self.reference;
        let (ax, ay) = region.anchor.point(ref_w, ref_h);
        let (tx, ty) = region.anchor.point(width as f32, height as f32);
        let scale = self.scale(width as f32, height as f32);
        let [x, y, w, h] = region.rect;
        PixelRect {
            x: (tx + (x - ax) * scale).max(0.).round() as u32,
            y: (ty + (y - ay) * scale).max(0.).round() as u32,
            width: (w * scale).round() as u32,
            height: (h * scale).round() as u32,
        }
    }

    /// Where a region falls on a frame of the given size.
    pub fn rect(&self, region: &Region, width: u32, height: u32) -> PixelRect {
        let Some(f) = self.fit else {
            return self.unfitted(region, width, height);
        };
        let (top, area_height) = f.vertical.unwrap_or((0., height as f32));
        let mut r = self.unfitted(
            region,
            f.width.round().max(1.) as u32,
            area_height.round().max(1.) as u32,
        );
        r.x = ((r.x as f32 + f.left).max(0.) as u32).min(width.saturating_sub(1));
        r.y = ((r.y as f32 + top).max(0.) as u32).min(height.saturating_sub(1));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_phone_profile_loads() {
        let p = Profile::phone();
        assert_eq!(p.name, "phone");
        assert!(p.region("message").is_ok());
        assert!(p.region("nothing").is_err());
        assert_eq!(p.screens[0].screen, ScreenType::Results);
    }

    #[test]
    fn labels_tell_which_way_the_game_scales() {
        let (w, h) = (2400, 1080);
        // Labels drawn where a game that scales by `truth` puts them.
        let labels = |truth: ScaleBy| -> Vec<Found> {
            let mut p = Profile::phone();
            p.scale_by = truth;
            p.screens
                .iter()
                .filter(|c| !c.prefix)
                .map(|c| {
                    let r = p.rect(p.region(&c.region).unwrap(), w, h);
                    Found {
                        text: c.text.clone(),
                        x: r.x as f32,
                        y: r.y as f32,
                        width: r.width as f32,
                        height: r.height as f32,
                    }
                })
                .collect()
        };
        for truth in [ScaleBy::Height, ScaleBy::Width] {
            let found = labels(truth);
            let error = |by: ScaleBy| {
                let mut p = Profile::phone();
                p.scale_by = by;
                p.label_error(&found, w, h).unwrap().0
            };
            assert!(error(truth) < 0.01, "{truth:?}: {}", error(truth));
            assert!(
                error(truth.other()) > 0.02,
                "{truth:?}: {}",
                error(truth.other())
            );
        }
    }

    #[test]
    fn labels_find_bars_above_and_below() {
        let (w, h) = (2992, 1400);
        let mut truth = Profile::phone();
        truth.scale_by = ScaleBy::Width;
        truth.fit = Some(Fit {
            left: 0.,
            width: 2992.,
            vertical: Some((88., 1224.)),
        });
        let found: Vec<Found> = truth
            .screens
            .iter()
            .filter(|c| !c.prefix)
            .map(|c| {
                let r = truth.rect(truth.region(&c.region).unwrap(), w, h);
                Found {
                    text: c.text.clone(),
                    x: r.x as f32,
                    y: r.y as f32,
                    width: r.width as f32,
                    height: r.height as f32,
                }
            })
            .collect();
        let p = Profile::phone();
        let errors: Vec<f32> = p
            .layouts(&found, w, h)
            .into_iter()
            .map(|(by, fit)| {
                let mut q = p.clone();
                q.scale_by = by;
                q.fit = fit;
                q.label_error(&found, w, h).unwrap().0
            })
            .collect();
        assert_eq!(errors.len(), 3);
        assert!(
            errors[2] < 0.005 && errors[2] < errors[0] * 0.6,
            "{errors:?}"
        );
    }

    #[test]
    fn a_preview_countdown_is_not_taken_for_a_battle_clock() {
        let p = Profile::phone();
        // Team preview on a frame with 104 px bars each side: its title, and
        // the countdown, which reads like a battle clock.
        let found = vec![
            Found {
                text: "Select 3".into(),
                x: 1297.,
                y: 240.,
                width: 286.,
                height: 60.,
            },
            Found {
                text: "01:28".into(),
                x: 1500.,
                y: 120.,
                width: 120.,
                height: 50.,
            },
        ];
        let fit = p
            .calibrate(&found, 3200, 1224)
            .expect("a fit from the title");
        assert!((fit.left - 104.).abs() < 30., "{fit:?}");
        assert!((fit.width - 2992.).abs() < 60., "{fit:?}");
    }

    #[test]
    fn the_preview_countdown_does_not_spoil_the_layout_scores() {
        let p = Profile::phone();
        let label = |text: &str, x: f32, y: f32| Found {
            text: text.into(),
            x,
            y,
            width: 300.,
            height: 50.,
        };
        // Bars above and below: the title and the countdown, 88 px down.
        let found = [label("Select 3", 1193., 335.), label("00:58", 690., 112.)];
        let scores: Vec<f32> = p
            .layouts(&found, 2992, 1400)
            .into_iter()
            .map(|(by, fit)| {
                let mut q = p.clone();
                q.scale_by = by;
                q.fit = fit;
                q.label_error(&found, 2992, 1400).unwrap().0
            })
            .collect();
        assert!(scores.last().unwrap() < &0.01, "{scores:?}");
    }

    #[test]
    fn labels_found_elsewhere_correct_the_layout() {
        let p = Profile::phone();
        // The same game area with 160 px black bars on both sides.
        let (w, h) = (2992 + 320, 1224);
        let shifted = |region: &str| {
            let r = p.unfitted(p.region(region).unwrap(), 2992, h);
            (
                r.x as f32 + 160.,
                r.y as f32,
                r.width as f32,
                r.height as f32,
            )
        };
        let label = |region: &str, text: &str| {
            let (x, y, w, h) = shifted(region);
            Found {
                text: text.into(),
                x,
                y,
                width: w,
                height: h,
            }
        };
        let found = [
            label("battle_info", "Battle Info"),
            label("move_info", "Move Info"),
        ];
        let fit = p.calibrate(&found, w, h).expect("labels found");
        assert!(
            (fit.left - 160.).abs() < 3. && (fit.width - 2992.).abs() < 3.,
            "{fit:?}"
        );
        let mut fitted = p.clone();
        fitted.fit = Some(fit);
        // Left and right edges both land where the game put them.
        for region in ["own_hp_a", "opp_hp_right", "battle_info"] {
            let want = shifted(region).0;
            let got = fitted.rect(fitted.region(region).unwrap(), w, h).x as f32;
            assert!((got - want).abs() < 3., "{region}: {got} vs {want}");
        }
        assert_eq!(p.calibrate(&[], w, h), None);
        assert_eq!(
            Profile::for_frame(2160, 1080).name,
            "phone",
            "18:9 is a phone"
        );
    }

    #[test]
    fn the_frame_shape_picks_the_profile() {
        let wide = Profile::for_frame(2992, 1224);
        assert_eq!((wide.name.as_str(), wide.beta), ("phone", false));
        let tv = Profile::for_frame(1920, 1080);
        assert_eq!((tv.name.as_str(), tv.beta), ("16:9", true));
        assert_eq!(tv.region_names(), wide.region_names());
    }

    #[test]
    fn screen_checks_must_name_real_regions() {
        let text = "name = \"x\"\nversion = 1\nreference = [10, 10]\nicon_size = 1\n[regions]\n[[screens]]\nscreen = \"results\"\nregion = \"gone\"\ntext = \"a\"\n";
        assert!(matches!(Profile::parse(text), Err(ProfileError::Missing(r)) if r == "gone"));
    }

    #[test]
    fn reference_size_maps_one_to_one() {
        let p = Profile::phone();
        let r = p.rect(p.region("opp_hp_right").unwrap(), 2992, 1224);
        assert_eq!(
            r,
            PixelRect {
                x: 2668,
                y: 110,
                width: 155,
                height: 76
            }
        );
    }

    #[test]
    fn regions_follow_their_anchor_on_other_shapes() {
        let p = Profile::phone();
        // A 20:9 phone at half the height: the opponent box stays the same
        // distance from the right edge, in screen heights.
        let r = p.rect(p.region("opp_hp_right").unwrap(), 1360, 612);
        assert_eq!(r.x, 1360 - (2992 - 2668) / 2);
        assert_eq!(r.width, 78);
        let own = p.rect(p.region("own_hp_a").unwrap(), 1360, 612);
        assert_eq!((own.x, own.y), (179, 577));
    }
}
