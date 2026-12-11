//! First-run setup: where you play, a team (optional), then data and pictures.

use std::rc::Rc;

use gpui_kit::{
    component::input::{InputEvent, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};

use gpui_component::scroll::ScrollableElement;

use crate::{
    assets::{Icon, MARK},
    components::*,
    model::{Backend, PasteCheck, SettingAction, SourceKind, TeamAction, WindowChoice},
    screens::settings::pick_recording,
    theme::{color, radius, space, text},
};

/// A plain callback from the root.
type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

const STEPS: usize = 3;
const WIDE: Pixels = px(880.);
/// Each column of the team step.
const HALF: Pixels = px(436.);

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
    /// The downloads asked for at the last step: whether pictures were too.
    downloading: Option<bool>,
    paste: Entity<TextareaState>,
    check: Option<PasteCheck>,
    error: Option<String>,
    on_done: Option<Callback>,
    _subscription: Subscription,
}

impl SetupView {
    pub fn new(backend: Rc<dyn Backend>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let paste = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("Paste from Showdown or the team builder")
        });
        let _subscription = cx.subscribe(&paste, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                this.check = (!text.trim().is_empty()).then(|| this.backend.check_paste(&text));
                this.error = None;
                cx.notify();
            }
        });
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
            downloading: None,
            paste,
            check: None,
            error: None,
            on_done: None,
            _subscription,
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
        self.start_downloads(true, cx);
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
    fn start_downloads(&mut self, pictures: bool, cx: &mut Context<Self>) {
        self.backend.setting_action(SettingAction::CheckData);
        if pictures {
            self.backend.setting_action(SettingAction::DownloadPictures);
        }
        self.backend.setting_action(SettingAction::FinishSetup);
        self.settings = self.backend.settings();
        self.downloading = Some(pictures);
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

    /// One download's row: name, what's happening, and its bar.
    fn download_row(title: &str, line: String, fraction: Option<f32>, ok: bool) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(space::S3)
            .px(space::S9)
            .py(space::S7)
            .rounded(radius::PANEL)
            .bg(color::VEIL)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::TITLE, text::STRONG, color::TEXT)
                            .child(title.to_string()),
                    )
                    .child(
                        div()
                            .type_style(
                                text::CAPTION,
                                text::REGULAR,
                                if ok { color::SOFT } else { color::HP_LOW },
                            )
                            .child(line),
                    ),
            )
            .child(progress_bar(fraction, color::YOU))
    }

    fn downloads(&self, pictures: bool, cx: &mut Context<Self>) -> Div {
        let d = &self.settings;
        let data = match (&d.data_error, d.data_busy, d.data_ready) {
            (Some(e), false, _) => (e.clone(), Some(0.), false),
            (_, true, _) => ("Downloading and checking".to_string(), None, true),
            (_, false, true) => ("Ready".to_string(), Some(1.), true),
            (_, false, false) => ("Waiting".to_string(), Some(0.), true),
        };
        let pics = match (&d.pictures_error, d.pictures_progress, d.pictures_complete) {
            (Some(e), None, _) => (e.clone(), Some(0.), false),
            (_, Some((done, total)), _) if total > 0 => (
                format!("{done} of {total}"),
                Some(done as f32 / total as f32),
                true,
            ),
            (_, Some(_), _) => ("Starting".to_string(), None, true),
            (_, None, true) => ("Ready".to_string(), Some(1.), true),
            (_, None, false) => ("Waiting".to_string(), Some(0.), true),
        };
        let done = !d.data_busy && !(pictures && d.pictures_busy);
        let go = cx.listener(|this: &mut Self, _: &ClickEvent, window, cx| this.finish(window, cx));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S10)
            .child(Self::heading(
                if done { "All set" } else { "Downloading" },
                if done {
                    "Everything Duelnote needs is on this computer."
                } else {
                    "You can wait here, or carry on: readings and the calc are best once this finishes."
                },
            ))
            .child(
                div()
                    .w(px(640.))
                    .flex()
                    .flex_col()
                    .gap(space::S5)
                    .child(Self::download_row("Sets and game data", data.0, data.1, data.2))
                    .when(pictures, |el| {
                        el.child(Self::download_row("Species pictures", pics.0, pics.1, pics.2))
                    }),
            )
            .child(if done {
                Button::new("setup-start", "Start").primary().on_click(go)
            } else {
                Button::new("setup-continue-downloading", "Continue while it downloads").on_click(go)
            })
    }

    fn save_team(&mut self, cx: &mut Context<Self>) {
        let paste = self.paste.read(cx).value().to_string();
        match self.backend.team_action(TeamAction::Create {
            name: String::new(),
            doubles: false,
            paste,
        }) {
            Ok(_) => self.next(cx),
            Err(e) => {
                self.error = Some(e);
                cx.notify();
            }
        }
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

    fn add_team(&self, cx: &mut Context<Self>) -> Div {
        let skip = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.next(cx));
        let save = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.save_team(cx));
        let read_back: Div = match &self.check {
            Some(Ok(members)) => div()
                .flex()
                .flex_col()
                .gap(space::S3)
                .children(members.iter().map(|m| {
                    div()
                        .px(space::S7)
                        .py(space::S5)
                        .rounded(radius::THREAT)
                        .bg(color::VEIL)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .type_style(text::LABEL, text::STRONG, color::TEXT)
                                .child(m.title.clone()),
                        )
                        .child(
                            div()
                                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                .truncate()
                                .child(m.line.clone()),
                        )
                }))
                .child(
                    div()
                        .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                        .child(format!(
                            "{} read. You can save more teams, and pick between them, on the Teams page.",
                            members.len()
                        )),
                ),
            Some(Err(e)) => div()
                .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                .child(e.clone()),
            None => div()
                .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                .child("You can save more teams, and pick between them, on the Teams page."),
        };
        let can_save = matches!(self.check, Some(Ok(_)));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S12)
            .child(Self::heading(
                "Add a team",
                "Optional. Paste one from Showdown or the team builder.",
            ))
            .child(
                div()
                    .w_full()
                    .max_w(WIDE)
                    .flex()
                    .gap(space::S7)
                    .child(
                        div()
                            .w(HALF)
                            .flex_none()
                            .px(space::S9)
                            .py(space::S7)
                            .rounded(radius::PANEL)
                            .bg(color::VEIL)
                            .border_1()
                            .border_color(color::YOU)
                            .text_size(text::SECONDARY)
                            .child(Textarea::new(&self.paste).appearance(false).h(px(340.))),
                    )
                    .child(
                        div()
                            .id("setup-read-back")
                            .w(HALF)
                            .flex_none()
                            .h(px(380.))
                            .overflow_y_scrollbar()
                            .child(read_back),
                    ),
            )
            .when_some(self.error.clone(), |el, e| {
                el.child(
                    div()
                        .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                        .child(e),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(space::S4)
                    .child(Button::new("setup-skip", "Skip for now").on_click(skip))
                    .when(can_save, |el| {
                        el.child(
                            Button::new("setup-save-team", "Save team")
                                .primary()
                                .on_click(save),
                        )
                    }),
            )
    }

    fn get_data(&self, cx: &mut Context<Self>) -> Div {
        if let Some(pictures) = self.downloading {
            return self.downloads(pictures, cx);
        }
        let both =
            cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.start_downloads(true, cx));
        let data_only =
            cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.start_downloads(false, cx));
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
                            "Lets Duelnote recognise their team at preview. Without them you pick each species by hand. Saved on this computer only.",
                        )
                        .footer("About 7 MB", "Recommended")
                        .selected(true),
                    ),
            )
            .child(
                div()
                    .type_style(text::SECONDARY, text::REGULAR, color::MUTE)
                    .child("Usage sources and evidence crops are on by default; change them in Settings."),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S4)
                    .child(Button::new("setup-data-only", "Data only").on_click(data_only))
                    .child(
                        Button::new("setup-both", "Download both")
                            .primary()
                            .on_click(both),
                    ),
            )
    }
}

impl Render for SetupView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (self.step, self.windows.clone()) {
            (0, Some(windows)) => self.window_step(windows, cx),
            (0, None) => self.where_you_play(cx),
            (1, _) => self.add_team(cx),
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
