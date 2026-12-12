//! First-run setup pieces: choice cards and the step dots.

use super::primitives::{Backing, Pressable};
use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{TextStyleExt, icon};
use crate::{
    assets::Icon,
    theme::{color, radius, space, text},
};

type Click = Rc<dyn Fn(&mut Window, &mut App)>;

/// A large card to choose: an icon, a title and a line, with an optional
/// footer (a size and a tag). Selected or recommended cards have your outline.
#[derive(IntoElement)]
pub struct ChoiceCard {
    id: ElementId,
    icon: Option<Icon>,
    title: SharedString,
    line: SharedString,
    footer: Option<(SharedString, SharedString)>,
    selected: bool,
    on_click: Option<Click>,
}

impl ChoiceCard {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        line: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: None,
            title: title.into(),
            line: line.into(),
            footer: None,
            selected: false,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A note on the left and a tag on the right, along the bottom.
    pub fn footer(mut self, note: impl Into<SharedString>, tag: impl Into<SharedString>) -> Self {
        self.footer = Some((note.into(), tag.into()));
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ChoiceCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let on = self.selected;
        let click = self.on_click.clone();
        div()
            .id(self.id)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(space::S3)
            .p(space::S9)
            .rounded(radius::PANEL)
            .bg(if on { color::YOU_TINT } else { color::VEIL })
            .border_1()
            .border_color(if on { color::YOU } else { color::VEIL })
            .when(click.is_some(), |el| {
                if on {
                    el.pressable_tint()
                } else {
                    el.pressable(Backing::Veil)
                }
            })
            .when_some(click, |el, f| el.on_click(move |_, w, cx| f(w, cx)))
            .when_some(self.icon, |el, i| {
                el.child(icon(i, px(24.), if on { color::YOU } else { color::SOFT }))
            })
            .child(
                div()
                    .mt(space::S3)
                    .type_style(text::TITLE, text::STRONG, color::TEXT)
                    .child(self.title),
            )
            .child(
                div()
                    .flex_1()
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child(self.line),
            )
            .when_some(self.footer, |el, (note, tag)| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                                .child(note),
                        )
                        .child(
                            div()
                                .px(space::S4)
                                .py(px(3.))
                                .rounded(radius::PILL)
                                .bg(if on { color::YOU } else { color::VEIL_2 })
                                .type_style(
                                    text::CAPTION,
                                    if on { text::STRONG } else { text::REGULAR },
                                    if on { color::NIGHT } else { color::SOFT },
                                )
                                .child(tag),
                        ),
                )
            })
    }
}

/// Where you are in setup: one long dot for the current step.
pub fn step_dots(count: usize, current: usize) -> Div {
    div().flex().gap(space::S2).children((0..count).map(|i| {
        div()
            .h(px(8.))
            .w(if i == current { px(26.) } else { px(8.) })
            .rounded(radius::PILL)
            .bg(if i == current {
                color::TEXT
            } else {
                color::VEIL_2
            })
    }))
}

/// Offers to download adb when Phone is the source and none was found.
#[derive(IntoElement)]
pub struct AdbCard {
    size: SharedString,
    terms: SharedString,
    busy: bool,
    error: Option<SharedString>,
    on_get: Option<Click>,
}

impl AdbCard {
    pub fn new(size: impl Into<SharedString>, terms: impl Into<SharedString>) -> Self {
        Self {
            size: size.into(),
            terms: terms.into(),
            busy: false,
            error: None,
            on_get: None,
        }
    }

    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Self {
        self.error = error.map(Into::into);
        self
    }

    pub fn on_get(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_get = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for AdbCard {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let get = self.on_get.clone();
        let terms = self.terms.clone();
        let button: AnyElement = if self.busy {
            div()
                .type_style(text::SECONDARY, text::STRONG, color::SOFT)
                .child("Downloading…")
                .into_any_element()
        } else {
            super::primitives::Button::new(
                "get-adb",
                format!("Get adb from Google ({})", self.size),
            )
            .primary()
            .compact()
            .when_some(get, |b, f| b.on_click(move |_, w, cx| f(w, cx)))
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(space::S2)
            .px(space::S9)
            .py(space::S7)
            .rounded(radius::OPTION)
            .bg(color::CHECK_WASH)
            .border_1()
            .border_color(color::CHECK_EDGE)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S9)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(space::S1)
                            .child(
                                div()
                                    .type_style(text::LABEL, text::STRONG, color::TEXT)
                                    .child("adb isn't on this computer yet"),
                            )
                            .child(
                                div()
                                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                    .child("Duelnote reads your phone through adb, from Google's platform-tools. It's downloaded from Google, checked, and kept in Duelnote's own folder."),
                            )
                            .child(
                                div()
                                    .id("adb-terms")
                                    .rounded(radius::EVENT)
                                    .pressable(Backing::Clear)
                                    .underline()
                                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                    .on_click(move |_, _, cx| cx.open_url(&terms))
                                    .child("Google's terms apply"),
                            ),
                    )
                    .child(button),
            )
            .when_some(self.error, |el, e| {
                el.child(
                    div()
                        .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                        .child(e),
                )
            })
            .child(
                div()
                    .type_style(text::PILL, text::REGULAR, color::MUTE)
                    .child("Already have it somewhere else? Duelnote also looks on your PATH and in the usual install folders."),
            )
    }
}

