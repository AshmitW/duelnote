//! Duelnote's interface. This is the only crate that uses GPUI; the rest of the
//! app reaches it through plain data types and channels.

use gpui_kit::*;

const APP_TITLE: &str = "Duelnote";

struct MainView;

impl Render for MainView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0x0e1116))
    }
}

/// Starts the UI event loop and opens the main window. Returns when the app quits.
pub fn run() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);

            let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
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

            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| MainView))
                .detach_and_log_err(cx);
        });
}
