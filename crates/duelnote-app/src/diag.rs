//! The diagnostic log: off unless turned on in Settings. It records what the
//! reader is doing (frame size, time per frame, what it found) to help with
//! bug reports, and never message text, names or teams.

use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Mutex,
};

static LOG: Mutex<Option<File>> = Mutex::new(None);

/// Where log files go.
pub fn folder() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("duelnote")
        .join("logs")
}

/// Starts or stops logging. Each day gets its own file.
pub fn set(on: bool) {
    let Ok(mut log) = LOG.lock() else { return };
    if !on {
        *log = None;
        return;
    }
    if log.is_some() {
        return;
    }
    let dir = folder();
    let _ = std::fs::create_dir_all(&dir);
    let day = jiff::Timestamp::now().strftime("%Y-%m-%d").to_string();
    *log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("duelnote-{day}.log")))
        .ok();
    drop(log);
    line(&format!(
        "log started: Duelnote {} on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
}

/// Adds a line with the time, when logging is on.
pub fn line(text: &str) {
    if let Ok(mut log) = LOG.lock()
        && let Some(f) = log.as_mut()
    {
        let time = jiff::Timestamp::now().strftime("%H:%M:%S UTC");
        let _ = writeln!(f, "{time} {text}");
    }
}
