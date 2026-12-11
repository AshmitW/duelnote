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

/// Adds a line with the time, when logging is on. The home folder is
/// written as `~`, as its path names the user.
pub fn line(text: &str) {
    if let Ok(mut log) = LOG.lock()
        && let Some(f) = log.as_mut()
    {
        let time = jiff::Timestamp::now().strftime("%H:%M:%S UTC");
        let text = match dirs::home_dir().and_then(|h| h.to_str().map(str::to_string)) {
            Some(home) if !home.is_empty() => text.replace(&home, "~"),
            _ => text.to_string(),
        };
        let _ = writeln!(f, "{time} {text}");
    }
}

/// A problem: printed for the terminal and logged.
pub fn warn(text: &str) {
    eprintln!("{text}");
    line(&format!("problem: {text}"));
}

/// Which kind of action a value is, from its Debug form without its fields:
/// `Create { name: .. }` becomes `Create`. Fields can hold pasted teams or
/// typed text, which stay out of the log.
pub fn kind(value: &impl std::fmt::Debug) -> String {
    let text = format!("{value:?}");
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// A battle event for the log: species, moves and items stay; trainers,
/// nicknames and unparsed message text are replaced.
pub fn event(event: &duelnote_battle::event::Event) -> String {
    use std::sync::LazyLock;
    static TRAINER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(trainer|opponent): (Some\()?"(?:[^"\\]|\\.)*""#).unwrap()
    });
    static MON: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(side: \w+, name|\bmon): "((?:[^"\\]|\\.)*)""#).unwrap()
    });
    static MONS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"mons: \[([^\]]*)\]"#).unwrap());
    static QUOTED: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap());
    static UNKNOWN: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"Unknown\("(?:[^"\\]|\\.)*"\)"#).unwrap());
    let mon = |name: &str| match duelnote_battle::names::species(name) {
        Some(s) => format!("\"{s}\""),
        None => "<nickname>".to_string(),
    };
    let text = format!("turn {} {:?}", event.turn, event.kind);
    let text = UNKNOWN.replace_all(&text, "Unknown(<text>)");
    let text = TRAINER.replace_all(&text, "$1: $2<trainer>");
    let text = MON.replace_all(&text, |c: &regex::Captures| {
        format!("{}: {}", &c[1], mon(&c[2]))
    });
    MONS.replace_all(&text, |c: &regex::Captures| {
        let list = QUOTED.replace_all(&c[1], |q: &regex::Captures| mon(&q[1]));
        format!("mons: [{list}]")
    })
    .into_owned()
}

/// Logs `text` under `key` only when it differs from the last one logged
/// under that key, for readings that repeat every frame.
pub fn changed(key: &str, text: &str) {
    use std::{collections::HashMap, sync::LazyLock};
    static LAST: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);
    if let Ok(mut last) = LAST.lock()
        && last.get(key).is_none_or(|l| l != text)
    {
        last.insert(key.to_string(), text.to_string());
        line(text);
    }
}

#[cfg(test)]
mod tests {
    use duelnote_battle::{
        event::{Event, EventKind, Side},
        message::{Message, Mon},
    };

    fn at(kind: EventKind) -> Event {
        Event {
            turn: 3,
            time_ms: 0,
            side: None,
            kind,
            raw: None,
            confidence: 1.,
            hp_before: None,
            hp_after: None,
        }
    }

    #[test]
    fn events_keep_species_and_moves_but_not_names() {
        let used = at(EventKind::Message(Message::UsedMove {
            mon: Mon {
                side: Side::Opponent,
                name: "Sparky".into(),
            },
            name: "Thunderbolt".into(),
        }));
        let line = super::event(&used);
        assert!(
            line.contains("<nickname>") && line.contains("Thunderbolt"),
            "{line}"
        );
        assert!(!line.contains("Sparky"), "{line}");

        let out = at(EventKind::Message(Message::SentOut {
            side: Side::Opponent,
            trainer: Some("Teo".into()),
            mons: vec!["Garchomp".into(), "Sparky".into()],
        }));
        let line = super::event(&out);
        assert!(
            line.contains("<trainer>") && line.contains("\"Garchomp\""),
            "{line}"
        );
        assert!(!line.contains("Teo") && !line.contains("Sparky"), "{line}");

        let unknown = at(EventKind::Message(Message::Unknown(
            "Teo is cheering!".into(),
        )));
        assert!(!super::event(&unknown).contains("Teo"));
    }
}
