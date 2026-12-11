//! Decodes a recording with ffmpeg, which uses every core, for faster test
//! runs. H.264 decoding is exact, colours are converted with the same
//! arithmetic as the app's decoder and frames are sampled the same way, so the
//! frames are the ones `play_file` gives (`--compare-decoders` checks this).

use std::{
    io::{BufReader, Read},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
};

use duelnote_capture::{
    CaptureError, Delivery, FileOptions, Frame, FrameStream, Sampler, VideoFile,
};

/// Whether ffmpeg can be used for this file: it must be installed, and the
/// conversion below must match the app's, which it does on AVX2 processors
/// for frames a multiple of 16 pixels wide.
pub fn usable(path: &Path) -> bool {
    let installed = Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let avx2 = std::arch::is_x86_feature_detected!("avx2");
    let width = VideoFile::open(path).map(|f| f.width).unwrap_or(1);
    installed && avx2 && width.is_multiple_of(16)
}

pub fn play(options: FileOptions) -> FrameStream {
    FrameStream::spawn("duelnote-ffmpeg", Delivery::Wait, move |sink| {
        let mut file = VideoFile::open(&options.path)?;
        let (w, h) = (file.width as usize, file.height as usize);
        let mut child = spawn(&options.path)?;
        let mut out = BufReader::with_capacity(1 << 24, child.stdout.take().unwrap());
        let mut yuv = vec![0u8; w * h * 3 / 2];
        let mut sampler = Sampler::new(options.fps);
        let mut index = 0;
        let result = (|| {
            while let Some(packet) = file.next_packet()? {
                if sink.stopped() || options.end.is_some_and(|end| packet.time > end) {
                    break;
                }
                // Every picture comes out of ffmpeg in order, one per packet,
                // as the app's decoder gives them.
                let want = packet.time >= options.start && sampler.wants(packet.time);
                if out.read_exact(&mut yuv).is_err() {
                    break;
                }
                index += 1;
                if !want {
                    continue;
                }
                let frame = Frame {
                    width: w as u32,
                    height: h as u32,
                    rgb: Arc::from(to_rgb(&yuv, w, h)),
                    time: packet.time,
                    index: index - 1,
                };
                if !sink.send(frame) {
                    break;
                }
            }
            Ok(())
        })();
        let _ = child.kill();
        let _ = child.wait();
        result
    })
}

fn spawn(path: &Path) -> Result<Child, CaptureError> {
    Command::new("ffmpeg")
        .args(["-v", "fatal", "-nostdin", "-threads", "0", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-fps_mode", "passthrough"])
        .args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| CaptureError::Decode(format!("ffmpeg: {e}")))
}

/// BT.601 limited range to RGB in the fixed point the app's decoder
/// (openh264's AVX2 path) uses: coefficients scaled by 64, rounded down.
fn to_rgb(yuv: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (y_plane, chroma) = yuv.split_at(w * h);
    let (u_plane, v_plane) = chroma.split_at(w * h / 4);
    let mut rgb = vec![0u8; w * h * 3];
    for row in 0..h {
        let c = (row / 2) * (w / 2);
        for x in 0..w {
            let y = i32::from(y_plane[row * w + x]) - 16;
            let u = i32::from(u_plane[c + x / 2]) - 128;
            let v = i32::from(v_plane[c + x / 2]) - 128;
            let y = y * 74 + (y >> 1);
            let r = y + v * 102 + (v >> 2) + 32;
            let g = y - 25 * u - 52 * v + 32;
            let b = y + 129 * u + 32;
            let at = (row * w + x) * 3;
            rgb[at] = (r >> 6).clamp(0, 255) as u8;
            rgb[at + 1] = (g >> 6).clamp(0, 255) as u8;
            rgb[at + 2] = (b >> 6).clamp(0, 255) as u8;
        }
    }
    rgb
}

/// Decodes a whole file both ways and compares the frames byte for byte.
pub fn compare(path: &Path) -> Result<(), String> {
    use duelnote_capture::SourceEvent;
    let options = FileOptions::new(path);
    let app = duelnote_capture::play_file(options.clone());
    let fast = play(options);
    let mut count = 0;
    loop {
        let (a, f) = match (app.recv(), fast.recv()) {
            (Some(SourceEvent::Frame(a)), Some(SourceEvent::Frame(f))) => (a, f),
            (Some(SourceEvent::Frame(a)), _) => {
                return Err(format!("ffmpeg ended before {:?}", a.time));
            }
            (_, Some(SourceEvent::Frame(f))) => {
                return Err(format!("the app ended before {:?}", f.time));
            }
            _ => break,
        };
        if (a.time, a.index, a.width, a.height) != (f.time, f.index, f.width, f.height) {
            return Err(format!(
                "frame at {:?} (#{}) came out at {:?} (#{})",
                a.time, a.index, f.time, f.index
            ));
        }
        let differ = a
            .rgb
            .iter()
            .zip(f.rgb.iter())
            .filter(|(x, y)| x != y)
            .count();
        if differ > 0 {
            return Err(format!("frame at {:?}: {differ} bytes differ", a.time));
        }
        count += 1;
    }
    println!("{}: all {count} frames identical both ways", path.display());
    Ok(())
}
