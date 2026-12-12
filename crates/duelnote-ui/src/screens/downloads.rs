//! The two required downloads (game data and species pictures): the rows
//! that show them, shared with setup, and the download-needed screen that
//! replaces the whole app while either is missing.

use std::rc::Rc;

use gpui_kit::{prelude::FluentBuilder, *};

use crate::{
    assets::MARK,
    components::*,
    model::{Backend, SettingAction, SettingsData},
    theme::{color, space, text},
};

/// What the data download comes to before it's been fetched, matching
/// setup's "About 4 MB".
const DATA_ESTIMATE: u64 = 4_000_000;

pub const NOTHING_UPLOADED: &str = "Nothing is uploaded: both downloads come from Duelnote's data source and stay on this computer.";

/// "about 7 MB", rounded up so a few kilobytes never read as 0.
pub fn about(bytes: u64) -> String {
    format!("about {} MB", bytes.div_ceil(1_000_000).max(1))
}

/// Bytes still to download for whatever is missing.
pub fn left(d: &SettingsData) -> u64 {
    let data = if d.data_ready { 0 } else { DATA_ESTIMATE };
    let pictures = if d.pictures_complete {
        0
    } else {
        d.pictures_left
    };
    data + pictures
}

/// Asks for whichever downloads are still missing.
pub fn start(backend: &dyn Backend, d: &SettingsData) {
    if !d.data_ready || d.data_error.is_some() {
        backend.setting_action(SettingAction::CheckData);
    }
    if !d.pictures_complete {
        backend.setting_action(SettingAction::DownloadPictures);
    }
}

/// A download failed and nothing is running, so it can be tried again.
pub fn failed(d: &SettingsData) -> bool {
    !d.downloads_busy() && (d.data_error.is_some() || d.pictures_error.is_some())
}

/// The data row and the pictures row, as they stand.
pub fn rows(d: &SettingsData) -> Div {
    let data = match (&d.data_error, d.data_busy, d.data_ready) {
        (_, true, _) => DownloadRow::new(
            "Sets and game data",
            "Downloading and checking",
            DownloadTone::Working,
            None,
        ),
        (_, false, true) => {
            DownloadRow::new("Sets and game data", "Ready", DownloadTone::Ready, Some(1.))
        }
        (Some(e), false, false) => DownloadRow::new(
            "Sets and game data",
            e.clone(),
            DownloadTone::Failed,
            Some(0.),
        ),
        (None, false, false) => DownloadRow::new(
            "Sets and game data",
            format!("Missing · {}", about(DATA_ESTIMATE)),
            DownloadTone::Working,
            Some(0.),
        ),
    };
    let share = |done: usize, total: usize| (total > 0).then(|| done as f32 / total as f32);
    let have = share(d.pictures_present, d.pictures_total).or(Some(0.));
    let pictures = match (&d.pictures_error, d.pictures_progress, d.pictures_complete) {
        (_, Some((done, total)), _) if total > 0 => DownloadRow::new(
            "Species pictures",
            format!("{done} of {total}"),
            DownloadTone::Working,
            share(done, total),
        ),
        (_, Some(_), _) => {
            DownloadRow::new("Species pictures", "Starting", DownloadTone::Working, None)
        }
        (_, None, true) => {
            DownloadRow::new("Species pictures", "Ready", DownloadTone::Ready, Some(1.))
        }
        (Some(e), None, false) => {
            DownloadRow::new("Species pictures", e.clone(), DownloadTone::Failed, have)
        }
        (None, None, false) if d.pictures_present > 0 => DownloadRow::new(
            "Species pictures",
            format!(
                "Incomplete: {} of {} · {} left",
                d.pictures_present,
                d.pictures_total,
                about(d.pictures_left)
            ),
            DownloadTone::Working,
            have,
        ),
        (None, None, false) => DownloadRow::new(
            "Species pictures",
            format!("Missing · {}", about(d.pictures_left)),
            DownloadTone::Working,
            Some(0.),
        ),
    };
    div()
        .w(px(640.))
        .max_w_full()
        .flex()
        .flex_col()
        .gap(space::S5)
        .child(data)
        .child(pictures)
}

/// Called once both downloads are done.
type Callback = Rc<dyn Fn(&mut App)>;

/// The download-needed screen. It covers every page while the data or the
/// pictures are missing, and calls back once both are on this computer.
pub struct DownloadGate {
    backend: Rc<dyn Backend>,
    settings: SettingsData,
    /// A fixed state for screenshots: nothing is downloaded or polled.
    demo: bool,
    polling: Option<Task<()>>,
    on_done: Option<Callback>,
}

