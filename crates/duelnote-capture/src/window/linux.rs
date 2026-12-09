//! Window capture on Linux: the ScreenCast desktop portal hands over a
//! PipeWire stream of the window the user picked.

use std::{
    cell::RefCell,
    os::fd::OwnedFd,
    rc::Rc,
    time::{Duration, Instant},
};

use ashpd::desktop::{
    PersistMode, Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use pipewire as pw;
use pw::spa::{
    self,
    param::video::{VideoFormat, VideoInfoRaw},
    pod::Pod,
};

use super::{FIRST_FRAME_TIMEOUT, Layout, WindowOptions, packed_to_rgb};
use crate::{
    CaptureError, Frame, Result,
    pipeline::{Delivery, FrameSink, FrameStream, Sampler},
};

fn portal_error(e: ashpd::Error) -> CaptureError {
    match e {
        ashpd::Error::Response(_) => CaptureError::Device("window sharing was cancelled".into()),
        other => CaptureError::Device(format!("the screen sharing portal failed: {other}")),
    }
}

/// A started portal session. Dropping it ends the share.
struct Share {
    fd: OwnedFd,
    node: u32,
    token: Option<String>,
    _session: Session<Screencast>,
    _proxy: Screencast,
}

async fn open_share(token: Option<&str>) -> std::result::Result<Share, ashpd::Error> {
    let proxy = Screencast::new().await?;
    let session = proxy.create_session(Default::default()).await?;
    let options = SelectSourcesOptions::default()
        .set_cursor_mode(CursorMode::HIDDEN)
        .set_sources(SourceType::WINDOW | SourceType::MONITOR)
        .set_multiple(false)
        .set_persist_mode(PersistMode::ExplicitlyRevoked)
        .set_restore_token(token);
    proxy.select_sources(&session, options).await?;
    let streams = proxy
        .start(&session, None, Default::default())
        .await?
        .response()?;
    let node = streams
        .streams()
        .first()
        .map(|s| s.pipe_wire_node_id())
        .ok_or(ashpd::Error::NoResponse)?;
    let token = streams.restore_token().map(str::to_string);
    let fd = proxy
        .open_pipe_wire_remote(&session, Default::default())
        .await?;
    Ok(Share {
        fd,
        node,
        token,
        _session: session,
        _proxy: proxy,
    })
}

/// Runs the portal request on its own thread, so a stop is not held up
/// while the system's picker waits for the user. Returns None when stopped.
fn ask_portal(token: Option<String>, sink: &FrameSink) -> Result<Option<Share>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("duelnote-portal".into())
        .spawn(move || {
            let _ = tx.send(pollster::block_on(open_share(token.as_deref())));
        })
        .map_err(CaptureError::Stream)?;
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(result) => return result.map(Some).map_err(portal_error),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if sink.stopped() => return Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err(CaptureError::Device(
                    "the screen sharing portal stopped answering".into(),
                ));
            }
        }
    }
}

enum Outcome {
    Stopped,
    Ended,
    NoFrames,
}

pub fn start(options: WindowOptions) -> FrameStream {
    FrameStream::spawn("duelnote-window", Delivery::DropWhenBusy, move |sink| {
        let mut token = options.restore_token.clone();
        loop {
            let Some(share) = ask_portal(token.clone(), sink)? else {
                return Ok(());
            };
            if let Some(t) = &share.token {
                sink.restore_token(t.clone());
            }
            let had_token = token.is_some();
            match stream_node(Some(share.fd), share.node, options.sample_fps, sink)? {
                Outcome::Stopped | Outcome::Ended => return Ok(()),
                Outcome::NoFrames if had_token => {
                    log::warn!("the saved window share delivered no frames; asking again");
                    token = None;
                }
                Outcome::NoFrames => {
                    return Err(CaptureError::Device(
                        "window sharing started but no picture arrived".into(),
                    ));
                }
            }
        }
    })
}

fn layout(format: VideoFormat) -> Option<Layout> {
    Some(match format {
        VideoFormat::BGRx | VideoFormat::BGRA => Layout::BGRX,
        VideoFormat::RGBx | VideoFormat::RGBA => Layout::RGBX,
        VideoFormat::xBGR | VideoFormat::ABGR => Layout::XBGR,
        VideoFormat::xRGB | VideoFormat::ARGB => Layout::XRGB,
        VideoFormat::RGB => Layout::RGB,
        VideoFormat::BGR => Layout::BGR,
        _ => return None,
    })
}

struct State {
    sink: FrameSink,
    format: VideoInfoRaw,
    sampler: Sampler,
    started: Instant,
    index: u64,
    got_frame: bool,
    outcome: Option<Outcome>,
}

fn format_params() -> Vec<u8> {
    let obj = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaType,
            Id,
            spa::param::format::MediaType::Video
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::MediaSubtype,
            Id,
            spa::param::format::MediaSubtype::Raw
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA,
            VideoFormat::xRGB,
            VideoFormat::ARGB,
            VideoFormat::xBGR,
            VideoFormat::ABGR,
            VideoFormat::RGB,
            VideoFormat::BGR,
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            spa::utils::Rectangle {
                width: 1920,
                height: 1080
            },
            spa::utils::Rectangle {
                width: 1,
                height: 1
            },
            spa::utils::Rectangle {
                width: 8192,
                height: 8192
            }
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            spa::utils::Fraction { num: 30, denom: 1 },
            spa::utils::Fraction { num: 0, denom: 1 },
            spa::utils::Fraction {
                num: 1000,
                denom: 1
            }
        ),
    );
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(obj),
    )
    .expect("the format request is well formed")
    .0
    .into_inner()
}

