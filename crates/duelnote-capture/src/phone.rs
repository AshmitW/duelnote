//! A view-only scrcpy session: Duelnote starts the scrcpy server on the phone
//! with control, audio and every input path turned off, and reads only the
//! H.264 video stream. It runs alongside any other scrcpy session.
//!
//! Protocol: scrcpy's `doc/develop.md`. The server and this client must be
//! the exact same version, so the server file always comes with its version.

use std::{
    io::{ErrorKind, Read},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

use crate::{
    CaptureError, Result,
    h264::{H264Decoder, Packet},
    pipeline::{Delivery, FrameSink, FrameStream, Sampler},
};

const DEVICE_PATH: &str = "/data/local/tmp/duelnote-scrcpy-server.jar";
const CODEC_H264: u32 = 0x6832_3634;
const SESSION_FLAG: u64 = 1 << 63;
const CONFIG_FLAG: u64 = 1 << 62;
const PTS_MASK: u64 = (1 << 61) - 1;

/// A scrcpy server file and the exact version it was built as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerFile {
    pub path: PathBuf,
    pub version: String,
}

/// The scrcpy server version Duelnote bundles and is tested against.
pub const BUNDLED_SCRCPY: &str = "5.0.1";

impl ServerFile {
    /// The server shipped with Duelnote, in `dir` (see tools/fetch-bundled.py).
    pub fn bundled(dir: &Path) -> Option<Self> {
        let path = dir.join("scrcpy-server");
        path.is_file().then(|| Self {
            path,
            version: BUNDLED_SCRCPY.into(),
        })
    }

    /// The server that comes with an installed scrcpy, with its version
    /// taken from `scrcpy --version`. A fallback for development.
    pub fn system() -> Option<Self> {
        let path = [
            "/usr/share/scrcpy/scrcpy-server",
            "/usr/local/share/scrcpy/scrcpy-server",
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())?;
        let mut cmd = Command::new("scrcpy");
        quiet(&mut cmd);
        let out = cmd.arg("--version").output().ok()?;
        let version = parse_scrcpy_version(&String::from_utf8_lossy(&out.stdout))?;
        Some(Self { path, version })
    }
}

