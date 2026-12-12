//! The screen viewer: the top bar's button, the card it opens, and the
//! device card on the waiting screen.

use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{Backing, Button, Pressable, TextStyleExt, icon};
use crate::{
    assets::Icon,
    theme::{color, radius, space, text},
};

type Click = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the button, the card and the device card show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewerLook {
    /// How the source is connected: Wi-Fi, USB, gamepad, or the source's own icon.
    pub icon: Option<Icon>,
    /// The device is there right now.
    pub connected: bool,
    /// No viewer for this source: the button is dimmed.
    pub dimmed: bool,
    pub name: Option<String>,
    /// "Wireless, 192.168.1.7", "USB", "No phone connected".
    pub detail: String,
    /// The viewer's quality: "1920 px", "30 fps", "8 Mbps".
    pub pills: Vec<String>,
    /// Why there's no viewer, for window and recording sources.
    pub no_viewer: Option<String>,
    /// What went wrong opening the viewer last.
    pub error: Option<String>,
}

/// The look for the top bar, set by the app's root, and whether its card is open.
#[derive(Clone, Default)]
pub struct ViewerStatus {
    pub look: Rc<ViewerLook>,
    pub open: bool,
}

impl Global for ViewerStatus {}

/// What the viewer's buttons do. Set once by the app's root.
#[derive(Clone)]
pub struct ViewerActions {
    pub toggle: Click,
    pub open_viewer: Click,
    pub open_settings: Click,
}

impl Global for ViewerActions {}

fn act(pick: fn(&ViewerActions) -> &Click, window: &mut Window, cx: &mut App) {
    if let Some(actions) = cx.try_global::<ViewerActions>().cloned() {
        (pick(&actions))(window, cx);
    }
}

/// The 9 px status dot at a button's lower right.
fn dot(connected: bool) -> Div {
    div()
        .absolute()
        .right(px(1.))
        .bottom(px(1.))
        .size(px(9.))
        .rounded(radius::PILL)
        .bg(if connected { color::HP_OK } else { color::MUTE })
        .border_2()
        .border_color(color::NIGHT)
}

/// The top bar's round button: the connection's icon and a status dot.
#[derive(IntoElement, Default)]
pub struct ViewerButton;

impl RenderOnce for ViewerButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let status = cx.try_global::<ViewerStatus>().cloned().unwrap_or_default();
        let look = status.look;
        let tint = if look.connected && !look.dimmed {
            color::SOFT
        } else {
            color::MUTE
        };
        div()
            .id("screen-viewer")
            .relative()
            .size(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius::PILL)
            .bg(color::VEIL_2)
            .when(look.dimmed, |el| el.opacity(0.45))
            .pressable(Backing::Raised)
            .on_click(|_, window, cx| act(|a| &a.toggle, window, cx))
            .child(icon(look.icon.unwrap_or(Icon::UsbOff), px(16.), tint))
            .when(!look.dimmed, |el| el.child(dot(look.connected)))
    }
}

/// The card the button opens: the device, its connection and quality, and
/// what to do next.
#[derive(IntoElement)]
pub struct ViewerCard {
    look: Rc<ViewerLook>,
}

impl ViewerCard {
    pub fn new(look: Rc<ViewerLook>) -> Self {
        Self { look }
    }
}

impl RenderOnce for ViewerCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let look = self.look;
        let can_open = look.connected && look.no_viewer.is_none();
        div()
            .id("viewer-card")
            .w(px(300.))
            .flex()
            .flex_col()
            .gap(space::S1)
            .px(space::S8)
            .py(space::S7)
            .rounded(radius::OPTION)
            .bg(color::DEEP)
            .border_1()
            .border_color(color::HAIR)
            .shadow(vec![crate::theme::glow::lifted(color::NIGHT)])
            // Clicks inside stay inside; a click outside closes the card.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                    .child("Watching"),
            )
            .child(
                div()
                    .type_style(text::TITLE, text::STRONG, color::TEXT)
                    .child(look.name.clone().unwrap_or_else(|| "No device".into())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S2)
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .when(look.no_viewer.is_none(), |el| {
                        el.child(
                            div()
                                .size(px(7.))
                                .rounded(radius::PILL)
                                .bg(if look.connected {
                                    color::HP_OK
                                } else {
                                    color::MUTE
                                }),
                        )
                    })
                    .child(look.detail.clone()),
            )
            .when(!look.pills.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .gap(space::S2)
                        .mt(space::S4)
                        .children(look.pills.iter().map(|p| {
                            div()
                                .px(space::S4)
                                .py(px(4.))
                                .rounded(radius::PILL)
                                .bg(color::VEIL_2)
                                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                .child(p.clone())
                        })),
                )
            })
            .when_some(look.no_viewer.clone(), |el, why| {
                el.child(
                    div()
                        .mt(space::S4)
                        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                        .child(format!("No screen viewer: {why}.")),
                )
            })
            .when_some(look.error.clone(), |el, e| {
                el.child(
                    div()
                        .mt(space::S4)
                        .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                        .child(e),
                )
            })
            .child(
                div()
                    .mt(space::S6)
                    .flex()
                    .flex_col()
                    .gap(space::S3)
                    .when(can_open, |el| {
                        el.child(
                            Button::new("viewer-open", "Open screen viewer")
                                .primary()
                                .compact()
                                .on_click(|_, window, cx| act(|a| &a.open_viewer, window, cx)),
                        )
                    })
                    .child(
                        Button::new("viewer-settings", "Open settings")
                            .compact()
                            .on_click(|_, window, cx| act(|a| &a.open_settings, window, cx)),
                    ),
            )
    }
}