fn stream_node(fd: Option<OwnedFd>, node: u32, fps: f32, sink: &FrameSink) -> Result<Outcome> {
    let pw_err = |e: pw::Error| CaptureError::Device(format!("PipeWire: {e}"));
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(pw_err)?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(pw_err)?;
    let core = match fd {
        Some(fd) => context.connect_fd_rc(fd, None),
        None => context.connect_rc(None),
    }
    .map_err(pw_err)?;

    let state = Rc::new(RefCell::new(State {
        sink: sink.clone(),
        format: Default::default(),
        sampler: Sampler::new(fps),
        started: Instant::now(),
        index: 0,
        got_frame: false,
        outcome: None,
    }));

    let stream = pw::stream::StreamBox::new(
        &core,
        "duelnote-window",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )
    .map_err(pw_err)?;

    let on_quit = mainloop.clone();
    let _listener = stream
        .add_local_listener_with_user_data(state.clone())
        .state_changed(move |_, state, old, new| {
            log::debug!("window stream {old:?} -> {new:?}");
            if matches!(
                new,
                pw::stream::StreamState::Error(_) | pw::stream::StreamState::Unconnected
            ) {
                state.borrow_mut().outcome.get_or_insert(Outcome::Ended);
                on_quit.quit();
            }
        })
        .param_changed(|_, state, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            if let Err(e) = state.borrow_mut().format.parse(param) {
                log::warn!("could not read the window stream format: {e:?}");
            }
        })
        .process(|stream, state| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let mut st = state.borrow_mut();
            st.index += 1;
            let time = st.started.elapsed();
            if !st.sampler.wants(time) {
                st.got_frame = true;
                return;
            }
            let Some(layout) = layout(st.format.format()) else {
                return;
            };
            let (w, h) = (
                st.format.size().width as usize,
                st.format.size().height as usize,
            );
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else {
                return;
            };
            let chunk = data.chunk();
            let (offset, stride) = (chunk.offset() as usize, chunk.stride().max(0) as usize);
            let Some(bytes) = data.data() else { return };
            let Some(rgb) = bytes
                .get(offset..)
                .and_then(|b| packed_to_rgb(b, w, h, stride, layout))
            else {
                return;
            };
            st.got_frame = true;
            let frame = Frame {
                width: w as u32,
                height: h as u32,
                rgb: rgb.into(),
                time,
                index: st.index - 1,
            };
            if !st.sink.send(frame) {
                st.outcome.get_or_insert(Outcome::Stopped);
            }
        })
        .register()
        .map_err(pw_err)?;

    let values = format_params();
    let mut params = [Pod::from_bytes(&values).expect("a serialized pod parses")];
    stream
        .connect(
            spa::utils::Direction::Input,
            Some(node),
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .map_err(pw_err)?;

    // Checks for a stop request and for a share that never delivers.
    let watch_state = state.clone();
    let watch_loop = mainloop.clone();
    let timer = mainloop.loop_().add_timer(move |_| {
        let mut st = watch_state.borrow_mut();
        if st.sink.stopped() {
            st.outcome.get_or_insert(Outcome::Stopped);
        }
        if !st.got_frame && st.started.elapsed() > FIRST_FRAME_TIMEOUT {
            st.outcome.get_or_insert(Outcome::NoFrames);
        }
        if st.outcome.is_some() {
            watch_loop.quit();
        }
    });
    let tick = Duration::from_millis(250);
    timer
        .update_timer(Some(tick), Some(tick))
        .into_result()
        .map_err(|e| CaptureError::Device(e.to_string()))?;

    mainloop.run();
    let outcome = state.borrow_mut().outcome.take().unwrap_or(Outcome::Ended);
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a local PipeWire video node, without the portal. Run with
    /// DUELNOTE_PW_NODE=<id> cargo test -p duelnote-capture -- --ignored
    #[test]
    #[ignore = "needs a PipeWire video node"]
    fn reads_a_local_node() {
        let node: u32 = std::env::var("DUELNOTE_PW_NODE")
            .expect("set DUELNOTE_PW_NODE")
            .parse()
            .unwrap();
        let stream = FrameStream::spawn("pw-test", Delivery::DropWhenBusy, move |sink| {
            stream_node(None, node, 8., sink).map(|_| ())
        });
        let mut frames = 0;
        while let Some(event) = stream.recv_timeout(Duration::from_secs(8)) {
            if let crate::SourceEvent::Frame(f) = event {
                assert_eq!(f.rgb.len(), (f.width * f.height * 3) as usize);
                frames += 1;
                if frames == 1 {
                    let bar = |i: u32| f.pixel(f.width * (2 * i + 1) / 14, f.height / 4);
                    println!(
                        "first frame {}x{}, second bar {:?}, sixth bar {:?}",
                        f.width,
                        f.height,
                        bar(1),
                        bar(5)
                    );
                }
                if frames == 10 {
                    break;
                }
            } else {
                break;
            }
        }
        println!("{frames} frames");
        assert!(frames >= 10);
    }
}
