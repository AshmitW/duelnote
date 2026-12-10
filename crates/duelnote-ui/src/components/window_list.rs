//! The list of open windows to read from, with the chosen one marked.

use super::primitives::{Backing, Pressable};
use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::TextStyleExt;
use crate::{
    model::WindowChoice,
    theme::{color, radius, space, text},
};

type Choose = Rc<dyn Fn(WindowChoice, &mut Window, &mut App)>;
type Refresh = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct WindowList {
    windows: Vec<WindowChoice>,
    chosen: Option<WindowChoice>,
    on_choose: Option<Choose>,
    on_refresh: Option<Refresh>,
}

impl WindowList {
    pub fn new(windows: Vec<WindowChoice>, chosen: Option<WindowChoice>) -> Self {
        Self {
            windows,
            chosen,
            on_choose: None,
            on_refresh: None,
        }
    }

    pub fn on_choose(mut self, f: impl Fn(WindowChoice, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Rc::new(f));
        self
    }

    pub fn on_refresh(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_refresh = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for WindowList {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let refresh = self.on_refresh.clone();
        let header = div()
            .flex()
            .items_baseline()
            .justify_between()
            .px(space::S2)
            .pb(space::S4)
            .child(
                div()
                    .type_style(text::LABEL, text::STRONG, color::TEXT)
                    .child("Open windows"),
            )
            .child(
                div()
                    .id("windows-refresh")
                    .px(space::S3)
                    .py(px(2.))
                    .rounded(radius::PILL)
                    .pressable(Backing::Clear)
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .when_some(refresh, |el, f| el.on_click(move |_, w, cx| f(w, cx)))
                    .child("Refresh"),
            );
        let mut list = div()
            .flex()
            .flex_col()
            .py(space::S2)
            .rounded(radius::PANEL)
            .bg(color::VEIL);
        if self.windows.is_empty() {
            list = list.child(
                div()
                    .px(space::S9)
                    .py(space::S7)
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child("No windows found. Open the window that shows the game, then Refresh."),
            );
        }
        for (i, w) in self.windows.into_iter().enumerate() {
            let on = self.chosen.as_ref() == Some(&w);
            let choose = self.on_choose.clone();
            let picked = w.clone();
            if i > 0 {
                list = list.child(div().h(px(1.)).bg(color::HAIR));
            }
            list = list.child(
                div()
                    .id(("window", i))
                    .flex()
                    .items_center()
                    .gap(space::S7)
                    .px(space::S9)
                    .py(space::S5)
                    .map(|el| {
                        if on {
                            el.pressable_tint()
                        } else {
                            el.pressable(Backing::Clear)
                        }
                    })
                    .when(on, |el| {
                        el.bg(color::YOU_TINT)
                            .border_l(px(3.))
                            .border_color(color::YOU)
                    })
                    .when_some(choose, move |el, f| {
                        el.on_click(move |_, win, cx| f(picked.clone(), win, cx))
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
                                    .child(w.title.clone()),
                            )
                            .child(
                                div()
                                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                    .child(w.app.clone()),
                            ),
                    )
                    .child(
                        div()
                            .type_style(
                                text::CAPTION,
                                if on { text::STRONG } else { text::REGULAR },
                                if on { color::YOU } else { color::MUTE },
                            )
                            .child(if on { "Chosen" } else { "Choose" }),
                    ),
            );
        }
        div().flex().flex_col().child(header).child(list)
    }
}

/// The macOS note about Screen Recording permission.
pub fn screen_recording_note() -> Div {
    div()
        .px(space::S8)
        .py(space::S5)
        .rounded(radius::THREAT)
        .bg(color::CHECK_WASH)
        .border_1()
        .border_color(color::CHECK_EDGE)
        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
        .child(
            "On a Mac, macOS asks to allow Screen Recording the first time. Allow Duelnote in System Settings → Privacy & Security → Screen Recording, then come back.",
        )
}
