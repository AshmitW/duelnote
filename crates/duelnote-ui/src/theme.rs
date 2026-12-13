//! Design tokens. Every colour, size, radius and font setting the UI uses comes
//! from here by name; screens and components never use raw values.

use gpui_kit::*;

/// The one typeface.
pub const FONT_FAMILY: &str = "Lexend";

const fn hex(value: u32) -> Rgba {
    Rgba {
        r: ((value >> 16) & 0xff) as f32 / 255.,
        g: ((value >> 8) & 0xff) as f32 / 255.,
        b: (value & 0xff) as f32 / 255.,
        a: 1.,
    }
}

const fn with_alpha(color: Rgba, a: f32) -> Rgba {
    Rgba { a, ..color }
}

const WHITE: Rgba = hex(0xffffff);

/// Colour tokens.
pub mod color {
    use super::*;

    pub const NIGHT: Rgba = hex(0x121624);
    pub const DEEP: Rgba = hex(0x171c2e);
    pub const VEIL: Rgba = with_alpha(WHITE, 0.045);
    pub const VEIL_2: Rgba = with_alpha(WHITE, 0.08);
    pub const HAIR: Rgba = with_alpha(WHITE, 0.08);
    pub const TRACK: Rgba = with_alpha(WHITE, 0.06);
    pub const TRAIL: Rgba = with_alpha(WHITE, 0.18);

    pub const TEXT: Rgba = hex(0xeef0f6);
    pub const SOFT: Rgba = hex(0xa4aac0);
    pub const MUTE: Rgba = hex(0x6e7590);

    pub const YOU: Rgba = hex(0x5fc2e8);
    pub const THEM: Rgba = hex(0xf0a35e);
    pub const KO: Rgba = hex(0xff7a9c);
    pub const CHECK: Rgba = hex(0xc3a8ff);

    pub const HP_OK: Rgba = hex(0x6bd69a);
    pub const HP_WARN: Rgba = hex(0xf0cb5a);
    pub const HP_LOW: Rgba = hex(0xf06d5b);

    pub const YOU_GLOW: Rgba = with_alpha(YOU, 0.22);
    /// The glow and ring under the pointer, in your colour.
    pub const HOVER_GLOW: Rgba = with_alpha(YOU, 0.45);
    pub const HOVER_RING: Rgba = with_alpha(YOU, 0.55);
    pub const HOVER_ON_TAB: Rgba = with_alpha(YOU, 0.14);
    /// Clickable surfaces: one step brighter on hover, a little darker pressed.
    pub const HOVER_ON_CLEAR: Rgba = with_alpha(WHITE, 0.06);
    pub const HOVER_ON_VEIL: Rgba = with_alpha(WHITE, 0.08);
    pub const HOVER_ON_RAISED: Rgba = with_alpha(WHITE, 0.13);
    pub const PRESSED: Rgba = with_alpha(WHITE, 0.03);
    pub const PRIMARY_HOVER: Rgba = hex(0xffffff);
    pub const PRIMARY_PRESSED: Rgba = hex(0xd3d7e2);

    /// Member chips on team cards.
    pub const YOU_TINT: Rgba = with_alpha(YOU, 0.16);
    pub const YOU_EDGE: Rgba = with_alpha(YOU, 0.45);
    pub const YOU_SOFT_EDGE: Rgba = with_alpha(YOU, 0.28);
    pub const THEM_TINT: Rgba = with_alpha(THEM, 0.16);
    pub const THEM_GLOW: Rgba = with_alpha(THEM, 0.20);
    pub const KO_GLOW: Rgba = with_alpha(KO, 0.22);
    pub const KO_WASH: Rgba = with_alpha(KO, 0.12);
    pub const KO_EDGE: Rgba = with_alpha(KO, 0.35);
    pub const CHECK_WASH: Rgba = with_alpha(CHECK, 0.14);
    pub const CHECK_EDGE: Rgba = with_alpha(CHECK, 0.38);
    pub const OK_WASH: Rgba = with_alpha(HP_OK, 0.15);
    pub const OK_EDGE: Rgba = with_alpha(HP_OK, 0.35);
    pub const LOW_WASH: Rgba = with_alpha(HP_LOW, 0.15);
    pub const LOW_STRONG_WASH: Rgba = with_alpha(HP_LOW, 0.22);
    /// The outline of a stop button.
    pub const LOW_EDGE: Rgba = with_alpha(HP_LOW, 0.35);
    pub const LOW_STRONG_EDGE: Rgba = with_alpha(HP_LOW, 0.48);
    pub const SCRIM: Rgba = with_alpha(NIGHT, 0.74);

