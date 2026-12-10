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

/// The window's root: whichever screen is showing.
struct Root(AnyView);

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.clone()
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

            // DUELNOTE_DEMO=review opens the review demo instead of the live one.
            let review = std::env::var("DUELNOTE_DEMO").is_ok_and(|v| v == "review");
            gpui_kit::open_window(options, cx, move |_, cx| {
                let screen: AnyView = if review {
                    cx.new(|_| screens::review::ReviewView).into()
                } else {
                    cx.new(|_| screens::live::LiveView::new()).into()
                };
                cx.new(|_| Root(screen))
            })
            .detach_and_log_err(cx);
        });
}
