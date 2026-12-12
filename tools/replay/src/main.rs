//! Footage replayer: feeds recordings through the same pipeline as a live
//! source and reports what came out. Recordings are listed in the git-ignored
//! `tools/local.toml`; nothing read from them is ever written into the repo.

mod ffdecode;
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
[--start SECONDS] [--end SECONDS] [--save-every N] [--vision] [--battle] [--saved] [--team A,B,..] [--app-decoder] [--compare-decoders]\n\
Files are decoded with ffmpeg on every core when it gives the app's exact frames;\n\
--app-decoder uses the app's own decoder instead, --compare-decoders checks they agree\n\
Several recordings with --vision run side by side, one process each, and print in order.\n\
--battle: keeps each recording's battles in target/replay-frames/NAME.db (fresh each run) and, for a\n\
whole recording, what was read in NAME.observations.json\n\
--saved: rebuilds the battles from those saved readings in seconds, without the video; for changes\n\
to the battle logic only (a change to reading needs a full --battle run)\n\
--team: your saved team's species, as the app passes them, to match your own pictures against\n\
phone: watches the phone from tools/local.toml (view only) until --end SECONDS, default 10\n\
card[:N]: watches capture card N (default 0) until --end SECONDS, default 5\n\
window: shares a window through the system picker until --end SECONDS, default 20\n\
export:NAME:ID[:summary|:html]: prints a battle saved by --battle as a Showdown log, a summary or an HTML replay";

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
    saved: bool,
    app_decoder: bool,
    compare_decoders: bool,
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
        saved: false,
        app_decoder: false,
        compare_decoders: false,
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
            "--saved" => args.saved = true,
            "--app-decoder" => args.app_decoder = true,
            "--compare-decoders" => args.compare_decoders = true,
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
    if args.saved {
        let dir = workspace_root().join("target/replay-frames");
        let db = fresh_db(&name)?;
        println!("{name}: from saved readings");
        return vision::replay_saved(&dir.join(format!("{name}.observations.json")), &db);
    }
    let options = FileOptions {
        path: path.into(),
        fps: args.fps,
        pace: args.pace,
        start: args.start,
        end: args.end,
    };
    let stream = if args.pace == Pace::Fastest && !args.app_decoder && ffdecode::usable(path) {
        ffdecode::play(options)
    } else {
        play_file(options)
    };
    report(&name, stream, args, None)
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
        tap: None,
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
            &fresh_db(name)?,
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
        // Only a whole recording, so the saved readings always cover it all.
        if args.battle && args.start.is_zero() && args.end.is_none() {
            let file = workspace_root()
                .join("target/replay-frames")
                .join(format!("{name}.observations.json"));
            v.save_observations(&file)?;
        }
    }
    Ok(())
}

/// A recording's own battle database, emptied, so runs side by side don't
/// share one and each starts clean.
fn fresh_db(name: &str) -> Result<PathBuf, String> {
    let dir = workspace_root().join("target/replay-frames");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let db = dir.join(format!("{name}.db"));
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", db.display()));
    }
    Ok(db)
}

/// Runs each recording in its own process at once, then prints their
/// outputs in order. Each writes to a file, so none waits on a full pipe.
fn side_by_side(paths: &[PathBuf], target: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = workspace_root().join("target/replay-frames");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let rest: Vec<String> = std::env::args().skip(1).filter(|a| a != target).collect();
    let mut running = Vec::new();
    for p in paths {
        let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
        let out = dir.join(format!("{name}.out"));
        let file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        let err = file.try_clone().map_err(|e| e.to_string())?;
        let child = std::process::Command::new(&exe)
            .arg(p)
            .args(&rest)
            .stdout(file)
            .stderr(err)
            .spawn()
            .map_err(|e| e.to_string())?;
        running.push((child, out));
    }
    let mut failed = false;
    for (mut child, out) in running {
        let ok = child.wait().map_err(|e| e.to_string())?.success();
        failed |= !ok;
        print!("{}", std::fs::read_to_string(&out).unwrap_or_default());
        let _ = std::fs::remove_file(&out);
    }
    match failed {
        true => Err("a recording failed (see above)".into()),
        false => Ok(()),
    }
}

fn export(what: &str) -> Result<(), String> {
    use duelnote_battle::{export, storage::Store};
    let mut parts = what.split(':');
    let (name, id, kind) = (parts.next(), parts.next(), parts.next().unwrap_or("log"));
    let name = name.ok_or(USAGE)?;
    let id: i64 = id.and_then(|i| i.parse().ok()).ok_or(USAGE)?;
    let db = workspace_root()
        .join("target/replay-frames")
        .join(format!("{name}.db"));
    let store = Store::open(&db).map_err(|e| e.to_string())?;
    let events = store.events(id).map_err(|e| e.to_string())?;
    match kind {
        "summary" => print!("{}", export::summary(&events)),
        "html" => print!("{}", export::html_replay(&events, "You")),
        _ => print!("{}", export::showdown_log(&events, "You")),
    }
    Ok(())
}

/// GPU builds read with CUDA and cuDNN, loaded from `target/gpu` and the
/// CUDA toolkit: restarts once with those on the library path. When they
/// can't be loaded the reader carries on with the processor.
#[cfg(feature = "gpu")]
fn with_gpu_libraries() {
    use std::os::unix::process::CommandExt;
    if std::env::var_os("DUELNOTE_GPU_LIBS").is_some() {
        return;
    }
    let cudnn = std::fs::read_dir(workspace_root().join("target/gpu"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("lib"))
        .find(|p| p.is_dir());
    let mut dirs: Vec<PathBuf> = cudnn.into_iter().collect();
    dirs.push("/usr/local/cuda/lib64".into());
    if let Some(old) = std::env::var_os("LD_LIBRARY_PATH") {
        dirs.extend(std::env::split_paths(&old));
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let err = std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(
            "LD_LIBRARY_PATH",
            std::env::join_paths(dirs).unwrap_or_default(),
        )
        .env("DUELNOTE_GPU_LIBS", "1")
        .exec();
    eprintln!("couldn't restart with the GPU libraries: {err}");
}

fn main() -> ExitCode {
    #[cfg(feature = "gpu")]
    with_gpu_libraries();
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
        let paths = files(&args.target)?;
        if args.compare_decoders {
            return paths.iter().try_for_each(|p| ffdecode::compare(p));
        }
        if paths.len() > 1 && args.vision && !args.saved {
            return side_by_side(&paths, &args.target);
        }
        for path in paths {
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