/// A side's card before anything is read: outlined and dim, saying what will
/// fill it in, with slots for the rest of the team.
pub fn waiting_card(role: &str, title: &str, line: &str, theirs: bool, slots: usize) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(space::S2)
        .px(space::S10)
        .py(space::S8)
        .rounded(radius::SIDE_CARD)
        .border_1()
        .border_color(color::VEIL_2)
        .when(theirs, |el| el.items_end())
        .child(
            div()
                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                .child(role.to_string()),
        )
        .child(
            div()
                .type_style(text::NAME_COMPACT, text::STRONG, color::MUTE)
                .child(title.to_string()),
        )
        .child(
            div()
                .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                .child(line.to_string()),
        )
        .child(
            div()
                .w_full()
                .mt(space::S4)
                .h(px(10.))
                .rounded(radius::PILL)
                .bg(color::TRACK),
        )
        .when(slots > 0, |el| {
            el.child(
                div()
                    .mt(space::S4)
                    .flex()
                    .gap(space::S2)
                    .children((0..slots).map(|i| {
                        div()
                            .px(space::S4)
                            .py(px(3.))
                            .rounded(radius::PILL)
                            .border_1()
                            .border_color(color::VEIL_2)
                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                            .child(format!("Slot {}", i + 2))
                    })),
            )
        })
}

/// One move slot: a move seen, or "Move n · Not seen yet".
pub fn move_slot(n: usize, name: Option<&str>) -> Div {
    let seen = name.is_some();
    div()
        .flex()
        .flex_col()
        .gap(space::S1)
        .px(space::S8)
        .py(space::S6)
        .rounded(radius::OPTION)
        .when(seen, |el| el.bg(color::VEIL))
        .when(!seen, |el| el.border_1().border_color(color::VEIL_2))
        .child(
            div()
                .type_style(
                    text::BODY,
                    text::STRONG,
                    if seen { color::TEXT } else { color::MUTE },
                )
                .child(name.map_or(format!("Move {n}"), str::to_string)),
        )
        .child(
            div()
                .type_style(
                    text::CAPTION,
                    text::REGULAR,
                    if seen { color::SOFT } else { color::MUTE },
                )
                .child(if seen {
                    "Seen this battle"
                } else {
                    "Not seen yet"
                }),
        )
}

/// How a download row's status reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadTone {
    Working,
    Ready,
    Failed,
}

/// One download: its name, what's happening, and a progress bar. `None` for
/// the fraction shows a busy bar with no known end.
#[derive(IntoElement)]
pub struct DownloadRow {
    title: SharedString,
    status: SharedString,
    tone: DownloadTone,
    fraction: Option<f32>,
}

impl DownloadRow {
    pub fn new(
        title: impl Into<SharedString>,
        status: impl Into<SharedString>,
        tone: DownloadTone,
        fraction: Option<f32>,
    ) -> Self {
        Self {
            title: title.into(),
            status: status.into(),
            tone,
            fraction,
        }
    }
}

impl RenderOnce for DownloadRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let tint = match self.tone {
            DownloadTone::Working => color::SOFT,
            DownloadTone::Ready => color::HP_OK,
            DownloadTone::Failed => color::HP_LOW,
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(space::S4)
            .px(space::S10)
            .py(space::S8)
            .rounded(radius::PANEL)
            .bg(color::VEIL)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(space::S7)
                    .child(
                        div()
                            .flex_none()
                            .type_style(text::TITLE, text::STRONG, color::TEXT)
                            .child(self.title),
                    )
                    .child(
                        div()
                            .type_style(text::CAPTION, text::REGULAR, tint)
                            .text_right()
                            .child(self.status),
                    ),
            )
            .child(super::primitives::progress_bar(self.fraction, color::YOU))
    }
}
