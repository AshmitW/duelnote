//! Duelnote's interface. This is the only crate that uses GPUI; the rest of the
//! app reaches it through plain data types and channels.

pub mod assets;
pub mod components;
pub mod model;
pub mod motion;
pub mod screens;
pub mod theme;

use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

const APP_TITLE: &str = "Duelnote";

/// A click handler from the root.
type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// The window's root: whichever page is showing. Pages are kept, so switching
/// back to Live finds it as it was.
struct Root {
    live: AnyView,
    history: Entity<screens::history::HistoryView>,
    review: Entity<screens::review::ReviewView>,
    teams: Entity<screens::teams::TeamsView>,
    settings: Entity<screens::settings::SettingsView>,
    setup: Entity<screens::setup::SetupView>,
    stats: Entity<screens::stats::StatsView>,
    practice: Entity<screens::practice::PracticeView>,
    /// Covers every page but setup while a required download is missing.
    gate: Entity<screens::downloads::DownloadGate>,
    blocked: bool,
    /// The store is from a newer Duelnote: covers everything, setup included.
    update: Option<Entity<screens::update::UpdateNeeded>>,
    page: components::Page,
    /// The page last drawn, and how many times the page has changed: a new
    /// page plays the page transition once.
    shown: Option<components::Page>,
    changes: u64,
    backend: Rc<dyn model::Backend>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(update) = &self.update {
            return components::backdrop().child(update.clone());
        }
        if self.blocked && self.page != components::Page::Setup {
            return components::backdrop().child(self.gate.clone());
        }
        if self.shown != Some(self.page) {
            if self.shown.is_some() {
                self.changes += 1;
            }
            self.backend.log(&format!("page: {:?}", self.page));
            self.shown = Some(self.page);
        }
        let view: AnyView = match self.page {
            components::Page::Live => self.live.clone(),
            components::Page::History => self.history.clone().into(),
            components::Page::Review => self.review.clone().into(),
            components::Page::Teams => self.teams.clone().into(),
            components::Page::Settings => self.settings.clone().into(),
            components::Page::Setup => self.setup.clone().into(),
            components::Page::Stats => self.stats.clone().into(),
            components::Page::Practice => self.practice.clone().into(),
        };
        // The new page fades in while rising 8 px (240 ms); with reduced
        // motion it only fades (150 ms). The first page shows at once.
        let level = motion::MotionLevel::Full.with_setting(cx);
        let length = level.scale(motion::duration::BASE);
        let rise = level.allows_movement();
        let page = gpui_kit::div().size_full().child(view);
        // The backdrop stays put behind the fading page, so the window's own
        // colour never shows through.
        let page = match (length, self.changes) {
            (Some(length), n) if n > 0 => page
                .with_animation(("page", n), motion::settle(length), move |el, t| {
                    let el = el.opacity(t);
                    if rise {
                        el.relative().top(gpui_kit::px(8. * (1. - t)))
                    } else {
                        el
                    }
                })
                .into_any_element(),
            _ => page.into_any_element(),
        };
        let status = cx
            .try_global::<components::ViewerStatus>()
            .cloned()
            .unwrap_or_default();
        components::backdrop()
            .child(page)
            .when(status.open, |el| el.child(viewer_overlay(status.look)))
    }
}

/// The viewer card under the top bar's button, over a clear layer that
/// closes it when clicked.
fn viewer_overlay(look: std::rc::Rc<components::ViewerLook>) -> impl IntoElement {
    gpui_kit::div()
        .id("viewer-overlay")
        .absolute()
        .inset_0()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            set_viewer_open(false, cx);
            window.refresh();
        })
        .child(
            gpui_kit::div()
                .absolute()
                .top(px(62.))
                .right(px(28.))
                .child(components::ViewerCard::new(look)),
        )
}

fn set_viewer_open(open: bool, cx: &mut App) {
    let mut status = cx
        .try_global::<components::ViewerStatus>()
        .cloned()
        .unwrap_or_default();
    // A card opened afresh doesn't carry the last attempt's error.
    if open && status.look.error.is_some() {
        let mut look = (*status.look).clone();
        look.error = None;
        status.look = std::rc::Rc::new(look);
    }
    status.open = open;
    cx.set_global(status);
}

