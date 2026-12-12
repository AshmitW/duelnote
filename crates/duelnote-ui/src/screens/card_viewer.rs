//! Duelnote's own screen viewer for a capture card: a view-only window of
//! the card's live picture. Phones use scrcpy instead.

use std::{rc::Rc, sync::Arc, time::Duration};

use gpui_kit::*;

use crate::{
    components::backdrop,
    model::Backend,
    theme::{color, text},
};

/// How often a new picture is looked for: about the card's own frame rate.
const FRAME: Duration = Duration::from_millis(16);

pub struct CardViewer {
    backend: Rc<dyn Backend>,
    /// The picture on screen, and the pixels it was made from, to notice a
    /// new one without comparing pixels.
    shown: Option<(Arc<RenderImage>, Arc<Vec<u8>>)>,
    _poll: Task<()>,
}

impl CardViewer {
    pub fn new(backend: Rc<dyn Backend>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        backend.want_pictures(true);
        let _poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(FRAME).await;
                if this
                    .update_in(cx, |this, window, cx| this.next_picture(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        // Stop decoding every frame once the window is gone.
        let b = backend.clone();
        window.on_window_should_close(cx, move |_, _| {
            b.want_pictures(false);
            true
        });
        Self {
            backend,
            shown: None,
            _poll,
        }
    }

    fn next_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((width, height, pixels)) = self.backend.latest_picture() else {
            return;
        };
        if self
            .shown
            .as_ref()
            .is_some_and(|(_, p)| Arc::ptr_eq(p, &pixels))
        {
            return;
        }
        let Some(buffer) = image::RgbaImage::from_raw(width, height, pixels.to_vec()) else {
            return;
        };
        let picture = Arc::new(RenderImage::new([image::Frame::new(buffer)]));
        // Each picture takes room in the window's texture atlas until dropped.
        if let Some((old, _)) = self.shown.replace((picture, pixels)) {
            let _ = window.drop_image(old);
        }
        cx.notify();
    }
}

impl Render for CardViewer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.shown {
            Some((picture, _)) => img(ImageSource::Render(picture.clone()))
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .font_family(crate::theme::FONT_FAMILY)
                .text_size(text::BODY)
                .text_color(color::SOFT)
                .child("Waiting for the capture card's picture")
                .into_any_element(),
        };
        backdrop().bg(color::NIGHT).child(body)
    }
}

/// Opens the viewer window.
pub fn open(backend: Rc<dyn Backend>, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(960.), px(540.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Duelnote screen viewer".into()),
            ..Default::default()
        }),
        app_id: Some("duelnote".into()),
        ..Default::default()
    };
    let opening = cx.open_window(options, {
        let backend = backend.clone();
        move |window, cx| cx.new(|cx| CardViewer::new(backend.clone(), window, cx))
    });
    cx.spawn(async move |_| {
        if let Err(e) = opening.await {
            backend.log(&format!("problem: viewer: couldn't open the window: {e}"));
        }
    })
    .detach();
}