/// Keeps a program started from the windowed app from opening a console
/// window of its own on Windows.
pub fn quiet(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Finds adb: on the PATH, then where Android's tools usually get installed.
/// Duelnote doesn't ship adb; the user installs Google's platform-tools.
pub fn find_adb() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default();
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut usual: Vec<PathBuf> = Vec::new();
    if let Some(home) = &home {
        usual.push(home.join("platform-tools"));
        usual.push(home.join("Android/Sdk/platform-tools"));
        usual.push(home.join("Library/Android/sdk/platform-tools"));
        usual.push(home.join("Downloads/platform-tools"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        usual.push(PathBuf::from(local).join("Android/Sdk/platform-tools"));
    }
    if cfg!(windows) {
        usual.push(PathBuf::from("C:/platform-tools"));
        usual.push(PathBuf::from("C:/adb"));
    } else {
        usual.push(PathBuf::from("/opt/homebrew/bin"));
        usual.push(PathBuf::from("/usr/local/bin"));
    }
    on_path
        .into_iter()
        .chain(usual)
        .map(|dir| dir.join(exe))
        .find(|p| p.is_file())
}

fn parse_scrcpy_version(text: &str) -> Option<String> {
    let first = text.lines().next()?;
    let v = first.strip_prefix("scrcpy ")?.split_whitespace().next()?;
    v.chars().next()?.is_ascii_digit().then(|| v.to_string())
}

#[derive(Clone, Debug)]
pub struct PhoneOptions {
    /// `adb` to use; looked for with [`find_adb`] when `None`.
    pub adb: Option<PathBuf>,
    /// Device serial or `host:port`; the only connected device when `None`.
    pub serial: Option<String>,
    pub server: ServerFile,
    /// scrcpy's logical display id (not the 64-bit physical id).
    pub display_id: Option<u32>,
    /// Frames a second the phone encodes. Analysis samples fewer.
    pub max_fps: u32,
    pub bit_rate: u32,
    /// Frames a second handed to analysis.
    pub sample_fps: f32,
}

impl PhoneOptions {
    pub fn new(server: ServerFile) -> Self {
        Self {
            adb: None,
            serial: None,
            server,
            display_id: None,
            max_fps: 30,
            bit_rate: 8_000_000,
            sample_fps: crate::DEFAULT_FPS,
        }
    }

    fn adb(&self) -> Command {
        let adb = self.adb.clone().or_else(find_adb);
        let mut cmd = Command::new(adb.as_deref().unwrap_or(Path::new("adb")));
        quiet(&mut cmd);
        if let Some(serial) = &self.serial {
            cmd.args(["-s", serial]);
        }
        cmd
    }

    /// The arguments the server starts with. Everything that could touch the
    /// phone (control, audio, waking it, clipboard) is off.
    fn server_args(&self, scid: u32) -> Vec<String> {
        let mut args = vec![
            format!("CLASSPATH={DEVICE_PATH}"),
            "app_process".into(),
            "/".into(),
            "com.genymobile.scrcpy.Server".into(),
            self.server.version.clone(),
            format!("scid={scid:08x}"),
            "log_level=info".into(),
            "tunnel_forward=true".into(),
            "audio=false".into(),
            "control=false".into(),
            "video_codec=h264".into(),
            format!("max_fps={}", self.max_fps),
            format!("video_bit_rate={}", self.bit_rate),
            "stay_awake=false".into(),
            "power_on=false".into(),
            "clipboard_autosync=false".into(),
            "send_device_meta=false".into(),
            "cleanup=true".into(),
        ];
        if let Some(id) = self.display_id {
            args.push(format!("display_id={id}"));
        }
        args
    }
}

fn new_scid() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    (nanos ^ std::process::id().rotate_left(16)) & 0x7fff_ffff
}

fn run(mut cmd: Command, what: &str) -> Result<String> {
    let out = cmd.output().map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            CaptureError::Device(
                "adb was not found. Install Android platform-tools or choose adb in settings"
                    .into(),
            )
        } else {
            CaptureError::Device(format!("{what}: {e}"))
        }
    })?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(CaptureError::Device(format!("{what}: {msg}")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Removes the port forward and stops the server when the session ends.
struct Session {
    options: PhoneOptions,
    port: u16,
    server: Child,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        let mut cmd = self.options.adb();
        cmd.args(["forward", "--remove", &format!("tcp:{}", self.port)]);
        let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

fn free_port() -> Result<u16> {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(l.local_addr()?.port())
}

/// Connects once the server is listening. A forward tunnel accepts the TCP
/// connection even when nothing is listening on the phone, so the server's
/// dummy byte is what proves it is there.
fn connect(port: u16, server: &mut Child, deadline: Duration) -> Result<TcpStream> {
    let start = Instant::now();
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    loop {
        if let Ok(Some(status)) = server.try_wait() {
            let mut out = String::new();
            if let Some(mut o) = server.stdout.take() {
                let _ = o.read_to_string(&mut out);
            }
            return Err(CaptureError::Device(format!(
                "the scrcpy server stopped ({status}): {}",
                out.lines()
                    .filter(|l| l.contains("ERROR") || l.contains("rror"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )));
        }
        if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) {
            s.set_read_timeout(Some(Duration::from_millis(500)))?;
            let mut dummy = [0u8; 1];
            if matches!(s.read(&mut dummy), Ok(1)) {
                return Ok(s);
            }
        }
        if start.elapsed() > deadline {
            return Err(CaptureError::Device(
                "the phone did not start streaming in time".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Reads exactly `buf.len()` bytes, checking for a stop request while waiting.
fn read_full(s: &mut TcpStream, buf: &mut [u8], sink: &FrameSink) -> Result<bool> {
    let mut at = 0;
    while at < buf.len() {
        if sink.stopped() {
            return Ok(false);
        }
        match s.read(&mut buf[at..]) {
            Ok(0) => return Err(CaptureError::Device("the phone stopped streaming".into())),
            Ok(n) => at += n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(true)
}

/// One message on the video socket.
#[derive(Debug, PartialEq, Eq)]
enum Header {
    Session {
        width: u32,
        height: u32,
    },
    Media {
        config: bool,
        pts: Duration,
        size: usize,
    },
}

fn parse_header(h: &[u8; 12]) -> Header {
    let first = u64::from_be_bytes(h[..8].try_into().unwrap());
    let last = u32::from_be_bytes(h[8..].try_into().unwrap());
    if first & SESSION_FLAG != 0 {
        Header::Session {
            width: (first & 0xffff_ffff) as u32,
            height: last,
        }
    } else {
        Header::Media {
            config: first & CONFIG_FLAG != 0,
            pts: Duration::from_micros(first & PTS_MASK),
            size: last as usize,
        }
    }
}

/// Starts a view-only session and streams sampled frames from the phone.
pub fn start_phone(options: PhoneOptions) -> FrameStream {
    FrameStream::spawn("duelnote-phone", Delivery::DropWhenBusy, move |sink| {
        let mut push = options.adb();
        push.args(["push", &options.server.path.to_string_lossy(), DEVICE_PATH]);
        run(push, "could not copy the scrcpy server to the phone")?;

        let scid = new_scid();
        let port = free_port()?;
        let mut forward = options.adb();
        forward.args([
            "forward",
            &format!("tcp:{port}"),
            &format!("localabstract:scrcpy_{scid:08x}"),
        ]);
        run(forward, "could not open the adb tunnel")?;

        let mut shell = options.adb();
        shell.arg("shell").args(options.server_args(scid));
        let server = shell
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut session = Session {
            options: options.clone(),
            port,
            server,
        };

        let mut stream = connect(port, &mut session.server, Duration::from_secs(10))?;
        let mut codec = [0u8; 4];
        if !read_full(&mut stream, &mut codec, sink)? {
            return Ok(());
        }
        if u32::from_be_bytes(codec) != CODEC_H264 {
            return Err(CaptureError::UnsupportedCodec(format!(
                "{:08x}",
                u32::from_be_bytes(codec)
            )));
        }

        let mut decoder = H264Decoder::new()?;
        let mut sampler = Sampler::new(options.sample_fps);
        let mut pending_config: Vec<u8> = Vec::new();
        // The phone stamps pictures with its uptime; frames count from the first one.
        let mut first_pts: Option<Duration> = None;
        let mut header = [0u8; 12];
        let mut payload = Vec::new();
        loop {
            if !read_full(&mut stream, &mut header, sink)? {
                return Ok(());
            }
            match parse_header(&header) {
                Header::Session { width, height } => {
                    log::info!("phone stream is {width}x{height}");
                }
                Header::Media { config, pts, size } => {
                    payload.resize(size, 0);
                    if !read_full(&mut stream, &mut payload, sink)? {
                        return Ok(());
                    }
                    if config {
                        // Parameter sets go in front of the next picture.
                        pending_config = payload.clone();
                        continue;
                    }
                    let pts = pts.saturating_sub(*first_pts.get_or_insert(pts));
                    let mut data = std::mem::take(&mut pending_config);
                    data.extend_from_slice(&payload);
                    let want = sampler.wants(pts);
                    if let Some(frame) = decoder.decode(&Packet { time: pts, data }, want)?
                        && !sink.send(frame)
                    {
                        return Ok(());
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_session_headers() {
        let mut h = [0u8; 12];
        h[0] = 0x80;
        h[4..8].copy_from_slice(&2992u32.to_be_bytes());
        h[8..].copy_from_slice(&1224u32.to_be_bytes());
        assert_eq!(
            parse_header(&h),
            Header::Session {
                width: 2992,
                height: 1224
            }
        );
    }

    #[test]
    fn reads_media_headers() {
        let mut h = [0u8; 12];
        let first = CONFIG_FLAG | 1_500_000;
        h[..8].copy_from_slice(&first.to_be_bytes());
        h[8..].copy_from_slice(&42u32.to_be_bytes());
        assert_eq!(
            parse_header(&h),
            Header::Media {
                config: true,
                pts: Duration::from_millis(1500),
                size: 42
            }
        );
        let key = (1u64 << 61) | 7;
        h[..8].copy_from_slice(&key.to_be_bytes());
        assert_eq!(
            parse_header(&h),
            Header::Media {
                config: false,
                pts: Duration::from_micros(7),
                size: 42
            }
        );
    }

    #[test]
    fn server_never_gets_control() {
        let o = PhoneOptions::new(ServerFile {
            path: "s".into(),
            version: "5.0.1".into(),
        });
        let args = o.server_args(0x1234);
        for needed in [
            "control=false",
            "audio=false",
            "power_on=false",
            "stay_awake=false",
            "scid=00001234",
        ] {
            assert!(args.iter().any(|a| a == needed), "missing {needed}");
        }
        assert_eq!(args[4], "5.0.1");
    }

    #[test]
    fn parses_scrcpy_version() {
        assert_eq!(
            parse_scrcpy_version("scrcpy 5.0.1 <https://github.com/Genymobile/scrcpy>\n"),
            Some("5.0.1".into())
        );
        assert_eq!(parse_scrcpy_version("something else"), None);
    }
}
