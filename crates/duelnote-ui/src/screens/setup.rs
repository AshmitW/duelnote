//! First-run setup: where you play, diagnostic logging (on by default), then
//! data and pictures (both required).

use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use gpui_component::scroll::ScrollableElement;

use crate::{
    assets::{Icon, MARK},
    components::*,
    model::{Backend, SettingAction, SourceKind, WindowChoice},
    screens::settings::pick_recording,
    theme::{color, radius, space, text},
};

/// A plain callback from the root.
type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

const STEPS: usize = 3;
const WIDE: Pixels = px(880.);

pub struct SetupView {
    backend: Rc<dyn Backend>,
    step: usize,
    source: SourceKind,
    found: (bool, String),
    /// Choosing which window to read (Windows and macOS).
    windows: Option<Vec<WindowChoice>>,
    window: Option<WindowChoice>,
    settings: crate::model::SettingsData,
    polling: Option<Task<()>>,
    /// The last step's downloads have been asked for.
    downloading: bool,
    on_done: Option<Callback>,
}

impl SetupView {
    pub fn new(backend: Rc<dyn Backend>, _window: &mut Window, _cx: &mut Context<Self>) -> Self {
        let settings = backend.settings();
        let source = settings.source;
        let found = backend.probe(source);
        Self {
            backend,
            step: 0,
            source,
            found,
            windows: None,
            window: None,
            settings,
            polling: None,
            downloading: false,
            on_done: None,
        }
    }

    /// Called when setup is finished.
    pub fn on_done(&mut self, f: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_done = Some(Rc::new(f));
    }

    /// Opens a given step, for screenshots.
    pub fn show_step(&mut self, step: usize, cx: &mut Context<Self>) {
        self.step = step.min(STEPS - 1);
        cx.notify();
    }

    fn choose(&mut self, kind: SourceKind, cx: &mut Context<Self>) {
        if kind == SourceKind::Recording {
            pick_recording(self.backend.clone(), cx, |this, path, cx| {
                this.backend.setting_action(SettingAction::Recording(path));
                this.source = SourceKind::Recording;
                this.found = this.backend.probe(SourceKind::Recording);
                cx.notify();
            });
            return;
        }
        let settings = self.backend.setting_action(SettingAction::Source(kind));
        self.settings = settings.clone();
        self.source = kind;
        self.found = self.backend.probe(kind);
        if kind == SourceKind::Window && settings.chooses_window {
            self.windows = Some(self.backend.windows());
        }
        cx.notify();
    }

    /// Starts the last step's downloads, for screenshots.
    pub fn demo_downloads(&mut self, cx: &mut Context<Self>) {
        self.step = STEPS - 1;
        self.start_downloads(cx);
    }

    /// Opens the window list, for screenshots.
    pub fn show_windows(&mut self, cx: &mut Context<Self>) {
        self.windows = Some(self.backend.windows());
        cx.notify();
    }

    fn choose_window(&mut self, w: WindowChoice, cx: &mut Context<Self>) {
        self.backend
            .setting_action(SettingAction::Window(w.clone()));
        self.window = Some(w);
        self.found = self.backend.probe(SourceKind::Window);
        cx.notify();
    }

