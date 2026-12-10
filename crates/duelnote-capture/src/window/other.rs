//! Window capture on Windows and macOS, through xcap: the window's picture is
//! taken at the sampling rate, which is all analysis needs.

use std::time::{Duration, Instant};

use super::{WindowInfo, WindowOptions};
use crate::{
    CaptureError, Frame,
    pipeline::{Delivery, FrameStream},
};

/// Windows that can be captured, skipping minimized ones.
pub fn list_windows() -> Vec<WindowInfo> {
    xcap::Window::all()
        .unwrap_or_default()
        .into_iter()
        .filter(|w| !w.is_minimized().unwrap_or(false))
        .filter_map(|w| {
            Some(WindowInfo {
                id: w.id().ok()?,
                app: w.app_name().unwrap_or_default(),
                title: w.title().unwrap_or_default(),
            })
        })
        .collect()
}

pub fn start(options: WindowOptions) -> FrameStream {
    FrameStream::spawn("duelnote-window", Delivery::DropWhenBusy, move |sink| {
        let id = options
            .window_id
            .ok_or_else(|| CaptureError::Device("no window was chosen".into()))?;
        let interval = Duration::from_secs_f32(1. / options.sample_fps.max(0.1));
        let started = Instant::now();
        let mut index = 0u64;
        let find = || {
            xcap::Window::all()
                .map_err(|e| CaptureError::Device(format!("window capture failed: {e}")))?
                .into_iter()
                .find(|w| w.id().ok() == Some(id))
                .ok_or_else(|| CaptureError::Device("the chosen window was closed".into()))
        };
        // Listing every window is slow, so the window is kept and only
        // looked up again after a failed picture.
        let mut window = find()?;
        while !sink.stopped() {
            let tick = Instant::now();
            match window.capture_image() {
                Ok(image) => {
                    let (width, height) = image.dimensions();
                    let rgb: Vec<u8> = image
                        .pixels()
                        .flat_map(|p| [p.0[0], p.0[1], p.0[2]])
                        .collect();
                    let frame = Frame {
                        width,
                        height,
                        rgb: rgb.into(),
                        time: started.elapsed(),
                        index,
                    };
                    index += 1;
                    if !sink.send(frame) {
                        break;
                    }
                }
                Err(e) => {
                    log::warn!("skipped a window picture: {e}");
                    window = find()?;
                }
            }
            if let Some(rest) = interval.checked_sub(tick.elapsed()) {
                std::thread::sleep(rest);
            }
        }
        Ok(())
    })
}