/// The waiting screen's card: the device being watched, Change, and the
/// viewer when the source has one.
#[derive(IntoElement)]
pub struct DeviceCard {
    source_icon: Icon,
    look: Rc<ViewerLook>,
}

impl DeviceCard {
    pub fn new(source_icon: Icon, look: Rc<ViewerLook>) -> Self {
        Self { source_icon, look }
    }
}

impl RenderOnce for DeviceCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let look = self.look;
        let can_open = look.connected && look.no_viewer.is_none();
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(space::S6)
            .px(space::S8)
            .py(space::S6)
            .rounded(radius::OPTION)
            .bg(color::VEIL)
            .child(
                div()
                    .size(px(38.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .bg(color::VEIL_2)
                    .child(icon(self.source_icon, px(18.), color::YOU)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .type_style(text::BODY, text::STRONG, color::TEXT)
                            .truncate()
                            .child(look.name.clone().unwrap_or_else(|| look.detail.clone())),
                    )
                    .when(look.name.is_some(), |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(space::S2)
                                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                .child(div().size(px(7.)).rounded(radius::PILL).bg(
                                    if look.connected {
                                        color::HP_OK
                                    } else {
                                        color::MUTE
                                    },
                                ))
                                .child(look.detail.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .id("device-change")
                    .px(space::S3)
                    .py(px(4.))
                    .rounded(radius::PILL)
                    .pressable(Backing::Clear)
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .underline()
                    .on_click(|_, window, cx| act(|a| &a.open_settings, window, cx))
                    .child("Change"),
            )
            .when(can_open, |el| {
                el.child(
                    Button::new("device-open-viewer", "Open screen viewer")
                        .compact()
                        .on_click(|_, window, cx| act(|a| &a.open_viewer, window, cx)),
                )
            })
    }
}

/// One device in Settings' list.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceItem {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub chosen: bool,
}

type Choose = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// The devices the source can see, inside the Watching panel, as an
/// accordion: closed, one row with the watched device and how many were
/// found; open, every device below it, the watched one tinted with a `you`
/// edge and the rest to choose.
#[derive(IntoElement)]
pub struct DeviceList {
    empty: SharedString,
    items: Vec<DeviceItem>,
    open: bool,
    on_toggle: Option<Click>,
    on_choose: Option<Choose>,
}

impl DeviceList {
    pub fn new(empty: impl Into<SharedString>, items: Vec<DeviceItem>, open: bool) -> Self {
        Self {
            empty: empty.into(),
            items,
            open,
            on_toggle: None,
            on_choose: None,
        }
    }

    pub fn on_toggle(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }

    pub fn on_choose(mut self, f: impl Fn(String, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for DeviceList {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let watched = self.items.iter().find(|d| d.chosen);
        let line = match watched {
            Some(d) => div()
                .flex()
                .items_center()
                .gap(space::S2)
                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                .child(div().size(px(7.)).rounded(radius::PILL).bg(color::HP_OK))
                .child(format!("{} · {}", d.name, d.detail)),
            None => div()
                .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                .child(self.empty.clone()),
        };
        let count = match self.items.len() {
            0 => "None found".to_string(),
            n => format!("{n} found"),
        };
        let toggle = self.on_toggle.clone();
        let header = div()
            .id("device-accordion")
            .flex()
            .items_center()
            .gap(space::S4)
            .mx(-space::S5)
            .px(space::S5)
            .py(space::S5)
            .rounded(px(14.))
            .pressable(Backing::Clear)
            .when_some(toggle, |el, f| el.on_click(move |_, w, cx| f(w, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .type_style(text::BODY, text::REGULAR, color::TEXT)
                            .child("Device"),
                    )
                    .child(line),
            )
            .child(
                div()
                    .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                    .child(count),
            )
            .child(icon(
                if self.open {
                    Icon::Collapse
                } else {
                    Icon::Expand
                },
                px(15.),
                color::SOFT,
            ));
        let mut list = div().flex().flex_col().gap(space::S1).child(header);
        if !self.open {
            return list;
        }
        list = list.pb(space::S5);
        for (i, item) in self.items.into_iter().enumerate() {
            let choose = self.on_choose.clone();
            let id = item.id.clone();
            list = list.child(
                div()
                    .id(("device", i))
                    .flex()
                    .items_center()
                    .gap(space::S7)
                    .mx(-space::S5)
                    .px(space::S5)
                    .py(space::S4)
                    .rounded(px(14.))
                    .map(|el| {
                        if item.chosen {
                            el.pressable_tint()
                                .bg(color::YOU_TINT)
                                .border_l(px(3.))
                                .border_color(color::YOU)
                        } else {
                            el.pressable(Backing::Clear)
                        }
                    })
                    .when_some(choose.filter(|_| !item.chosen), move |el, f| {
                        el.on_click(move |_, w, cx| f(id.clone(), w, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .type_style(text::BODY, text::STRONG, color::TEXT)
                                    .truncate()
                                    .child(item.name),
                            )
                            .child(
                                div()
                                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                    .child(item.detail),
                            ),
                    )
                    .child(
                        div()
                            .type_style(
                                text::CAPTION,
                                if item.chosen {
                                    text::STRONG
                                } else {
                                    text::REGULAR
                                },
                                if item.chosen { color::YOU } else { color::MUTE },
                            )
                            .child(if item.chosen { "Watching" } else { "Choose" }),
                    ),
            );
        }
        list
    }
}
