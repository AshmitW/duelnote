//! The screen viewer: the top bar's button, the card it opens, and the
//! device card on the waiting screen.

use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{Backing, Button, Pressable, TextStyleExt, icon, progress_bar};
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
    /// The device is there right now, or the source is being read.
    pub connected: bool,
    /// "Watching", "Reading", "Not watching".
    pub state: String,
    pub name: Option<String>,
    /// "Wireless, 192.168.1.7", "USB", "2:31 of 10:05", "Stopped".
    pub detail: String,
    /// The viewer's quality: "1920 px", "30 fps", "8 Mbps".
    pub pills: Vec<String>,
    /// How far a recording has been read, 0 to 1.
    pub progress: Option<f32>,
    /// The card's main button.
    pub main: Main,
    /// What went wrong opening the viewer last.
    pub error: Option<String>,
}

/// The card's main button.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Main {
    #[default]
    None,
    OpenViewer,
    /// "Stop watching" or "Stop reading".
    Stop(String),
    /// "Start watching" or "Read again".
    Start(String),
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
    pub stop: Click,
    pub start: Click,
}

impl Global for ViewerActions {}

fn act(pick: fn(&ViewerActions) -> &Click, window: &mut Window, cx: &mut App) {
    if let Some(actions) = cx.try_global::<ViewerActions>().cloned() {
        (pick(&actions))(window, cx);
    }
}

fn status_dot(connected: bool) -> Div {
    div()
        .flex_none()
        .size(px(7.))
        .rounded(radius::PILL)
        .bg(if connected { color::HP_OK } else { color::MUTE })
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

/// The main button. On the card, opening and starting are the strong
/// action; on the waiting screen the card stays quiet. Stopping is always
/// the red stop style.
fn main_button(id: &str, main: &Main, strong: bool) -> Option<Button> {
    let name = |what: &str| SharedString::from(format!("{id}-{what}"));
    let b = match main {
        Main::None => return None,
        Main::OpenViewer => Button::new(name("open"), "Open screen viewer")
            .on_click(|_, window, cx| act(|a| &a.open_viewer, window, cx)),
        Main::Stop(label) => Button::new(name("stop"), label.clone())
            .stop()
            .on_click(|_, window, cx| act(|a| &a.stop, window, cx)),
        Main::Start(label) => Button::new(name("start"), label.clone())
            .on_click(|_, window, cx| act(|a| &a.start, window, cx)),
    };
    let b = match main {
        Main::OpenViewer | Main::Start(_) if strong => b.primary(),
        _ => b,
    };
    Some(b.compact())
}

/// The top bar's round button: the connection's icon and a status dot.
#[derive(IntoElement, Default)]
pub struct ViewerButton;

impl RenderOnce for ViewerButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let status = cx.try_global::<ViewerStatus>().cloned().unwrap_or_default();
        let look = status.look;
        let tint = if look.connected {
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
            .pressable(Backing::Raised)
            .on_click(|_, window, cx| act(|a| &a.toggle, window, cx))
            // A recording's progress round the button, so it can be followed
            // without opening the card.
            .when_some(look.progress.filter(|_| look.connected), |el, p| {
                el.child(super::dial::progress_ring(p, 2.5))
            })
            .child(icon(look.icon.unwrap_or(Icon::UsbOff), px(16.), tint))
            .child(dot(look.connected))
    }
}

/// The card the button opens: what's being watched, its state, the main
/// action and "Source settings".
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
                    .child(look.state.clone()),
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
                    .child(status_dot(look.connected))
                    .child(look.detail.clone()),
            )
            .when_some(look.progress, |el, p| {
                el.child(div().mt(space::S4).child(progress_bar(Some(p), color::YOU)))
            })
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
                    .children(main_button("viewer", &look.main, true))
                    .child(
                        Button::new("viewer-settings", "Source settings")
                            .compact()
                            .on_click(|_, window, cx| act(|a| &a.open_settings, window, cx)),
                    ),
            )
    }
}

/// The waiting screen's card: what's being watched, "Source settings", and
/// the same main action as the top bar's card.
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
                    .gap(px(2.))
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
                                .child(status_dot(look.connected))
                                .child(look.detail.clone()),
                        )
                    })
                    .when_some(look.progress, |el, p| {
                        el.child(div().mt(space::S2).child(progress_bar(Some(p), color::YOU)))
                    }),
            )
            .child(
                div()
                    .id("source-settings")
                    .flex_none()
                    .px(space::S3)
                    .py(px(4.))
                    .rounded(radius::PILL)
                    .pressable(Backing::Clear)
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .underline()
                    .on_click(|_, window, cx| act(|a| &a.open_settings, window, cx))
                    .child("Source settings"),
            )
            .children(main_button("device", &look.main, false))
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