    /// The six muted Direction I colours for custom user team tags.
    pub const TAG_SLATE: Rgba = hex(0x94a0b8);
    pub const TAG_SKY: Rgba = YOU;
    pub const TAG_MINT: Rgba = HP_OK;
    pub const TAG_AMBER: Rgba = THEM;
    pub const TAG_VIOLET: Rgba = CHECK;
    pub const TAG_ROSE: Rgba = KO;

    pub const TAG_COLORS: [(&str, &str); 6] = [
        ("slate", "Slate"),
        ("sky", "Sky"),
        ("mint", "Mint"),
        ("amber", "Amber"),
        ("violet", "Violet"),
        ("rose", "Rose"),
    ];

    /// `(text, wash, border)` for one of the six custom tag colours.
    pub fn tag_palette(key: &str) -> (Rgba, Rgba, Rgba) {
        let base = match key {
            "sky" => TAG_SKY,
            "mint" => TAG_MINT,
            "amber" => TAG_AMBER,
            "violet" => TAG_VIOLET,
            "rose" => TAG_ROSE,
            _ => TAG_SLATE,
        };
        (base, with_alpha(base, 0.14), with_alpha(base, 0.30))
    }

    /// Health bar colour for a fraction of maximum health.
    pub fn health(fraction: f32) -> Rgba {
        if fraction > 0.5 {
            HP_OK
        } else if fraction > 0.2 {
            HP_WARN
        } else {
            HP_LOW
        }
    }

    /// Duelnote's own colour for each type's chip dot.
    pub fn type_dot(type_name: &str) -> Rgba {
        match type_name.to_ascii_lowercase().as_str() {
            "normal" => hex(0xb9b4a6),
            "fire" => hex(0xf2884a),
            "water" => hex(0x5a9cf0),
            "grass" => hex(0x6cc26a),
            "electric" => hex(0xf2d04a),
            "ice" => hex(0x86d4e0),
            "fighting" => hex(0xd2584a),
            "poison" => hex(0xb464c8),
            "ground" => hex(0xd9a75a),
            "flying" => hex(0x93aef0),
            "psychic" => hex(0xf0709a),
            "bug" => hex(0xa6bc3a),
            "rock" => hex(0xb8a86a),
            "ghost" => hex(0x8a72c8),
            "dragon" => hex(0x7b6cf0),
            "dark" => hex(0x8a7a72),
            "steel" => hex(0x9db3c6),
            "fairy" => hex(0xee9ad8),
            _ => SOFT,
        }
    }
}

/// Corner radii, by the size of the thing they round.
pub mod radius {
    use super::*;

    pub const SIDE_CARD: Pixels = px(28.);
    pub const SIDE_CARD_COMPACT: Pixels = px(24.);
    pub const PANEL: Pixels = px(24.);
    pub const OPTION: Pixels = px(22.);
    pub const THREAT: Pixels = px(20.);
    pub const EVENT: Pixels = px(16.);
    pub const CROP: Pixels = px(14.);
    pub const BAR: Pixels = px(6.);
    pub const PILL: Pixels = px(999.);
}

/// Spacing steps on the 4 px grid.
pub mod space {
    use super::*;

    pub const S1: Pixels = px(4.);
    pub const S2: Pixels = px(6.);
    pub const S3: Pixels = px(8.);
    pub const S4: Pixels = px(10.);
    pub const S5: Pixels = px(12.);
    pub const S6: Pixels = px(14.);
    pub const S7: Pixels = px(16.);
    pub const S8: Pixels = px(18.);
    pub const S9: Pixels = px(20.);
    pub const S10: Pixels = px(24.);
    pub const S11: Pixels = px(28.);
    pub const S12: Pixels = px(32.);

    /// Width of the spine column in the standard layout.
    pub const SPINE_WIDTH: Pixels = px(300.);
}

/// Type scale.
/// Window widths where the arrangement changes (see layout.md).
pub mod layout {
    use gpui_kit::{Pixels, px};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Breakpoint {
        /// One column, opponent above you.
        Narrow,
        /// Two columns, the spine underneath.
        Compact,
        /// Three columns.
        Standard,
        /// Three columns with capped widths and extra margin.
        Wide,
    }

    impl Breakpoint {
        pub fn for_width(width: Pixels) -> Self {
            let w = width.as_f32();
            if w < 640. {
                Breakpoint::Narrow
            } else if w < 1024. {
                Breakpoint::Compact
            } else if w < 1600. {
                Breakpoint::Standard
            } else {
                Breakpoint::Wide
            }
        }
    }

