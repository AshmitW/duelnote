//! Window capture. On Linux it goes through the desktop portal and PipeWire,
//! which also works on Wayland; elsewhere through xcap.

use std::time::Duration;

use crate::pipeline::FrameStream;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_os = "linux"))]
mod other;

#[cfg(not(target_os = "linux"))]
pub use other::{WindowInfo, list_windows};

#[derive(Clone, Debug, Default)]
pub struct WindowOptions {
    /// Linux: the restore token from the last session, so the portal can
    /// skip its picker. A stale token is dropped and the picker shown again.
    pub restore_token: Option<String>,
    /// Windows and macOS: which window, from [`list_windows`].
    pub window_id: Option<u32>,
    pub sample_fps: f32,
}

/// How long to wait for a first frame. On Hyprland a stale restore token can
/// start a session that silently delivers nothing.
pub const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

/// Starts window capture. On Linux the system asks the user which window to
/// share, unless a valid restore token was given.
pub fn start_window(options: WindowOptions) -> FrameStream {
    #[cfg(target_os = "linux")]
    {
        linux::start(options)
    }
    #[cfg(not(target_os = "linux"))]
    {
        other::start(options)
    }
}

/// Byte layout of a packed 3- or 4-byte pixel format.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub bytes: usize,
    pub r: usize,
    pub g: usize,
    pub b: usize,
}

#[cfg(target_os = "linux")]
impl Layout {
    pub const RGB: Layout = Layout {
        bytes: 3,
        r: 0,
        g: 1,
        b: 2,
    };
    pub const BGR: Layout = Layout {
        bytes: 3,
        r: 2,
        g: 1,
        b: 0,
    };
    pub const RGBX: Layout = Layout {
        bytes: 4,
        r: 0,
        g: 1,
        b: 2,
    };
    pub const BGRX: Layout = Layout {
        bytes: 4,
        r: 2,
        g: 1,
        b: 0,
    };
    pub const XBGR: Layout = Layout {
        bytes: 4,
        r: 3,
        g: 2,
        b: 1,
    };
    pub const XRGB: Layout = Layout {
        bytes: 4,
        r: 1,
        g: 2,
        b: 3,
    };
}

#[cfg(target_os = "linux")]
/// Copies packed pixels into tightly packed RGB, honouring the row stride.
pub(crate) fn packed_to_rgb(
    data: &[u8],
    width: usize,
    height: usize,
    stride: usize,
    layout: Layout,
) -> Option<Vec<u8>> {
    let row_bytes = width * layout.bytes;
    if stride < row_bytes || data.len() < stride * (height.saturating_sub(1)) + row_bytes {
        return None;
    }
    let mut out = Vec::with_capacity(width * height * 3);
    for row in data.chunks(stride).take(height) {
        for px in row[..row_bytes].chunks_exact(layout.bytes) {
            out.extend_from_slice(&[px[layout.r], px[layout.g], px[layout.b]]);
        }
    }
    Some(out)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn converts_bgrx_with_padding() {
        // Two pixels a row, then two padding bytes.
        let data = [
            3, 2, 1, 0, 6, 5, 4, 0, 99, 99, 9, 8, 7, 0, 12, 11, 10, 0, 99, 99,
        ];
        let rgb = packed_to_rgb(&data, 2, 2, 10, Layout::BGRX).unwrap();
        assert_eq!(rgb, (1..=12).collect::<Vec<u8>>());
    }

    #[test]
    fn rejects_short_buffers() {
        assert!(packed_to_rgb(&[0; 10], 2, 2, 8, Layout::RGBX).is_none());
    }
}