    fn window_step(&self, windows: Vec<WindowChoice>, cx: &mut Context<Self>) -> Div {
        let choose = cx
            .listener(|this: &mut Self, w: &WindowChoice, _, cx| this.choose_window(w.clone(), cx));
        let refresh = cx.listener(|this: &mut Self, _: &(), _, cx| {
            this.windows = Some(this.backend.windows());
            cx.notify();
        });
        let back = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.windows = None;
            cx.notify();
        });
        let next = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.windows = None;
            this.next(cx);
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S10)
            .child(Self::heading(
                "Choose the window",
                "Pick the window that shows the game. Duelnote finds it again by its name next time.",
            ))
            .child(
                div()
                    .w(px(640.))
                    .flex()
                    .flex_col()
                    .gap(space::S5)
                    .child(
                        WindowList::new(windows, self.window.clone())
                            .on_choose(move |w, win, cx| choose(&w, win, cx))
                            .on_refresh(move |win, cx| refresh(&(), win, cx)),
                    )
                    .when(cfg!(target_os = "macos"), |el| el.child(screen_recording_note())),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S4)
                    .child(Button::new("window-back", "Back").on_click(back))
                    .when(self.window.is_some(), |el| {
                        el.child(
                            Button::new("window-continue", "Continue")
                                .primary()
                                .on_click(next),
                        )
                    }),
            )
    }

    /// Starts the adb download and follows it until it's done.
    fn get_adb(&mut self, cx: &mut Context<Self>) {
        self.settings = self.backend.setting_action(SettingAction::GetAdb);
        cx.notify();
        self.polling = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(800))
                    .await;
                let busy = this
                    .update(cx, |this, cx| {
                        this.settings = this.backend.settings();
                        if !this.settings.adb_busy {
                            this.found = this.backend.probe(this.source);
                        }
                        cx.notify();
                        this.settings.adb_busy
                    })
                    .unwrap_or(false);
                if !busy {
                    break;
                }
            }
        }));
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        self.step += 1;
        cx.notify();
    }

    /// Starts the downloads and stays on the step to show them.
    fn start_downloads(&mut self, cx: &mut Context<Self>) {
        let now = self.backend.settings();
        super::downloads::start(self.backend.as_ref(), &now);
        self.backend.setting_action(SettingAction::FinishSetup);
        self.settings = self.backend.settings();
        self.downloading = true;
        self.polling = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let busy = this
                    .update(cx, |this, cx| {
                        this.settings = this.backend.settings();
                        cx.notify();
                        this.settings.data_busy || this.settings.pictures_busy
                    })
                    .unwrap_or(false);
                if !busy {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.on_done.clone() {
            f(window, cx);
        }
    }

    fn downloads(&self, cx: &mut Context<Self>) -> Div {
        let d = &self.settings;
        let ready = d.downloads_ready();
        let go = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| this.finish(window, cx));
        let retry = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.start_downloads(cx));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S10)
            .child(Self::heading(
                if ready { "All set" } else { "Downloading" },
                if ready {
                    "Everything Duelnote needs is on this computer."
                } else {
                    "Duelnote needs both before it can watch a battle. This takes a minute or so."
                },
            ))
            .child(super::downloads::rows(d))
            .child(
                div()
                    .type_style(text::SECONDARY, text::REGULAR, color::MUTE)
                    .child(super::downloads::NOTHING_UPLOADED),
            )
            .map(|el| {
                if ready {
                    el.child(Button::new("setup-start", "Start").primary().on_click(go))
                } else if super::downloads::failed(d) {
                    el.child(
                        Button::new("setup-retry", "Try again")
                            .primary()
                            .on_click(retry),
                    )
                } else {
                    el
                }
            })
    }

    fn heading(title: &str, line: &str) -> Div {
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S4)
            .child(
                div()
                    .type_style(text::HERO, text::STRONG, color::TEXT)
                    .child(title.to_string()),
            )
            .child(
                div()
                    .type_style(text::BODY, text::REGULAR, color::SOFT)
                    .child(line.to_string()),
            )
    }

    fn where_you_play(&self, cx: &mut Context<Self>) -> Div {
        let card = |kind: SourceKind, id: &'static str, icon: Icon, title: &str, line: &str| {
            let pick = cx.listener(move |this: &mut Self, _: &(), _, cx| this.choose(kind, cx));
            ChoiceCard::new(id, title.to_string(), line.to_string())
                .icon(icon)
                .selected(self.source == kind)
                .on_click(move |w, cx| pick(&(), w, cx))
        };
        let next = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.next(cx));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S10)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(space::S10)
                    .child(img(MARK).size(px(64.)).rounded(px(16.)))
                    .child(Self::heading(
                        "Let's set up Duelnote",
                        "First, where are you playing? Duelnote only watches the screen; it never touches the game.",
                    )),
            )
            .child(
                div()
                    .w_full()
                    .max_w(WIDE)
                    .flex()
                    .gap(space::S7)
                    .child(card(
                        SourceKind::Phone,
                        "choose-phone",
                        Icon::Phone,
                        "Android phone",
                        "Over USB or wireless, next to your own cast.",
                    ))
                    .child(card(
                        SourceKind::Card,
                        "choose-card",
                        Icon::Card,
                        "Capture card",
                        "For Switch, opened like a camera.",
                    ))
                    .child(card(
                        SourceKind::Window,
                        "choose-window",
                        Icon::Window,
                        "A window",
                        "Anything showing the game, even a mirrored iPhone.",
                    ))
                    .child(card(
                        SourceKind::Recording,
                        "choose-recording",
                        Icon::Recording,
                        "A recording",
                        "Go over a battle you already played.",
                    )),
            )
            .when(self.source == SourceKind::Phone && self.settings.adb.is_none(), |el| {
                let get = cx.listener(|this: &mut Self, _: &(), _, cx| this.get_adb(cx));
                el.child(
                    div().w(px(680.)).child(
                        AdbCard::new(self.settings.adb_size.clone(), self.settings.adb_terms.clone())
                            .busy(self.settings.adb_busy)
                            .error(self.settings.adb_error.clone())
                            .on_get(move |w, cx| get(&(), w, cx)),
                    ),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(space::S4)
                    .when(!(self.source == SourceKind::Phone && self.settings.adb.is_none()), |el| {
                        el.child(status_tag(self.found.0, self.found.1.clone()))
                    })
                    .when(self.source == SourceKind::Phone, |el| {
                        el.child(
                            div()
                                .px(space::S4)
                                .py(px(4.))
                                .rounded(radius::PILL)
                                .bg(color::VEIL_2)
                                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                .child("Tip: turn on Do Not Disturb while you play"),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .child(Button::new("setup-continue", "Continue").primary().on_click(next)),
            )
    }

    fn diagnostic_logging(&self, cx: &mut Context<Self>) -> Div {
        let on = self.settings.diagnostic_log;
        let toggle = cx.listener(move |this: &mut Self, _: &(), _, cx| {
            this.settings = this
                .backend
                .setting_action(SettingAction::DiagnosticLog(!on));
            cx.notify();
        });
        let next = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.next(cx));
        let bullet = |text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(space::S3)
                .child(div().size(px(6.)).rounded(radius::PILL).bg(color::YOU))
                .child(
                    div()
                        .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                        .child(text),
                )
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S10)
            .child(Self::heading(
                "Diagnostic logging",
                "Helps troubleshoot screen reading if anything goes wrong. You can change this anytime in Settings.",
            ))
            .child(
                div()
                    .w(px(620.))
                    .p(space::S8)
                    .rounded(radius::PANEL)
                    .bg(color::VEIL)
                    .flex()
                    .flex_col()
                    .gap(space::S6)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(space::S6)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(space::S1)
                                    .child(
                                        div()
                                            .type_style(text::TITLE, text::STRONG, color::TEXT)
                                            .child("Keep local diagnostic logs"),
                                    )
                                    .child(
                                        div()
                                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                            .child("On by default. Records frame timings, screen states and species/move events."),
                                    ),
                            )
                            .child(
                                Switch::new("setup-diag-switch", on)
                                    .on_toggle(move |_, w, cx| toggle(&(), w, cx)),
                            ),
                    )
                    .child(
                        div()
                            .pt(space::S4)
                            .border_t_1()
                            .border_color(color::HAIR)
                            .flex()
                            .flex_col()
                            .gap(space::S2)
                            .child(bullet("Logs stay on this computer only — nothing is ever uploaded."))
                            .child(bullet("Never records trainer names, message text, nicknames or pasted teams."))
                            .child(bullet("Old log files are deleted automatically after 14 days.")),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .child(Button::new("setup-diag-continue", "Continue").primary().on_click(next)),
            )
    }

    fn get_data(&self, cx: &mut Context<Self>) -> Div {
        if self.downloading {
            return self.downloads(cx);
        }
        let both = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.start_downloads(cx));
        let left = super::downloads::left(&self.settings);
        let label = if left == 0 {
            "Continue".to_string()
        } else {
            format!("Download ({})", super::downloads::about(left))
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S12)
            .child(Self::heading(
                "Get data",
                "Two downloads, then Duelnote works offline.",
            ))
            .child(
                div()
                    .w_full()
                    .max_w(px(760.))
                    .h(px(220.))
                    .flex()
                    .gap(space::S7)
                    .child(
                        ChoiceCard::new(
                            "data-card",
                            "Sets and game data",
                            "Moves, items, sample sets and usage, from Duelnote's data source. Checked with its signature.",
                        )
                        .footer("About 4 MB", "Required"),
                    )
                    .child(
                        ChoiceCard::new(
                            "pictures-card",
                            "Species pictures",
                            "How Duelnote recognises each team at preview and every battler on the field. Saved on this computer only.",
                        )
                        .footer("About 7 MB", "Required"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .type_style(text::SECONDARY, text::REGULAR, color::MUTE)
                    .child(super::downloads::NOTHING_UPLOADED)
                    .child("Usage sources and evidence crops are on by default; change them in Settings."),
            )
            .child(
                Button::new("setup-download", label)
                    .primary()
                    .on_click(both),
            )
    }
}

impl Render for SetupView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (self.step, self.windows.clone()) {
            (0, Some(windows)) => self.window_step(windows, cx),
            (0, None) => self.where_you_play(cx),
            (1, _) => self.diagnostic_logging(cx),
            _ => self.get_data(cx),
        };
        backdrop()
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(color::TEXT)
            .text_size(text::BODY)
            .child(
                div()
                    .id("setup")
                    .absolute()
                    .inset_0()
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .px(space::S12)
                    .pt(px(72.))
                    .pb(space::S12)
                    .child(body)
                    .child(div().pt(space::S10).child(step_dots(STEPS, self.step))),
            )
    }
}
