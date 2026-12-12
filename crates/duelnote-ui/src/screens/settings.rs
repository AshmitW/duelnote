//! Settings: where you play, data, battles and look, one column.

use std::{rc::Rc, time::Duration};

use gpui_kit::{prelude::FluentBuilder, *};

use gpui_component::scroll::ScrollableElement;

use crate::{
    components::*,
    model::{Backend, Link, Quality, SettingAction, SettingsData, SourceKind, WindowChoice},
    motion::{MotionLevel, MotionSetting},
    theme::{color, layout, layout::Breakpoint, space, text},
};

/// How often progress is read while a download runs.
const POLL: Duration = Duration::from_millis(800);
const COLUMN_W: Pixels = px(720.);

pub struct SettingsView {
    backend: Rc<dyn Backend>,
    data: SettingsData,
    /// Open windows, listed when the source is a window and the app must ask.
    windows: Vec<WindowChoice>,
    polling: Option<Task<()>>,
    /// Which connection's viewer settings are shown; follows the watched
    /// phone until switched by hand.
    viewer_wireless: Option<bool>,
    /// Keeps the device list fresh while Settings is open.
    devices_poll: Option<Task<()>>,
    /// The device accordion is open.
    devices_open: bool,
}

/// Applies the motion setting to the whole window.
pub fn apply_motion(reduced: bool, cx: &mut App) {
    cx.set_global(MotionSetting(if reduced {
        MotionLevel::Reduced
    } else {
        MotionLevel::Full
    }));
}

/// Asks for a recording, then hands its path to `then` on the view. A
/// cancelled or failed picker goes to the diagnostic log.
pub fn pick_recording<V: 'static>(
    backend: Rc<dyn Backend>,
    cx: &mut Context<V>,
    then: impl FnOnce(&mut V, std::path::PathBuf, &mut Context<V>) + 'static,
) {
    backend.log("pick recording: asking which");
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Read this recording".into()),
    });
    cx.spawn(async move |this, cx| match chosen.await {
        Ok(Ok(Some(paths))) => {
            if let Some(path) = paths.into_iter().next() {
                this.update(cx, |view, cx| then(view, path, cx)).ok();
            }
        }
        Ok(Ok(None)) => backend.log("pick recording: cancelled"),
        Ok(Err(e)) => backend.log(&format!(
            "problem: pick recording: the file picker failed: {e}"
        )),
        Err(_) => backend.log("problem: pick recording: the file picker closed without an answer"),
    })
    .detach();
}

impl SettingsView {
    pub fn new(backend: Rc<dyn Backend>) -> Self {
        let data = backend.settings();
        let windows = backend.windows();
        Self {
            backend,
            data,
            windows,
            polling: None,
            viewer_wireless: None,
            devices_poll: None,
            devices_open: false,
        }
    }

    /// Reads the devices again every two seconds, so a phone plugged in
    /// shows up without leaving the page.
    fn follow_devices(&mut self, cx: &mut Context<Self>) {
        if self.devices_poll.is_some() {
            return;
        }
        self.devices_poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let gone = this
                    .update(cx, |this, cx| {
                        let now = this.backend.settings();
                        if now.devices != this.data.devices {
                            this.data.devices = now.devices;
                            cx.notify();
                        }
                    })
                    .is_err();
                if gone {
                    break;
                }
            }
        }));
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.data = self.backend.settings();
        self.windows = self.backend.windows();
        self.viewer_wireless = None;
        self.poll_while_busy(cx);
        self.follow_devices(cx);
        cx.notify();
    }

    fn act(&mut self, action: SettingAction, cx: &mut Context<Self>) {
        if let SettingAction::ReducedMotion(on) = action {
            apply_motion(on, cx);
        }
        self.data = self.backend.setting_action(action);
        self.poll_while_busy(cx);
        cx.notify();
    }

    fn poll_while_busy(&mut self, cx: &mut Context<Self>) {
        if !(self.data.data_busy || self.data.pictures_busy || self.data.adb_busy)
            || self.polling.is_some()
        {
            return;
        }
        self.polling = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let busy = this
                    .update(cx, |this, cx| {
                        this.data = this.backend.settings();
                        cx.notify();
                        this.data.data_busy || this.data.pictures_busy || this.data.adb_busy
                    })
                    .unwrap_or(false);
                if !busy {
                    break;
                }
            }
            this.update(cx, |this, _| this.polling = None).ok();
        }));
    }

    fn switch(
        &self,
        id: &'static str,
        on: bool,
        make: fn(bool) -> SettingAction,
        cx: &mut Context<Self>,
    ) -> Switch {
        let act = cx.listener(move |this: &mut Self, on: &bool, _, cx| this.act(make(*on), cx));
        Switch::new(id, on).on_toggle(move |on, w, cx| act(&on, w, cx))
    }

    fn button(
        &self,
        id: &'static str,
        label: &str,
        action: SettingAction,
        cx: &mut Context<Self>,
    ) -> Button {
        let act =
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.act(action.clone(), cx));
        Button::new(id, label.to_string()).compact().on_click(act)
    }
}

