use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::{Backing, Pressable};
use super::primitives::{Button, TextStyleExt, icon};
use crate::{
    assets::{Icon, MARK},
    theme::{color, radius, space, text},
};

/// Where the user is in a battle's life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Preview,
    Battle,
    Review,
}

impl Step {
    const ALL: [Step; 3] = [Step::Preview, Step::Battle, Step::Review];

    fn label(self) -> &'static str {
        match self {
            Step::Preview => "Preview",
            Step::Battle => "Battle",
            Step::Review => "Review",
        }
    }
}

/// Preview → Battle → Review, with the current step filled.
#[derive(IntoElement)]
pub struct JourneyPill {
    current: Step,
}

impl JourneyPill {
    pub fn new(current: Step) -> Self {
        Self { current }
    }
}

impl RenderOnce for JourneyPill {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut row = div()
            .flex()
            .items_center()
            .gap(space::S1)
            .p(px(5.))
            .rounded(radius::PILL)
            .bg(color::VEIL_2);
        for (i, step) in Step::ALL.into_iter().enumerate() {
            if i > 0 {
                row = row.child(div().w(px(18.)).h(px(1.)).bg(color::HAIR));
            }
            let on = step == self.current;
            let done = step < self.current;
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S3)
                    .px(space::S7)
                    .py(px(7.))
                    .rounded(radius::PILL)
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .when(done, |el| {
                        el.text_color(color::TEXT)
                            .child(div().size(px(6.)).rounded(radius::PILL).bg(color::YOU))
                    })
                    .when(on, |el| {
                        el.bg(color::TEXT)
                            .text_color(color::NIGHT)
                            .font_weight(text::STRONG)
                    })
                    .child(step.label()),
            );
        }
        row
    }
}

/// The app's top-level pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Live,
    History,
    /// A stored battle, opened from History.
    Review,
    Teams,
    Stats,
    /// Practising a stored battle, opened from History.
    Practice,
    Settings,
    /// First-run setup.
    Setup,
}

/// Switches the window to another page. Set once by the app's root.
#[derive(Clone)]
pub struct Navigate(pub NavigateFn);

pub type NavigateFn = std::rc::Rc<dyn Fn(Page, &mut Window, &mut App)>;

impl Global for Navigate {}

fn go(page: Page, window: &mut Window, cx: &mut App) {
    if let Some(nav) = cx.try_global::<Navigate>().cloned() {
        (nav.0)(page, window, cx);
    }
}

/// Live | History | Teams, with the current page filled.
fn page_pill(current: Page) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(space::S1)
        .p(px(5.))
        .rounded(radius::PILL)
        .bg(color::VEIL_2);
    for (page, label) in [
        (Page::Live, "Live"),
        (Page::History, "History"),
        (Page::Teams, "Teams"),
        (Page::Stats, "Stats"),
    ] {
        let on = page == current;
        row = row.child(
            div()
                .id(label)
                .px(space::S7)
                .py(px(7.))
                .rounded(radius::PILL)
                .map(|el| {
                    if on {
                        el.cursor_pointer()
                    } else {
                        el.pressable(Backing::Clear)
                    }
                })
                .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                .when(on, |el| {
                    el.bg(color::TEXT)
                        .text_color(color::NIGHT)
                        .font_weight(text::STRONG)
                })
                .on_click(move |_, window, cx| go(page, window, cx))
                .child(label),
        );
    }
    row
}

/// The floating top row: mark and name, the journey pill, match info and settings.
#[derive(IntoElement)]
pub struct AppBar {
    step: Step,
    info: AnyElement,
    narrow: bool,
    /// The page this is; without one, the page tabs light the page the step
    /// belongs to (Live while battling, History while reviewing).
    page: Option<Page>,
    /// A back button to this page, beside the logo.
    back: Option<Page>,
}

impl AppBar {
    pub fn new(step: Step, info: impl IntoElement) -> Self {
        Self {
            step,
            info: info.into_any_element(),
            back: None,
            narrow: false,
            page: None,
        }
    }

    /// A page outside a battle, such as History: the centre switches pages.
    pub fn page(mut self, page: Page) -> Self {
        self.page = Some(page);
        self
    }

    /// Narrow: the mark alone on the left, the journey pill on the right.
    pub fn narrow(mut self, narrow: bool) -> Self {
        self.narrow = narrow;
        self
    }
}

impl AppBar {
    /// Adds "← History" (or another page) beside the logo.
    pub fn back(mut self, page: Page) -> Self {
        self.back = Some(page);
        self
    }

    /// The page the tabs light up.
    fn tab(&self) -> Page {
        self.page.unwrap_or(match self.step {
            Step::Review => Page::History,
            _ => Page::Live,
        })
    }
}

impl RenderOnce for AppBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let tab = self.tab();
        if self.narrow {
            return div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .px(px(18.))
                .pt(space::S8)
                .child(img(MARK).size(px(26.)).rounded(px(7.)))
                .child(page_pill(tab))
                .into_any_element();
        }
        let brand = div()
            .flex()
            .items_center()
            .gap(space::S4)
            .type_style(px(15.), text::STRONG, color::TEXT)
            .child(img(MARK).size(px(26.)).rounded(px(7.)))
            .child("Duelnote");
        let corner = |el: Div| el.flex_1().flex().items_center().gap(space::S8);
        div()
            .flex()
            .items_center()
            .w_full()
            .px(px(28.))
            .pt(px(18.))
            .child(corner(div()).child(brand).when_some(self.back, |el, page| {
                let label = match page {
                    Page::History => "← History",
                    Page::Teams => "← Teams",
                    _ => "← Back",
                };
                el.child(
                    Button::new("back", label)
                        .compact()
                        .on_click(move |_, window, cx| go(page, window, cx)),
                )
            }))
            .child(page_pill(tab))
            .child(
                corner(div())
                    .justify_end()
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child(self.info)
                    .child(super::viewer::ViewerButton)
                    .child(
                        div()
                            .id("settings")
                            .size(px(34.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius::PILL)
                            .bg(if self.page == Some(Page::Settings) {
                                color::TEXT
                            } else {
                                color::VEIL_2
                            })
                            .map(|el| {
                                if self.page == Some(Page::Settings) {
                                    el.cursor_pointer()
                                } else {
                                    el.pressable(Backing::Raised)
                                }
                            })
                            .on_click(|_, window, cx| go(Page::Settings, window, cx))
                            .child(icon(
                                Icon::Settings,
                                px(16.),
                                if self.page == Some(Page::Settings) {
                                    color::NIGHT
                                } else {
                                    color::SOFT
                                },
                            )),
                    ),
            )
            .into_any_element()
    }
}

/// The night background with soft light from each side: blue behind you, amber behind them.
pub fn backdrop() -> Div {
    let light = |glow: Rgba| {
        div()
            .absolute()
            .w(px(360.))
            .h(px(240.))
            .rounded(radius::PILL)
            .shadow(vec![crate::theme::glow::soft(
                Rgba {
                    a: glow.a * 0.7,
                    ..glow
                },
                260.,
            )])
    };
    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .bg(color::NIGHT)
        .child(light(color::YOU_GLOW).left(px(-120.)).top(px(120.)))
        .child(light(color::THEM_GLOW).right(px(-120.)).top(px(-140.)))
}
