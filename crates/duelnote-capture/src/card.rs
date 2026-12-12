//! Capture cards (and any camera-class device), through nokhwa.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use nokhwa::{
    Buffer, Camera,
    pixel_format::RgbFormat,
    utils::{ApiBackend, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType},
};

use crate::{
    CaptureError, Frame, Result,
    pipeline::{Delivery, FrameStream, Sampler},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardInfo {
    pub index: u32,
    pub name: String,
}

/// Capture cards and cameras the system offers.
pub fn list_cards() -> Result<Vec<CardInfo>> {
    let found = nokhwa::query(ApiBackend::Auto).map_err(|e| CaptureError::Device(e.to_string()))?;
    Ok(found
        .into_iter()
        .filter_map(|c| match c.index() {
            CameraIndex::Index(i) => Some(CardInfo {
                index: *i,
                name: c.human_name(),
            }),
            CameraIndex::String(_) => None,
        })
        .collect())
}

#[derive(Clone, Debug)]
pub struct CardOptions {
    pub index: u32,
    pub sample_fps: f32,
    /// Every frame for a viewer window, while it asks for them.
    pub tap: Option<PictureTap>,
}

/// The card's newest picture at its full frame rate, for showing it: only
/// filled while `wanted` is set, since decoding every frame costs.
#[derive(Clone, Debug, Default)]
pub struct PictureTap {
    pub wanted: Arc<AtomicBool>,
    /// (width, height, BGRA pixels), the order GPUI draws.
    pub latest: Arc<Mutex<Option<Picture>>>,
}

pub type Picture = (u32, u32, Arc<Vec<u8>>);

/// RGB rows as BGRA, opaque.
pub fn bgra(rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() / 3 * 4);
    for px in rgb.as_chunks::<3>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], 255]);
    }
    out
}

/// The message for a card another program already has open.
fn busy_hint(e: &str) -> CaptureError {
    let lower = e.to_ascii_lowercase();
    if lower.contains("busy") || lower.contains("in use") || lower.contains("denied") {
        CaptureError::Device(
            "another program is using the capture card. Close it, or choose window capture of that program instead"
                .into(),
        )
    } else {
        CaptureError::Device(format!("the capture card could not be opened: {e}"))
    }
}

/// Converts a card's frame to RGB. Cards send MJPEG or raw YUV; MJPEG is
/// decoded here in pure Rust, the raw formats by nokhwa.
fn to_rgb(buffer: &Buffer) -> std::result::Result<(u32, u32, Vec<u8>), String> {
    if buffer.source_frame_format() == FrameFormat::MJPEG {
        let mut decoder = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(buffer.buffer()));
        let rgb = decoder.decode().map_err(|e| e.to_string())?;
        let (w, h) = decoder.dimensions().ok_or("the JPEG has no size")?;
        return Ok((w as u32, h as u32, rgb));
    }
    let image = buffer
        .decode_image::<RgbFormat>()
        .map_err(|e| e.to_string())?;
    Ok((image.width(), image.height(), image.into_raw()))
}

/// Streams sampled frames from a capture card.
pub fn start_card(options: CardOptions) -> FrameStream {
    FrameStream::spawn("duelnote-card", Delivery::DropWhenBusy, move |sink| {
        let format =
            RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestResolution);
        let mut camera = Camera::new(CameraIndex::Index(options.index), format)
            .map_err(|e| busy_hint(&e.to_string()))?;
        camera
            .open_stream()
            .map_err(|e| busy_hint(&e.to_string()))?;
        let started = Instant::now();
        let mut sampler = Sampler::new(options.sample_fps);
        let mut index = 0u64;
        let result = loop {
            if sink.stopped() {
                break Ok(());
            }
            let buffer = match camera.frame() {
                Ok(b) => b,
                Err(e) => {
                    break Err(CaptureError::Device(format!(
                        "the capture card stopped: {e}"
                    )));
                }
            };
            index += 1;
            let time = started.elapsed();
            let shown = options
                .tap
                .as_ref()
                .filter(|t| t.wanted.load(Ordering::Relaxed));
            let sampled = sampler.wants(time);
            if !sampled && shown.is_none() {
                continue;
            }
            let (width, height, rgb) = match to_rgb(&buffer) {
                Ok(image) => image,
                Err(e) => {
                    log::warn!("skipped a capture card frame: {e}");
                    continue;
                }
            };
            if let Some(tap) = shown
                && let Ok(mut latest) = tap.latest.lock()
            {
                *latest = Some((width, height, Arc::new(bgra(&rgb))));
            }
            if !sampled {
                continue;
            }
            let frame = Frame {
                width,
                height,
                rgb: rgb.into(),
                time,
                index: index - 1,
            };
            if !sink.send(frame) {
                break Ok(());
            }
        };
        let _ = camera.stop_stream();
        result
    })
}

#[cfg(test)]
mod tests {
    use super::bgra;

    #[test]
    fn rgb_turns_into_opaque_bgra() {
        assert_eq!(bgra(&[1, 2, 3, 4, 5, 6]), [3, 2, 1, 255, 6, 5, 4, 255]);
    }
}
