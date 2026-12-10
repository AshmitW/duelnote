//! Duelnote's interface. This is the only crate that uses GPUI; the rest of the
//! app reaches it through plain data types and channels.

pub mod assets;
pub mod components;
pub mod model;
pub mod motion;
pub mod screens;
pub mod theme;

use gpui_kit::*;

const APP_TITLE: &str = "Duelnote";

/// The window's root: whichever page is showing. Pages are kept, so switching
/// back to Live finds it as it was.
struct Root {
    live: AnyView,
    history: Entity<screens::history::HistoryView>,
    page: components::Page,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match self.page {
            components::Page::Live => self.live.clone(),
            components::Page::History => self.history.clone().into(),
        }
    }
}

/// Starts the UI event loop and opens the main window. Returns when the app quits.
pub fn run() {
    gpui_kit::application()
        .with_assets(assets::UiAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            theme::load_fonts(cx);

            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(APP_TITLE.into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(480.), px(360.))),
                app_id: Some("duelnote".into()),
                ..Default::default()
            };

            // DUELNOTE_DEMO=review or =history opens that demo instead of the live one.
            let demo = std::env::var("DUELNOTE_DEMO").unwrap_or_default();
            gpui_kit::open_window(options, cx, move |window, cx| {
                let live: AnyView = if demo == "review" {
                    cx.new(|_| screens::review::ReviewView).into()
                } else {
                    cx.new(|_| screens::live::LiveView::new()).into()
                };
                let history = cx.new(|cx| {
                    let mut view = screens::history::HistoryView::new(
                        screens::history::demo_entries(),
                        window,
                        cx,
                    );
                    if demo == "history" {
                        view.select(Some(5), cx);
                    }
                    view
                });
                let page = if demo == "history" {
                    components::Page::History
                } else {
                    components::Page::Live
                };
                let root = cx.new(|_| Root {
                    live,
                    history,
                    page,
                });
                let weak = root.downgrade();
                cx.set_global(components::Navigate(std::rc::Rc::new(
                    move |page, _, cx: &mut App| {
                        weak.update(cx, |root, cx| {
                            root.page = page;
                            cx.notify();
                        })
                        .ok();
                    },
                )));
                root
            })
            .detach_and_log_err(cx);
        });
}
