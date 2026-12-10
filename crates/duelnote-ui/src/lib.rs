//! Duelnote's interface. This is the only crate that uses GPUI; the rest of the
//! app reaches it through plain data types and channels.

pub mod assets;
pub mod components;
pub mod model;
pub mod motion;
pub mod screens;
pub mod theme;

use std::rc::Rc;

use gpui_kit::*;

const APP_TITLE: &str = "Duelnote";

/// The window's root: whichever page is showing. Pages are kept, so switching
/// back to Live finds it as it was.
struct Root {
    live: AnyView,
    history: Entity<screens::history::HistoryView>,
    review: Entity<screens::review::ReviewView>,
    teams: Entity<screens::teams::TeamsView>,
    settings: Entity<screens::settings::SettingsView>,
    page: components::Page,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match self.page {
            components::Page::Live => self.live.clone(),
            components::Page::History => self.history.clone().into(),
            components::Page::Review => self.review.clone().into(),
            components::Page::Teams => self.teams.clone().into(),
            components::Page::Settings => self.settings.clone().into(),
        }
    }
}

/// Starts the UI event loop and opens the main window. Returns when the app quits.
pub fn run(backend: Rc<dyn model::Backend>) {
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

            // DUELNOTE_DEMO=review or =history opens that demo instead of the live
            // one; =review:<id>[:<turn>] opens a stored battle's review.
            let demo = std::env::var("DUELNOTE_DEMO").unwrap_or_default();
            gpui_kit::open_window(options, cx, move |window, cx| {
                let live: AnyView = if demo == "review" {
                    cx.new(|_| screens::review::ReviewView::demo_view()).into()
                } else {
                    let updates = if demo.is_empty() {
                        backend.watch()
                    } else {
                        None
                    };
                    cx.new(|cx| {
                        let mut view = screens::live::LiveView::new();
                        if let Some(rx) = updates {
                            view.listen(rx, cx);
                        }
                        view
                    })
                    .into()
                };
                let entries = if demo == "history" {
                    screens::history::demo_entries()
                } else {
                    backend.history()
                };
                let history = cx.new(|cx| {
                    let mut view = screens::history::HistoryView::new(entries, window, cx);
                    if demo == "history" {
                        view.select(Some(5), cx);
                    }
                    view
                });
                let mut target = demo.strip_prefix("review:").unwrap_or("").split(':');
                let stored = target
                    .next()
                    .and_then(|id| id.parse().ok())
                    .and_then(|id| backend.review(id));
                let at: usize = target.next().and_then(|t| t.parse().ok()).unwrap_or(0);
                // DUELNOTE_PAGE=history opens History on stored battles.
                let open_history = std::env::var("DUELNOTE_PAGE").is_ok_and(|p| p == "history");
                let page = if demo == "history" || open_history {
                    components::Page::History
                } else if stored.is_some() {
                    components::Page::Review
                } else {
                    components::Page::Live
                };
                let review = cx.new(|cx| {
                    let mut view = screens::review::ReviewView::demo_view();
                    if let Some(data) = stored {
                        view.set_data(data, cx);
                        view.show_turn(at, cx);
                    }
                    view
                });
                // DUELNOTE_PAGE=teams opens the Teams page; teams:recent and
                // teams:paste open its Recent view or a new paste.
                let open_page = std::env::var("DUELNOTE_PAGE").unwrap_or_default();
                let teams = cx.new(|cx| {
                    let mut view = screens::teams::TeamsView::new(backend.clone(), window, cx);
                    match open_page.as_str() {
                        "teams:recent" => view.show_recent(cx),
                        "teams:paste" => view.paste_new(window, cx),
                        _ => {}
                    }
                    view
                });
                let settings = cx.new(|_| screens::settings::SettingsView::new(backend.clone()));
                screens::settings::apply_motion(backend.settings().reduced_motion, cx);
                // DUELNOTE_PAGE=settings opens Settings.
                let page = if open_page.starts_with("teams") {
                    components::Page::Teams
                } else if open_page == "settings" {
                    components::Page::Settings
                } else {
                    page
                };
                let root = cx.new(|_| Root {
                    live,
                    history: history.clone(),
                    review: review.clone(),
                    teams: teams.clone(),
                    settings: settings.clone(),
                    page,
                });
                let weak = root.downgrade();
                let show = move |page, cx: &mut App| {
                    weak.update(cx, |root, cx| {
                        root.page = page;
                        cx.notify();
                    })
                    .ok();
                };
                let show = Rc::new(show);
                {
                    let show = show.clone();
                    let backend = backend.clone();
                    let history = history.downgrade();
                    let teams = teams.downgrade();
                    let settings = settings.downgrade();
                    cx.set_global(components::Navigate(Rc::new(move |page, _, cx| {
                        // Coming back to History picks up fixes made in review.
                        if page == components::Page::History {
                            let entries = backend.history();
                            history.update(cx, |h, cx| h.set_entries(entries, cx)).ok();
                        }
                        // And Teams picks up battles played since.
                        if page == components::Page::Teams {
                            teams.update(cx, |t, cx| t.refresh(cx)).ok();
                        }
                        if page == components::Page::Settings {
                            settings.update(cx, |s, cx| s.refresh(cx)).ok();
                        }
                        show(page, cx);
                    })));
                }
                {
                    let backend = backend.clone();
                    let weak_review = review.downgrade();
                    history.update(cx, |h, _| {
                        h.on_open(move |id, _, cx| {
                            if let Some(data) = backend.review(id) {
                                weak_review.update(cx, |r, cx| r.set_data(data, cx)).ok();
                                show(components::Page::Review, cx);
                            }
                        })
                    });
                }
                {
                    let weak_review = review.downgrade();
                    review.update(cx, |r, _| {
                        r.on_action(move |id, action, _, cx| {
                            if let Some(data) = backend.apply(id, action) {
                                weak_review.update(cx, |r, cx| r.set_data(data, cx)).ok();
                            }
                        })
                    });
                }
                root
            })
            .detach_and_log_err(cx);
        });
}
