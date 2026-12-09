//! Recorded video files (MKV from scrcpy or OBS, MP4), fed through the same
//! pipeline as live sources.

use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use matroska_demuxer::{Frame as MkvFrame, MatroskaFile, TrackType};
use mp4::Mp4Reader;

use crate::{
    CaptureError, Result,
    h264::{AvcConfig, H264Decoder, Packet},
    pipeline::{Delivery, FrameStream, Sampler},
};

enum Demux {
    Mkv {
        file: Box<MatroskaFile<BufReader<File>>>,
        track: u64,
        scale_ns: u64,
        frame: MkvFrame,
    },
    Mp4 {
        reader: Box<Mp4Reader<BufReader<File>>>,
        track: u32,
        next: u32,
        count: u32,
        timescale: u32,
    },
}

/// An open video file, read one encoded picture at a time.
pub struct VideoFile {
    demux: Demux,
    config: AvcConfig,
    pub width: u32,
    pub height: u32,
    /// Total length, when the container records it.
    pub duration: Option<Duration>,
    header_sent: bool,
}

impl VideoFile {
    pub fn open(path: &Path) -> Result<Self> {
        let io = |source| CaptureError::Io {
            path: path.to_path_buf(),
            source,
        };
        let file = File::open(path).map_err(io)?;
        let is_mp4 = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "mp4" | "m4v" | "mov"));
        if is_mp4 {
            Self::open_mp4(file)
        } else {
            Self::open_mkv(file)
        }
    }

    fn open_mkv(file: File) -> Result<Self> {
        let mkv = MatroskaFile::open(BufReader::new(file))
            .map_err(|e| CaptureError::Container(e.to_string()))?;
        let video = mkv
            .tracks()
            .iter()
            .find(|t| t.track_type() == TrackType::Video)
            .ok_or(CaptureError::NoVideoTrack)?;
        let track = mkv
            .tracks()
            .iter()
            .find(|t| t.track_type() == TrackType::Video && t.codec_id() == "V_MPEG4/ISO/AVC")
            .ok_or_else(|| CaptureError::UnsupportedCodec(codec_name(video.codec_id())))?;
        let config = AvcConfig::parse(track.codec_private().ok_or(CaptureError::BadAvcConfig)?)?;
        let video = track.video().ok_or(CaptureError::NoVideoTrack)?;
        let (width, height) = (
            video.pixel_width().get() as u32,
            video.pixel_height().get() as u32,
        );
        let number = track.track_number().get();
        let scale_ns = mkv.info().timestamp_scale().get();
        let duration = mkv
            .info()
            .duration()
            .map(|d| Duration::from_nanos((d * scale_ns as f64) as u64));
        Ok(Self {
            demux: Demux::Mkv {
                file: Box::new(mkv),
                track: number,
                scale_ns,
                frame: MkvFrame::default(),
            },
            config,
            width,
            height,
            duration,
            header_sent: false,
        })
    }

    fn open_mp4(file: File) -> Result<Self> {
        let size = file.metadata()?.len();
        let reader = Mp4Reader::read_header(BufReader::new(file), size)
            .map_err(|e| CaptureError::Container(e.to_string()))?;
        let (id, track) = match reader
            .tracks()
            .iter()
            .find(|(_, t)| t.trak.mdia.minf.stbl.stsd.avc1.is_some())
        {
            Some(found) => found,
            None => {
                let stsd = reader
                    .tracks()
                    .values()
                    .map(|t| &t.trak.mdia.minf.stbl.stsd)
                    .find(|s| s.hev1.is_some() || s.vp09.is_some());
                return Err(match stsd {
                    Some(s) if s.hev1.is_some() => CaptureError::UnsupportedCodec("H.265".into()),
                    Some(_) => CaptureError::UnsupportedCodec("VP9".into()),
                    None => CaptureError::UnsupportedCodec("not H.264".into()),
                });
            }
        };
        let avc1 = track.trak.mdia.minf.stbl.stsd.avc1.as_ref().unwrap();
        let config = AvcConfig {
            nal_length_size: avc1.avcc.length_size_minus_one as usize % 4 + 1,
            sps: avc1
                .avcc
                .sequence_parameter_sets
                .iter()
                .map(|n| n.bytes.clone())
                .collect(),
            pps: avc1
                .avcc
                .picture_parameter_sets
                .iter()
                .map(|n| n.bytes.clone())
                .collect(),
        };
        let (width, height) = (track.width() as u32, track.height() as u32);
        let timescale = track.timescale();
        let count = track.sample_count();
        let duration = Some(track.duration());
        let id = *id;
        Ok(Self {
            demux: Demux::Mp4 {
                reader: Box::new(reader),
                track: id,
                next: 1,
                count,
                timescale,
            },
            config,
            width,
            height,
            duration,
            header_sent: false,
        })
    }

    /// The next encoded picture in Annex B layout, or `None` at the end.
    pub fn next_packet(&mut self) -> Result<Option<Packet>> {
        let packet = match &mut self.demux {
            Demux::Mkv {
                file,
                track,
                scale_ns,
                frame,
            } => loop {
                let more = file
                    .next_frame(frame)
                    .map_err(|e| CaptureError::Container(e.to_string()))?;
                if !more {
                    break None;
                }
                if frame.track == *track {
                    break Some(Packet {
                        time: Duration::from_nanos(frame.timestamp * *scale_ns),
                        data: self.config.to_annexb(&frame.data)?,
                    });
                }
            },
            Demux::Mp4 {
                reader,
                track,
                next,
                count,
                timescale,
            } => {
                if *next > *count {
                    None
                } else {
                    let sample = reader
                        .read_sample(*track, *next)
                        .map_err(|e| CaptureError::Container(e.to_string()))?;
                    *next += 1;
                    match sample {
                        None => None,
                        Some(s) => {
                            let ticks = s.start_time as i64 + s.rendering_offset as i64;
                            Some(Packet {
                                time: Duration::from_secs_f64(
                                    ticks.max(0) as f64 / *timescale as f64,
                                ),
                                data: self.config.to_annexb(&s.bytes)?,
                            })
                        }
                    }
                }
            }
        };
        Ok(packet.map(|mut p| {
            if !self.header_sent {
                self.header_sent = true;
                let mut data = self.config.annexb_header();
                data.extend_from_slice(&p.data);
                p.data = data;
            }
            p
        }))
    }
}