/// The screen viewer's look from the backend's state.
pub fn viewer_look(state: &model::ViewerState) -> components::ViewerLook {
    use model::Link;
    let icon = match state.link {
        Link::None => assets::Icon::UsbOff,
        Link::Usb => assets::Icon::Usb,
        Link::Wireless => assets::Icon::Wifi,
        Link::Card => assets::Icon::Card,
        Link::Window => assets::Icon::Window,
        Link::Recording => assets::Icon::Recording,
    };
    let recording = state.link == Link::Recording;
    let main = if state.stoppable {
        match (state.stopped || state.finished, recording) {
            (true, true) => components::Main::Start("Read again".into()),
            (true, false) => components::Main::Start("Start watching".into()),
            (false, true) => components::Main::Stop("Stop reading".into()),
            (false, false) => components::Main::Stop("Stop watching".into()),
        }
    } else if state.can_view && state.connected {
        components::Main::OpenViewer
    } else {
        components::Main::None
    };
    let watching = if recording { "Reading" } else { "Watching" };
    components::ViewerLook {
        icon: Some(icon),
        connected: state.connected,
        state: if state.stopped {
            if recording {
                "Not reading"
            } else {
                "Not watching"
            }
            .into()
        } else if state.finished {
            "Finished".into()
        } else {
            watching.into()
        },
        progress: state.progress,
        main,
        name: state.name.clone(),
        detail: state.detail.clone(),
        pills: state
            .quality
            .map(|q| {
                vec![
                    model::Quality::size_label(q.size),
                    format!("{} fps", q.fps),
                    format!("{} Mbps", q.mbps),
                ]
            })
            .unwrap_or_default(),
        error: None,
    }
}