impl SettingsView {
    /// The phone screen viewer's quality, per connection.
    fn viewer_group(&self, d: &SettingsData, cx: &mut Context<Self>) -> Div {
        let watched_wireless = d
            .devices
            .iter()
            .find(|r| r.chosen)
            .is_some_and(|r| r.link == Link::Wireless);
        let wireless = self.viewer_wireless.unwrap_or(watched_wireless);
        let q = if wireless {
            d.viewer_wireless
        } else {
            d.viewer_usb
        };
        let set = move |q: Quality| SettingAction::Viewer {
            wireless,
            quality: q,
        };
        let tab = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            this.viewer_wireless = Some(*i == 1);
            cx.notify();
        });
        let pick = |options: &[u32], value: u32| options.iter().position(|v| *v == value);
        let size = cx.listener(move |this: &mut Self, i: &usize, _, cx| {
            this.act(
                set(Quality {
                    size: Quality::SIZES[*i],
                    ..q
                }),
                cx,
            )
        });
        let fps = cx.listener(move |this: &mut Self, i: &usize, _, cx| {
            this.act(
                set(Quality {
                    fps: Quality::FPS[*i],
                    ..q
                }),
                cx,
            )
        });
        let mbps = cx.listener(move |this: &mut Self, i: &usize, _, cx| {
            this.act(
                set(Quality {
                    mbps: Quality::MBPS[*i],
                    ..q
                }),
                cx,
            )
        });
        let reset = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
            this.act(SettingAction::ResetViewer, cx)
        });
        let sizes: Vec<String> = Quality::SIZES
            .iter()
            .map(|s| {
                if *s == 0 {
                    "Full".into()
                } else {
                    s.to_string()
                }
            })
            .collect();
        let fpss: Vec<String> = Quality::FPS.iter().map(u32::to_string).collect();
        let rates: Vec<String> = Quality::MBPS.iter().map(|m| format!("{m} Mbps")).collect();
        let group = SettingGroup::new("Screen viewer")
            .action(
                div()
                    .id("viewer-reset")
                    .px(space::S3)
                    .rounded(gpui_kit::px(999.))
                    .pressable(Backing::Clear)
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .underline()
                    .on_click(reset)
                    .child("Reset to recommended"),
            )
            .row(
                SettingRow::new("Settings for")
                    .line("Each connection keeps its own; the viewer uses the one you're on")
                    .control(
                        Segmented::new("viewer-link", &["USB", "Wireless"], usize::from(wireless))
                            .on_select(move |i, w, cx| tab(&i, w, cx)),
                    ),
            )
            .row(
                SettingRow::new("Resolution")
                    .line("The longer side, in pixels")
                    .control(
                        Segmented::new(
                            "viewer-size",
                            &sizes.iter().map(String::as_str).collect::<Vec<_>>(),
                            pick(&Quality::SIZES, q.size).unwrap_or(usize::MAX),
                        )
                        .on_select(move |i, w, cx| size(&i, w, cx)),
                    ),
            )
            .row(
                SettingRow::new("Frame rate").control(
                    Segmented::new(
                        "viewer-fps",
                        &fpss.iter().map(String::as_str).collect::<Vec<_>>(),
                        pick(&Quality::FPS, q.fps).unwrap_or(usize::MAX),
                    )
                    .on_select(move |i, w, cx| fps(&i, w, cx)),
                ),
            )
            .row(
                SettingRow::new("Bit rate")
                    .line("Lower it if the picture stutters")
                    .control(
                        Segmented::new(
                            "viewer-mbps",
                            &rates.iter().map(String::as_str).collect::<Vec<_>>(),
                            pick(&Quality::MBPS, q.mbps).unwrap_or(usize::MAX),
                        )
                        .on_select(move |i, w, cx| mbps(&i, w, cx)),
                    ),
            );
        div()
            .flex()
            .flex_col()
            .gap(space::S4)
            .child(group)
            .child(
                div()
                    .px(space::S2)
                    .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                    .child("The viewer is scrcpy: you can see and play your phone from this computer. Duelnote itself only watches."),
            )
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Also when the app opens straight onto Settings, without a refresh.
        self.follow_devices(cx);
        let bp = Breakpoint::for_width(window.viewport_size().width);
        let narrow = bp == Breakpoint::Narrow;
        let d = self.data.clone();
        let source = cx.listener(|this: &mut Self, i: &usize, _, cx| {
            let kind = match i {
                1 => SourceKind::Card,
                2 => SourceKind::Window,
                3 => {
                    pick_recording(this.backend.clone(), cx, |this, path, cx| {
                        this.act(SettingAction::Recording(path), cx)
                    });
                    return;
                }
                _ => SourceKind::Phone,
            };
            this.act(SettingAction::Source(kind), cx);
        });
        let source_index = match d.source {
            SourceKind::Phone => 0,
            SourceKind::Card => 1,
            SourceKind::Window => 2,
            SourceKind::Recording => 3,
        };
        let source_line = match d.source {
            SourceKind::Phone => "Android phone, over adb (USB or wireless)".to_string(),
            SourceKind::Card => "A capture card, opened as a camera".to_string(),
            SourceKind::Window => match &d.window {
                Some(w) if d.chooses_window => format!("Reading \"{}\"", w.title),
                _ => "A window you pick, such as a cast or card viewer".to_string(),
            },
            SourceKind::Recording => format!(
                "Reading {}",
                d.recording.clone().unwrap_or_else(|| "a recording".into())
            ),
        };
        let mut watching = SettingGroup::new("Watching").row(
            SettingRow::new("Where you play").line(source_line).control(
                Segmented::new(
                    "source",
                    &["Phone", "Capture card", "Window", "Recording"],
                    source_index,
                )
                .on_select(move |i, w, cx| source(&i, w, cx)),
            ),
        );
        if d.source == SourceKind::Phone
            && let Some(adb) = d.adb.clone()
        {
            watching = watching.row(SettingRow::new("adb").line(adb));
        }
        let adb_card = (d.source == SourceKind::Phone && d.adb.is_none()).then(|| {
            let get =
                cx.listener(|this: &mut Self, _: &(), _, cx| this.act(SettingAction::GetAdb, cx));
            AdbCard::new(d.adb_size.clone(), d.adb_terms.clone())
                .busy(d.adb_busy)
                .error(d.adb_error.clone())
                .on_get(move |w, cx| get(&(), w, cx))
        });
        let window_list = (d.source == SourceKind::Window && d.chooses_window).then(|| {
            let choose = cx.listener(|this: &mut Self, w: &WindowChoice, _, cx| {
                this.act(SettingAction::Window(w.clone()), cx)
            });
            let refresh = cx.listener(|this: &mut Self, _: &(), _, cx| {
                this.windows = this.backend.windows();
                cx.notify();
            });
            div()
                .flex()
                .flex_col()
                .gap(space::S5)
                .child(
                    WindowList::new(self.windows.clone(), d.window.clone())
                        .on_choose(move |w, win, cx| choose(&w, win, cx))
                        .on_refresh(move |win, cx| refresh(&(), win, cx)),
                )
                .when(cfg!(target_os = "macos"), |el| {
                    el.child(screen_recording_note())
                })
        });
        if let Some((ok, status)) = d.status.clone() {
            watching = watching.row(SettingRow::new("Status").control(status_tag(ok, status)));
        }
        let lists_devices = match d.source {
            SourceKind::Phone => d.adb.is_some(),
            SourceKind::Card => true,
            _ => false,
        };
        if lists_devices {
            let choose = cx.listener(|this: &mut Self, id: &String, _, cx| {
                this.act(SettingAction::Device(id.clone()), cx)
            });
            let empty = if d.source == SourceKind::Phone {
                "No phone found: connect one over USB, or turn on wireless debugging"
            } else {
                "No capture card found"
            };
            let toggle = cx.listener(|this: &mut Self, _: &(), _, cx| {
                this.devices_open = !this.devices_open;
                cx.notify();
            });
            let items = d
                .devices
                .iter()
                .map(|r| DeviceItem {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    detail: r.detail.clone(),
                    chosen: r.chosen,
                })
                .collect();
            watching = watching.extra(
                DeviceList::new(empty, items, self.devices_open)
                    .on_toggle(move |w, cx| toggle(&(), w, cx))
                    .on_choose(move |id, w, cx| choose(&id, w, cx)),
            );
        }
        let viewer = (d.source == SourceKind::Phone).then(|| self.viewer_group(&d, cx));
        let check = if d.data_busy {
            status_tag(true, "Checking").into_any_element()
        } else {
            self.button("check-data", "Check now", SettingAction::CheckData, cx)
                .into_any_element()
        };
        let pictures = if d.pictures_busy {
            status_tag(true, "Downloading").into_any_element()
        } else if d.pictures_complete {
            status_tag(true, "Downloaded").into_any_element()
        } else {
            self.button(
                "download-pictures",
                "Download",
                SettingAction::DownloadPictures,
                cx,
            )
            .into_any_element()
        };
        let data = SettingGroup::new("Data")
            .row(
                SettingRow::new("Sets and game data")
                    .line(d.data_line.clone())
                    .control(check),
            )
            .row(
                SettingRow::new("Smogon usage stats")
                    .line("Monthly: the moves, items and spreads people use")
                    .control(self.switch("smogon", d.smogon, SettingAction::Smogon, cx)),
            )
            .row(SettingRow::new("Data sources").line(d.sources_line.clone()))
            .row(
                SettingRow::new("Pictures of each species")
                    .line(d.pictures_line.clone())
                    .control(pictures),
            );
        let battles = SettingGroup::new("Battles")
            .row(
                SettingRow::new("Keep evidence crops")
                    .line(format!(
                        "A small picture behind each unsure reading, deleted after {} days",
                        d.crop_days
                    ))
                    .control(self.switch("crops", d.keep_crops, SettingAction::KeepCrops, cx)),
            )
            .row(SettingRow::new("Where battles are stored").line(d.store_path.clone()));
        let folder = d.log_folder.clone();
        let open_folder =
            Button::new("open-logs", "Open folder")
                .compact()
                .on_click(move |_, _, cx| {
                    let _ = std::fs::create_dir_all(&folder);
                    cx.open_url(&format!("file://{folder}"));
                });
        let help = SettingGroup::new("Help")
            .row(
                SettingRow::new("Diagnostic log")
                    .line("Records what the reader does, without names or teams, so you can send it with a bug report")
                    .control(self.switch("diag", d.diagnostic_log, SettingAction::DiagnosticLog, cx)),
            )
            .row(
                SettingRow::new("Log files")
                    .line(d.log_folder.clone())
                    .control(open_folder),
            );
        let look = SettingGroup::new("Look").row(
            SettingRow::new("Reduced motion")
                .line("No sliding or lifting; short fades only")
                .control(self.switch("motion", d.reduced_motion, SettingAction::ReducedMotion, cx)),
        );
        let edge = if narrow {
            layout::EDGE_NARROW
        } else {
            layout::EDGE
        };
        backdrop()
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(color::TEXT)
            .text_size(text::BODY)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(
                        AppBar::new(Step::Review, div())
                            .page(Page::Settings)
                            .narrow(narrow),
                    )
                    .child(
                        div()
                            .id("settings-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .px(edge)
                            .pt(space::S9)
                            .pb(space::S12)
                            // A column, so the content keeps its own height
                            // and the area can scroll.
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(
                                div()
                                    .w_full()
                                    .max_w(COLUMN_W)
                                    .flex()
                                    .flex_col()
                                    .gap(space::S10)
                                    .child(watching)
                                    .children(adb_card)
                                    .children(window_list)
                                    .children(viewer)
                                    .child(data)
                                    .child(battles)
                                    .child(look)
                                    .child(help),
                            ),
                    ),
            )
    }
}