    pub const SIDE_MAX: Pixels = px(560.);
    pub const SPINE_MAX: Pixels = px(380.);
    pub const EDGE: Pixels = px(40.);
    pub const EDGE_NARROW: Pixels = px(16.);

    #[cfg(test)]
    mod tests {
        use super::Breakpoint;
        use gpui_kit::px;

        #[test]
        fn breakpoints_match_the_layout_doc() {
            assert_eq!(Breakpoint::for_width(px(480.)), Breakpoint::Narrow);
            assert_eq!(Breakpoint::for_width(px(640.)), Breakpoint::Compact);
            assert_eq!(Breakpoint::for_width(px(1023.)), Breakpoint::Compact);
            assert_eq!(Breakpoint::for_width(px(1280.)), Breakpoint::Standard);
            assert_eq!(Breakpoint::for_width(px(1600.)), Breakpoint::Wide);
        }
    }
}

pub mod text {
    use super::*;

    pub const HEALTH: Pixels = px(42.);
    /// Setup step headings.
    pub const HERO: Pixels = px(34.);
    pub const HEALTH_COMPACT: Pixels = px(32.);
    pub const DIAL: Pixels = px(30.);
    pub const RANGE: Pixels = px(28.);
    pub const RANGE_SMALL: Pixels = px(24.);
    pub const NAME: Pixels = px(26.);
    pub const NAME_COMPACT: Pixels = px(19.);
    pub const TITLE: Pixels = px(16.);
    pub const LABEL: Pixels = px(14.);
    pub const BODY: Pixels = px(14.);
    pub const SECONDARY: Pixels = px(13.);
    pub const CAPTION: Pixels = px(12.);
    pub const PILL: Pixels = px(11.);

    pub const REGULAR: FontWeight = FontWeight(350.);
    pub const STRONG: FontWeight = FontWeight::SEMIBOLD;
}

/// Shadows and glows. Only the best option, the newest spine events, health
/// bars, spine dots and the picture behind an active member glow.
pub mod glow {
    use super::*;

    pub fn soft(color: Rgba, blur: f32) -> BoxShadow {
        BoxShadow::new(px(0.), px(0.), color.into()).blur_radius(px(blur))
    }

    pub fn lifted(color: Rgba) -> BoxShadow {
        BoxShadow::new(px(0.), px(10.), color.into())
            .blur_radius(px(40.))
            .spread_radius(px(-12.))
    }

    pub fn ring(color: Rgba, width: f32) -> BoxShadow {
        BoxShadow::new(px(0.), px(0.), color.into())
            .spread_radius(px(width))
            .inset()
    }
}

/// Configures gpui-component's global theme to match Duelnote's dark Direction I
/// palette (text inputs, carets, selection, popovers and hover scrollbars).
pub fn apply_scrollbars(cx: &mut App) {
    let theme = gpui_component::Theme::global_mut(cx);
    theme.font_family = FONT_FAMILY.into();
    theme.scrollbar_mode = gpui_component::scroll::ScrollbarMode::Hover;
    theme.colors.background = color::NIGHT.into();
    theme.colors.foreground = color::TEXT.into();
    theme.colors.muted = color::VEIL_2.into();
    theme.colors.muted_foreground = color::MUTE.into();
    theme.colors.caret = color::YOU.into();
    theme.colors.selection = with_alpha(color::YOU, 0.28).into();
    theme.colors.input = color::HAIR.into();
    theme.colors.border = color::HAIR.into();
    theme.colors.ring = color::YOU.into();
    theme.colors.accent = color::VEIL_2.into();
    theme.colors.accent_foreground = color::TEXT.into();
    theme.colors.popover = color::DEEP.into();
    theme.colors.popover_foreground = color::TEXT.into();
    theme.colors.primary = color::TEXT.into();
    theme.colors.primary_foreground = color::NIGHT.into();
    theme.colors.secondary = color::VEIL_2.into();
    theme.colors.secondary_foreground = color::TEXT.into();
    theme.colors.scrollbar = with_alpha(WHITE, 0.).into();
    theme.colors.scrollbar_thumb = color::TRAIL.into();
    theme.colors.scrollbar_thumb_hover = with_alpha(WHITE, 0.32).into();
}

pub fn load_fonts(cx: &mut App) {
    let lexend: &'static [u8] = include_bytes!("../../../assets/fonts/Lexend[wght].ttf");
    if let Err(err) = cx.text_system().add_fonts(vec![lexend.into()]) {
        log::warn!("could not load the Lexend typeface: {err}");
    }
}