/// Starts the UI event loop and opens the main window. Returns when the app quits.
pub fn run(backend: Rc<dyn model::Backend>) {
    gpui_kit::application()
        .with_assets(assets::UiAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            theme::load_fonts(cx);
            theme::apply_scrollbars(cx);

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
                cx.set_global(components::Pictures::new(backend.clone()));
                let mut live_view: Option<Entity<screens::live::LiveView>> = None;
                let live: AnyView = if demo == "review" {
                    cx.new(|_| screens::review::ReviewView::demo_view()).into()
                } else {
                    let updates = if demo.is_empty() {
                        backend.watch()
                    } else {
                        None
                    };
                    let view = cx.new(|cx| {
                        // DUELNOTE_DEMO=live shows the sample battle.
                        let mut view = if demo == "live:waiting" {
                            screens::live::LiveView::demo_waiting()
                        } else if demo == "live:empty" {
                            screens::live::LiveView::demo_empty()
                        } else if demo == "live:doubles" {
                            screens::live::LiveView::demo_doubles()
                        } else if demo == "preview" {
                            screens::live::LiveView::demo_preview()
                        } else if demo == "live:search" {
                            screens::live::LiveView::demo_search()
                        } else if demo == "live:nickname" {
                            screens::live::LiveView::demo_nickname()
                        } else if demo == "live" {
                            screens::live::LiveView::demo()
                        } else {
                            screens::live::LiveView::new()
                        }
                        .backend(backend.clone());
                        if let Some(rx) = updates {
                            view.listen(rx, cx);
                        }
                        view
                    });
                    live_view = Some(view.clone());
                    view.into()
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
                // DUELNOTE_PAGE=teams opens the Teams page; teams:recent,
                // teams:new, teams:paste, teams:scan and teams:builder[:preset]
                // open directly into those views.
                let open_page = std::env::var("DUELNOTE_PAGE").unwrap_or_default();
                let teams = cx.new(|cx| {
                    let mut view = screens::teams::TeamsView::new(backend.clone(), window, cx);
                    if let Some(preset) = open_page.strip_prefix("teams:builder") {
                        let preset = preset.trim_start_matches(':');
                        view.demo_builder(preset, window, cx);
                    } else {
                        match open_page.as_str() {
                            "teams:recent" => view.show_recent(cx),
                            "teams:new" => view.new_team(window, cx),
                            "teams:paste" => view.paste_new(window, cx),
                            "teams:scan" => view.start_scan(cx),
                            _ => {}
                        }
                    }
                    view
                });
                let settings = cx.new(|_| screens::settings::SettingsView::new(backend.clone()));
                let stats = cx.new(|_| screens::stats::StatsView::new(backend.clone()));
                // DUELNOTE_DEMO=practice:<id> opens practice on a stored battle.
                let practice_of = demo
                    .strip_prefix("practice:")
                    .and_then(|id| id.parse().ok())
                    .map(|id| backend.practice(id).unwrap_or_default());
                let practice = cx.new(|cx| {
                    let mut view = screens::practice::PracticeView::default();
                    if let Some(data) = practice_of.clone() {
                        view.set_data(data, cx);
                    }
                    view
                });
                screens::settings::apply_motion(backend.settings().reduced_motion, cx);
                // DUELNOTE_PAGE=settings opens Settings; setup[:step] opens setup,
                // and setup:window its window list.
                let setup_step: Option<usize> = open_page.strip_prefix("setup").map(|rest| {
                    match rest.trim_start_matches(':') {
                        "download" => 2,
                        step => step.parse().unwrap_or(0),
                    }
                });
                let setup = cx.new(|cx| {
                    let mut view = screens::setup::SetupView::new(backend.clone(), window, cx);
                    if let Some(step) = setup_step {
                        view.show_step(step, cx);
                    }
                    if open_page == "setup:window" {
                        view.show_windows(cx);
                    }
                    if open_page == "setup:download" {
                        view.demo_downloads(cx);
                    }
                    view
                });
                // DUELNOTE_PAGE=gate shows the download-needed screen as in the
                // mockup, gate:offline with the download failed.
                let gate = cx.new(|cx| {
                    let mut view = screens::downloads::DownloadGate::new(backend.clone());
                    if let Some(rest) = open_page.strip_prefix("gate") {
                        view.demo(rest == ":offline", cx);
                    }
                    view
                });
                let blocked = open_page.starts_with("gate")
                    || (demo.is_empty()
                        && open_page.is_empty()
                        && !backend.settings().downloads_ready());
                if blocked {
                    backend.log("downloads: missing, showing the download-needed screen");
                    gate.update(cx, |g, cx| g.refresh(cx));
                }
                // DUELNOTE_PAGE=update shows the update-needed screen as in the mockup.
                let update = match (open_page == "update", backend.newer_data()) {
                    (true, _) => Some(cx.new(|_| screens::update::UpdateNeeded::demo())),
                    (false, Some(data)) => {
                        Some(cx.new(|_| screens::update::UpdateNeeded::new(data)))
                    }
                    (false, None) => None,
                };
                let first_run =
                    demo.is_empty() && open_page.is_empty() && !backend.settings().setup_done;
                let page = if open_page.starts_with("teams") {
                    components::Page::Teams
                } else if open_page == "settings" {
                    components::Page::Settings
                } else if open_page == "stats" {
                    components::Page::Stats
                } else if practice_of.is_some() {
                    components::Page::Practice
                } else if setup_step.is_some() || first_run {
                    components::Page::Setup
                } else {
                    page
                };
                let root = cx.new(|_| Root {
                    live,
                    history: history.clone(),
                    review: review.clone(),
                    teams: teams.clone(),
                    settings: settings.clone(),
                    setup: setup.clone(),
                    stats: stats.clone(),
                    practice: practice.clone(),
                    gate: gate.clone(),
                    blocked,
                    update,
                    page,
                    shown: None,
                    changes: 0,
                    backend: backend.clone(),
                });
                // The top bar's screen viewer: its state, kept fresh, and
                // what its buttons do.
                cx.set_global(components::ViewerStatus {
                    look: Rc::new(viewer_look(&backend.viewer_state())),
                    open: false,
                });
                {
                    let backend = backend.clone();
                    root.update(cx, |_, cx| {
                        cx.spawn(async move |_, cx| {
                            loop {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_secs(2))
                                    .await;
                                let mut look = viewer_look(&backend.viewer_state());
                                cx.update(|cx| {
                                    let mut status = cx
                                        .try_global::<components::ViewerStatus>()
                                        .cloned()
                                        .unwrap_or_default();
                                    look.error = status.look.error.clone();
                                    if *status.look != look {
                                        status.look = Rc::new(look);
                                        cx.set_global(status);
                                        cx.refresh_windows();
                                    }
                                });
                            }
                        })
                        .detach();
                    });
                }
                {
                    let backend = backend.clone();
                    let viewer_error = |error: Option<String>, cx: &mut App| {
                        let mut status = cx
                            .try_global::<components::ViewerStatus>()
                            .cloned()
                            .unwrap_or_default();
                        let mut look = (*status.look).clone();
                        // A failure keeps the card open to say why; success closes it.
                        status.open = error.is_some();
                        look.error = error;
                        status.look = Rc::new(look);
                        cx.set_global(status);
                    };
                    // Stops or starts the source, and shows the change at once
                    // rather than at the next refresh.
                    let watch_backend = backend.clone();
                    let watching = |on: bool| -> Callback {
                        let backend = watch_backend.clone();
                        Rc::new(move |window, cx| {
                            backend.set_watching(on);
                            let mut status = cx
                                .try_global::<components::ViewerStatus>()
                                .cloned()
                                .unwrap_or_default();
                            status.look = Rc::new(viewer_look(&backend.viewer_state()));
                            cx.set_global(status);
                            window.refresh();
                        })
                    };
                    cx.set_global(components::ViewerActions {
                        toggle: Rc::new(|window, cx| {
                            let open = cx
                                .try_global::<components::ViewerStatus>()
                                .is_some_and(|s| s.open);
                            set_viewer_open(!open, cx);
                            window.refresh();
                        }),
                        open_viewer: Rc::new(move |window, cx| {
                            let card = cx
                                .try_global::<components::ViewerStatus>()
                                .is_some_and(|s| s.look.icon == Some(assets::Icon::Card));
                            // A capture card gets Duelnote's own window; a phone, scrcpy.
                            if card {
                                viewer_error(None, cx);
                                screens::card_viewer::open(backend.clone(), cx);
                            } else {
                                viewer_error(backend.open_viewer().err(), cx);
                            }
                            window.refresh();
                        }),
                        open_settings: Rc::new(|window, cx| {
                            set_viewer_open(false, cx);
                            if let Some(nav) = cx.try_global::<components::Navigate>().cloned() {
                                (nav.0)(components::Page::Settings, window, cx);
                            }
                        }),
                        stop: watching(false),
                        start: watching(true),
                    });
                }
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
                    let weak = root.downgrade();
                    let live = live_view.as_ref().map(|l| l.downgrade());
                    let backend = backend.clone();
                    gate.update(cx, |g, _| {
                        g.on_done(move |cx| {
                            backend.log("downloads: complete, opening the app");
                            if let Some(l) = &live {
                                l.update(cx, |l, cx| l.refresh(cx)).ok();
                            }
                            weak.update(cx, |root, cx| {
                                root.blocked = false;
                                cx.notify();
                            })
                            .ok();
                        })
                    });
                }
                {
                    let show = show.clone();
                    let live = live_view.as_ref().map(|l| l.downgrade());
                    setup.update(cx, |s, _| {
                        s.on_done(move |_, cx| {
                            if let Some(l) = &live {
                                l.update(cx, |l, cx| l.refresh(cx)).ok();
                            }
                            show(components::Page::Live, cx)
                        })
                    });
                }
                if let Some(live) = &live_view {
                    let show = show.clone();
                    let backend = backend.clone();
                    let weak_review = review.downgrade();
                    live.update(cx, |l, _| {
                        l.on_review(move |id, _, cx| {
                            if let Some(data) = backend.review(id) {
                                weak_review.update(cx, |r, cx| r.set_data(data, cx)).ok();
                                show(components::Page::Review, cx);
                            }
                        })
                    });
                }
                if let Some(live) = &live_view {
                    let show = show.clone();
                    let teams = teams.downgrade();
                    live.update(cx, |l, _| {
                        l.on_paste_team(move |_window, cx| {
                            teams.update(cx, |t, cx| t.refresh(cx)).ok();
                            show(components::Page::Teams, cx);
                        })
                    });
                }
                {
                    let show = show.clone();
                    let backend = backend.clone();
                    let history = history.downgrade();
                    let teams = teams.downgrade();
                    let settings = settings.downgrade();
                    let stats = stats.downgrade();
                    let live = live_view.as_ref().map(|l| l.downgrade());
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
                        if page == components::Page::Stats {
                            stats.update(cx, |s, cx| s.refresh(cx)).ok();
                        }
                        if page == components::Page::Live
                            && let Some(l) = &live
                        {
                            l.update(cx, |l, cx| l.refresh(cx)).ok();
                        }
                        show(page, cx);
                    })));
                }
                {
                    let backend = backend.clone();
                    let show = show.clone();
                    let weak_practice = practice.downgrade();
                    history.update(cx, |h, _| {
                        h.on_practice(move |id, _, cx| {
                            let data = backend.practice(id).unwrap_or_default();
                            weak_practice.update(cx, |p, cx| p.set_data(data, cx)).ok();
                            show(components::Page::Practice, cx);
                        })
                    });
                }
                {
                    let backend = backend.clone();
                    history.update(cx, |h, _| h.on_log(move |line| backend.log(line)));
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
