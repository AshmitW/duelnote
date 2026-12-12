//! Interface icons. A few Lucide icons (ISC licence, `assets/LICENSE-LUCIDE`)
//! are embedded here; everything else falls back to GPUI Kit's bundled set.

use std::borrow::Cow;

use gpui_kit::*;

/// The interface icons Duelnote draws itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Settings,
    Options,
    Threat,
    Known,
    History,
    Play,
    Previous,
    Next,
    Help,
    Expand,
    Collapse,
    Phone,
    Card,
    Window,
    Recording,
    Wifi,
    WifiOff,
    Usb,
}

impl Icon {
    pub fn path(self) -> &'static str {
        match self {
            Icon::Settings => "icons/duelnote/settings.svg",
            Icon::Options => "icons/duelnote/swords.svg",
            Icon::Threat => "icons/duelnote/shield-alert.svg",
            Icon::Known => "icons/duelnote/eye.svg",
            Icon::History => "icons/duelnote/history.svg",
            Icon::Play => "icons/duelnote/play.svg",
            Icon::Previous => "icons/duelnote/chevron-left.svg",
            Icon::Next => "icons/duelnote/chevron-right.svg",
            Icon::Help => "icons/duelnote/circle-help.svg",
            Icon::Expand => "icons/duelnote/chevron-down.svg",
            Icon::Collapse => "icons/duelnote/chevron-up.svg",
            Icon::Phone => "icons/duelnote/smartphone.svg",
            Icon::Card => "icons/duelnote/gamepad.svg",
            Icon::Window => "icons/duelnote/monitor.svg",
            Icon::Recording => "icons/duelnote/file-video.svg",
            Icon::Wifi => "icons/duelnote/wifi.svg",
            Icon::WifiOff => "icons/duelnote/wifi-off.svg",
            Icon::Usb => "icons/duelnote/usb.svg",
        }
    }
}

const EMBEDDED: &[(&str, &[u8])] = &[
    (
        "icons/duelnote/smartphone.svg",
        include_bytes!("../assets/icons/smartphone.svg"),
    ),
    (
        "icons/duelnote/gamepad.svg",
        include_bytes!("../assets/icons/gamepad.svg"),
    ),
    (
        "icons/duelnote/monitor.svg",
        include_bytes!("../assets/icons/monitor.svg"),
    ),
    (
        "icons/duelnote/file-video.svg",
        include_bytes!("../assets/icons/file-video.svg"),
    ),
    (
        "icons/duelnote/settings.svg",
        include_bytes!("../assets/icons/settings.svg"),
    ),
    (
        "icons/duelnote/swords.svg",
        include_bytes!("../assets/icons/swords.svg"),
    ),
    (
        "icons/duelnote/shield-alert.svg",
        include_bytes!("../assets/icons/shield-alert.svg"),
    ),
    (
        "icons/duelnote/eye.svg",
        include_bytes!("../assets/icons/eye.svg"),
    ),
    (
        "icons/duelnote/history.svg",
        include_bytes!("../assets/icons/history.svg"),
    ),
    (
        "icons/duelnote/play.svg",
        include_bytes!("../assets/icons/play.svg"),
    ),
    (
        "icons/duelnote/chevron-left.svg",
        include_bytes!("../assets/icons/chevron-left.svg"),
    ),
    (
        "icons/duelnote/chevron-right.svg",
        include_bytes!("../assets/icons/chevron-right.svg"),
    ),
    (
        "icons/duelnote/circle-help.svg",
        include_bytes!("../assets/icons/circle-help.svg"),
    ),
    (
        "icons/duelnote/chevron-down.svg",
        include_bytes!("../assets/icons/chevron-down.svg"),
    ),
    (
        "icons/duelnote/chevron-up.svg",
        include_bytes!("../assets/icons/chevron-up.svg"),
    ),
    (
        "icons/duelnote/wifi.svg",
        include_bytes!("../assets/icons/wifi.svg"),
    ),
    (
        "icons/duelnote/wifi-off.svg",
        include_bytes!("../assets/icons/wifi-off.svg"),
    ),
    (
        "icons/duelnote/usb.svg",
        include_bytes!("../assets/icons/usb.svg"),
    ),
    (
        "brand/duelnote.png",
        include_bytes!("../../../assets/icons/duelnote-128.png"),
    ),
];

/// The Duelnote mark, as an embedded asset path.
pub const MARK: &str = "brand/duelnote.png";

/// Duelnote's icons on top of GPUI Kit's.
pub struct UiAssets;

impl AssetSource for UiAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, data)) = EMBEDDED.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(data)));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut out: Vec<SharedString> = EMBEDDED
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect();
        out.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{AssetSource, Icon, UiAssets};

    #[test]
    fn every_icon_is_embedded() {
        for icon in [
            Icon::Settings,
            Icon::Options,
            Icon::Threat,
            Icon::Known,
            Icon::History,
            Icon::Play,
            Icon::Previous,
            Icon::Next,
            Icon::Help,
            Icon::Expand,
            Icon::Collapse,
            Icon::Phone,
            Icon::Card,
            Icon::Window,
            Icon::Recording,
            Icon::Wifi,
            Icon::WifiOff,
            Icon::Usb,
        ] {
            assert!(UiAssets.load(icon.path()).unwrap().is_some(), "{:?}", icon);
        }
    }
}
