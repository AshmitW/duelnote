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
        if width as f32 / height as f32 > 2.0 {
            Self::phone()
        } else {
            Self::sixteen_nine()
        }
    }

    pub fn region_names(&self) -> Vec<&str> {
        self.regions.keys().map(String::as_str).collect()
    }

    pub fn region(&self, name: &str) -> Result<&Region, ProfileError> {
        self.regions
            .get(name)
            .ok_or_else(|| ProfileError::Missing(name.into()))
    }

    /// Where a region falls on a frame of the given size.
    pub fn rect(&self, region: &Region, width: u32, height: u32) -> PixelRect {
        let [ref_w, ref_h] = self.reference;
        let (ax, ay) = region.anchor.point(ref_w, ref_h);
        let (tx, ty) = region.anchor.point(width as f32, height as f32);
        let scale = height as f32 / ref_h;
        let [x, y, w, h] = region.rect;
        PixelRect {
            x: (tx + (x - ax) * scale).max(0.).round() as u32,
            y: (ty + (y - ay) * scale).max(0.).round() as u32,
            width: (w * scale).round() as u32,
            height: (h * scale).round() as u32,
        }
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