impl DownloadGate {
    pub fn new(backend: Rc<dyn Backend>) -> Self {
        let settings = backend.settings();
        Self {
            backend,
            settings,
            demo: false,
            polling: None,
            on_done: None,
        }
    }

    /// Pictures part downloaded, as in the mockup; `offline` adds the error.
    pub fn demo(&mut self, offline: bool, cx: &mut Context<Self>) {
        self.demo = true;
        self.settings = SettingsData {
            data_ready: true,
            pictures_present: 310,
            pictures_total: 424,
            pictures_left: 2_100_000,
            pictures_error: offline.then(|| {
                "Couldn't reach the data source. Check your internet connection.".to_string()
            }),
            ..SettingsData::default()
        };
        cx.notify();
    }

    pub fn on_done(&mut self, f: impl Fn(&mut App) + 'static) {
        self.on_done = Some(Rc::new(f));
    }

    /// Reads the state again and follows it until both downloads are done.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.demo {
            return;
        }
        self.settings = self.backend.settings();
        self.follow(cx);
        cx.notify();
    }

    fn download(&mut self, cx: &mut Context<Self>) {
        start(self.backend.as_ref(), &self.settings);
        self.refresh(cx);
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.polling.is_some() {
            return;
        }
        self.polling = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let ready = this
                    .update(cx, |this, cx| {
                        this.settings = this.backend.settings();
                        cx.notify();
                        this.settings.downloads_ready()
                    })
                    .unwrap_or(true);
                if ready {
                    break;
                }
            }
            this.update(cx, |this, cx| {
                this.polling = None;
                if let Some(f) = this.on_done.clone() {
                    f(cx);
                }
            })
            .ok();
        }));
    }
}

impl Render for DownloadGate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let d = &self.settings;
        let go = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| this.download(cx));
        let button = if d.downloads_busy() {
            None
        } else if failed(d) {
            Some(
                Button::new("gate-retry", "Try again")
                    .primary()
                    .on_click(go),
            )
        } else {
            Some(
                Button::new("gate-download", format!("Download ({})", about(left(d))))
                    .primary()
                    .on_click(go),
            )
        };
        let brand = div()
            .absolute()
            .top(px(18.))
            .left(px(28.))
            .flex()
            .items_center()
            .gap(space::S4)
            .type_style(px(15.), text::STRONG, color::TEXT)
            .child(img(MARK).size(px(26.)).rounded(px(7.)))
            .child("Duelnote");
        backdrop()
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(color::TEXT)
            .text_size(text::BODY)
            .child(brand)
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(space::S12)
                    .px(space::S12)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(space::S4)
                            .text_center()
                            .child(img(MARK).size(px(56.)).rounded(px(14.)).mb(space::S5))
                            .child(
                                div()
                                    .type_style(text::HERO, text::STRONG, color::TEXT)
                                    .child("Download needed"),
                            )
                            .child(
                                div()
                                    .max_w(px(560.))
                                    .type_style(text::BODY, text::REGULAR, color::SOFT)
                                    .child(
                                        "Duelnote can't read battles without its game data and species pictures. Everything opens again once they're on this computer.",
                                    ),
                            ),
                    )
                    .child(rows(d))
                    .child(
                        div()
                            .type_style(text::SECONDARY, text::REGULAR, color::MUTE)
                            .text_center()
                            .child(NOTHING_UPLOADED),
                    )
                    .when_some(button, |el, b| el.child(b)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{DATA_ESTIMATE, SettingsData, about, failed, left};

    #[test]
    fn sizes_round_up_and_never_read_zero() {
        assert_eq!(about(1), "about 1 MB");
        assert_eq!(about(2_100_000), "about 3 MB");
        assert_eq!(about(7_000_000), "about 7 MB");
    }

    #[test]
    fn only_what_is_missing_counts() {
        let mut d = SettingsData {
            pictures_left: 7_000_000,
            ..SettingsData::default()
        };
        assert_eq!(left(&d), DATA_ESTIMATE + 7_000_000);
        d.data_ready = true;
        assert_eq!(left(&d), 7_000_000);
        d.pictures_complete = true;
        assert_eq!(left(&d), 0);
        assert!(d.downloads_ready());
    }

    #[test]
    fn retry_only_once_nothing_runs() {
        let mut d = SettingsData {
            pictures_error: Some("offline".into()),
            ..SettingsData::default()
        };
        assert!(failed(&d));
        d.data_busy = true;
        assert!(!failed(&d));
    }
}
