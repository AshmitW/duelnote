//! Footage replayer: feeds recordings through the same pipeline as a live
//! source and reports what came out. Recordings are listed in the git-ignored
//! `tools/local.toml`; nothing read from them is ever written into the repo.

mod hudicons;
mod vision;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

use duelnote_capture::{
    CardOptions, FileOptions, Frame, FrameStream, Pace, PhoneOptions, ServerFile, SourceEvent,
    WindowOptions, list_cards, play_file, start_card, start_phone, start_window,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Local {
    recordings: Recordings,
    phone: Option<Phone>,
}

#[derive(Deserialize)]
struct Phone {
    serial: Option<String>,
    display_id: Option<u32>,
}

#[derive(Deserialize)]
struct Recordings {
    dir: PathBuf,
    #[serde(default)]
    singles: Vec<String>,
    #[serde(default)]
    doubles: Vec<String>,
}

const USAGE: &str = "usage: duelnote-replay [singles|doubles|all|phone|<file>] [--fps N] [--realtime] \
[--start SECONDS] [--end SECONDS] [--save-every N] [--vision] [--battle] [--team A,B,..]\n\
--team: your saved team's species, as the app passes them, to match your own pictures against\n\
phone: watches the phone from tools/local.toml (view only) until --end SECONDS, default 10\n\
card[:N]: watches capture card N (default 0) until --end SECONDS, default 5\n\
window: shares a window through the system picker until --end SECONDS, default 20\n\
export:ID[:summary|:html]: prints a battle saved by --battle as a Showdown log, a summary or an HTML replay";

struct Args {
    target: String,
    fps: f32,
    pace: Pace,
    start: Duration,
    end: Option<Duration>,
    save_every: Option<u64>,
    hud_icons: bool,
    team: Vec<String>,
    vision: bool,
    battle: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        target: "all".into(),
        fps: duelnote_capture::DEFAULT_FPS,
        pace: Pace::Fastest,
        start: Duration::ZERO,
        end: None,
        save_every: None,
        hud_icons: false,
        team: Vec::new(),
        vision: false,
        battle: false,
    };
    let mut it = std::env::args().skip(1);
    let secs = |v: Option<String>| -> Result<Duration, String> {
        v.and_then(|s| s.parse::<f64>().ok())
            .map(Duration::from_secs_f64)
            .ok_or_else(|| USAGE.to_string())
    };
    while let Some(a) = it.next() {
        match a.as_str() {
            "--fps" => args.fps = it.next().and_then(|v| v.parse().ok()).ok_or(USAGE)?,
            "--realtime" => args.pace = Pace::RealTime,
            "--vision" => args.vision = true,
            "--hud-icons" => {
                args.vision = true;
                args.hud_icons = true;
            }
            "--battle" => {
                args.vision = true;
                args.battle = true;
            }
            "--start" => args.start = secs(it.next())?,
            "--team" => {
                let list = it.next().ok_or(USAGE)?;
                args.team = list.split(',').map(|s| s.trim().to_string()).collect();
            }
            "--end" => args.end = Some(secs(it.next())?),
            "--save-every" => {
                args.save_every = Some(it.next().and_then(|v| v.parse().ok()).ok_or(USAGE)?)
            }
            "-h" | "--help" => return Err(USAGE.into()),
            other if !other.starts_with('-') => args.target = other.into(),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(args)
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn local() -> Result<Local, String> {
    let config = workspace_root().join("tools/local.toml");
    let text = std::fs::read_to_string(&config).map_err(|_| {
        format!(
            "{} is missing; it lists the local recordings",
            config.display()
        )
    })?;
    toml::from_str(&text).map_err(|e| e.to_string())
}

fn files(target: &str) -> Result<Vec<PathBuf>, String> {
    if Path::new(target).is_file() {
        return Ok(vec![target.into()]);
    }
    let r = local()?.recordings;
    let names: Vec<&String> = match target {
        "singles" => r.singles.iter().collect(),
        "doubles" => r.doubles.iter().collect(),
        "all" => r.singles.iter().chain(&r.doubles).collect(),
        _ => return Err(format!("no file or set named {target}")),
    };
    Ok(names.into_iter().map(|n| r.dir.join(n)).collect())
}

/// Writes a frame as a binary PPM, which needs no image library.
fn save_ppm(frame: &Frame, path: &Path) -> std::io::Result<()> {
    let mut data = format!("P6\n{} {}\n255\n", frame.width, frame.height).into_bytes();
    data.extend_from_slice(&frame.rgb);
    std::fs::write(path, data)
}

fn replay(path: &Path, args: &Args) -> Result<(), String> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video")
        .to_string();
    let options = FileOptions {
        path: path.into(),
        fps: args.fps,
        pace: args.pace,
        start: args.start,
        end: args.end,
    };
    report(&name, play_file(options), args, None)
}

fn watch_phone(args: &Args) -> Result<(), String> {
    let phone = local()?
        .phone
        .ok_or("tools/local.toml has no [phone] section")?;
    let server = ServerFile::system().ok_or("no installed scrcpy server was found")?;
    println!(
        "phone: scrcpy server {} from {}",
        server.version,
        server.path.display()
    );
    let mut options = PhoneOptions::new(server);
    options.serial = phone.serial;
    options.display_id = phone.display_id;
    options.sample_fps = args.fps;
    let limit = args.end.unwrap_or(Duration::from_secs(10));
    report("phone", start_phone(options), args, Some(limit))
}

/// Window capture. The restore token is kept under target/ so a second run
/// can skip the portal's picker.
fn watch_window(args: &Args) -> Result<(), String> {
    let token_file = workspace_root().join("target/window-restore-token");
    let options = WindowOptions {
        restore_token: std::fs::read_to_string(&token_file).ok(),
        window_id: None,
        sample_fps: args.fps,
    };
    let limit = args.end.unwrap_or(Duration::from_secs(20));
    let stream = start_window(options);
    report_with("window", stream, args, Some(limit), |token| {
        let _ = std::fs::write(&token_file, token);
        println!("window: saved a restore token");
    })
}

fn watch_card(index: &str, args: &Args) -> Result<(), String> {
    let cards = list_cards().map_err(|e| e.to_string())?;
    for c in &cards {
        println!("card {}: {}", c.index, c.name);
    }
    let index = index.trim_start_matches(':').parse().unwrap_or(0);
    let options = CardOptions {
        index,
        sample_fps: args.fps,
    };
    let limit = args.end.unwrap_or(Duration::from_secs(5));
    report(
        &format!("card{index}"),
        start_card(options),
        args,
        Some(limit),
    )
}

fn report(
    name: &str,
    stream: FrameStream,
    args: &Args,
    wall_limit: Option<Duration>,
) -> Result<(), String> {
    report_with(name, stream, args, wall_limit, |_| {})
}

fn report_with(
    name: &str,
    stream: FrameStream,
    args: &Args,
    wall_limit: Option<Duration>,
    on_token: impl Fn(&str),
) -> Result<(), String> {
    let out_dir = workspace_root().join("target/replay-frames").join(name);
    if args.save_every.is_some() {
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    }
    let mut vision = match args.vision {
        true => Some(vision::VisionLog::new(
            &workspace_root().join("target/models"),
            args.battle,
        )?),
        false => None,
    };
    if !args.team.is_empty()
        && let Some(v) = vision.as_mut()
    {
        v.pipeline.set_own_species(args.team.clone());
    }
    if args.hud_icons
        && let Some(v) = vision.as_mut()
    {
        v.check_hud_icons(&workspace_root().join("target/icon-cache"));
    }
    let started = Instant::now();
    let mut count = 0u64;
    let mut first: Option<Duration> = None;
    let mut last = Duration::ZERO;
    let mut size = (0, 0);
    let mut decoded = 0;
    loop {
        if wall_limit.is_some_and(|l| started.elapsed() > l) {
            break;
        }
        // Live sources are polled so the time limit is honoured; a file can go
        // quiet for a long time while it decodes up to the start point.
        let event = match wall_limit {
            Some(_) => match stream.recv_timeout(Duration::from_millis(250)) {
                Some(event) => event,
                None => continue,
            },
            None => match stream.recv() {
                Some(event) => event,
                None => break,
            },
        };
        match event {
            SourceEvent::Frame(frame) => {
                first.get_or_insert(frame.time);
                last = frame.time;
                size = (frame.width, frame.height);
                decoded = frame.index + 1;
                if args.save_every.is_some_and(|n| count.is_multiple_of(n)) {
                    let file = out_dir.join(format!("{:07.2}.ppm", frame.time.as_secs_f64()));
                    save_ppm(&frame, &file).map_err(|e| e.to_string())?;
                }
                if let Some(v) = vision.as_mut() {
                    v.frame(&frame)?;
                }
                count += 1;
            }
            SourceEvent::RestoreToken(token) => on_token(&token),
            SourceEvent::Ended => break,
            SourceEvent::Failed(e) => return Err(format!("{name}: {e}")),
        }
    }
    let wall = started.elapsed();
    let span = last.saturating_sub(first.unwrap_or_default());
    println!(
        "{name}: {count} frames at {}x{} from {:.1}s to {:.1}s ({decoded} pictures decoded) in {:.1}s, {:.1}x real time",
        size.0,
        size.1,
        first.unwrap_or_default().as_secs_f64(),
        last.as_secs_f64(),
        wall.as_secs_f64(),
        span.as_secs_f64() / wall.as_secs_f64().max(0.001),
    );
    if let Some(mut v) = vision {
        println!("{}", v.summary());
    }
    Ok(())
}

fn export(what: &str) -> Result<(), String> {
    use duelnote_battle::{export, storage::Store};
    let (id, kind) = what.split_once(':').unwrap_or((what, "log"));
    let id: i64 = id.parse().map_err(|_| USAGE.to_string())?;
    let store = Store::open(&workspace_root().join("target/replay-frames/battles.db"))
        .map_err(|e| e.to_string())?;
    let events = store.events(id).map_err(|e| e.to_string())?;
    match kind {
        "summary" => print!("{}", export::summary(&events)),
        "html" => print!("{}", export::html_replay(&events, "You")),
        _ => print!("{}", export::showdown_log(&events, "You")),
    }
    Ok(())
}

fn main() -> ExitCode {
    let result = parse_args().and_then(|args| {
        if args.target == "phone" {
            return watch_phone(&args);
        }
        if args.target == "window" {
            return watch_window(&args);
        }
        if let Some(what) = args.target.strip_prefix("export:") {
            return export(what);
        }
        if let Some(index) = args.target.strip_prefix("card") {
            return watch_card(index, &args);
        }
        for path in files(&args.target)? {
            replay(&path, &args)?;
        }
        Ok(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