fn codec_name(id: &str) -> String {
    match id {
        "V_AV1" => "AV1".into(),
        "V_VP9" => "VP9".into(),
        "V_VP8" => "VP8".into(),
        "V_MPEGH/ISO/HEVC" => "H.265".into(),
        other => other.trim_start_matches("V_").to_string(),
    }
}

/// How fast to play a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pace {
    /// As it was recorded, like a live source.
    RealTime,
    /// As fast as decoding allows, never dropping a sampled frame.
    Fastest,
}

#[derive(Clone, Debug)]
pub struct FileOptions {
    pub path: PathBuf,
    pub fps: f32,
    pub pace: Pace,
    /// Skip pictures before this time (they are still decoded).
    pub start: Duration,
    /// Stop after this time.
    pub end: Option<Duration>,
}

impl FileOptions {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            fps: crate::DEFAULT_FPS,
            pace: Pace::Fastest,
            start: Duration::ZERO,
            end: None,
        }
    }
}

/// Plays a file into a frame stream on its own thread.
pub fn play_file(options: FileOptions) -> FrameStream {
    let delivery = match options.pace {
        Pace::RealTime => Delivery::DropWhenBusy,
        Pace::Fastest => Delivery::Wait,
    };
    FrameStream::spawn("duelnote-file", delivery, move |sink| {
        let mut file = VideoFile::open(&options.path)?;
        let mut decoder = H264Decoder::new()?;
        let mut sampler = Sampler::new(options.fps);
        let started = Instant::now();
        while let Some(packet) = file.next_packet()? {
            if sink.stopped() {
                break;
            }
            if options.end.is_some_and(|end| packet.time > end) {
                break;
            }
            let want = packet.time >= options.start && sampler.wants(packet.time);
            let Some(frame) = decoder.decode(&packet, want)? else {
                continue;
            };
            if options.pace == Pace::RealTime {
                let due = frame.time.saturating_sub(options.start);
                if let Some(wait) = due.checked_sub(started.elapsed()) {
                    std::thread::sleep(wait);
                }
            }
            if !sink.send(frame) {
                break;
            }
        }
        Ok(())
    })
}
