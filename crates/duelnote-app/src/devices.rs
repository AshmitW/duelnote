//! The devices a source can watch: phones adb sees and capture cards, and
//! scrcpy, the screen viewer opened for a phone.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use duelnote_battle::storage::Store;
use duelnote_ui::model::{DeviceRow, Link, Quality};

use crate::live::{Paths, keys};

/// A phone adb can see.
#[derive(Clone, Debug, PartialEq)]
pub struct Phone {
    pub serial: String,
    /// The phone's own name for itself, such as "motorola razr ultra 60".
    pub name: String,
    pub wireless: bool,
}

impl Phone {
    pub fn row(&self, chosen: bool) -> DeviceRow {
        DeviceRow {
            id: self.serial.clone(),
            name: self.name.clone(),
            detail: if self.wireless {
                format!("Wireless, {}", address(&self.serial))
            } else {
                "USB".into()
            },
            link: if self.wireless {
                Link::Wireless
            } else {
                Link::Usb
            },
            chosen,
        }
    }
}

/// "192.168.1.7:5555" reads as "192.168.1.7"; an mDNS name stays as it is.
fn address(serial: &str) -> &str {
    serial.rsplit_once(':').map_or(serial, |(host, _)| host)
}

/// Wireless debugging shows as `host:port`, or as an mDNS service name when
/// the phone was paired by QR code.
fn is_wireless(serial: &str) -> bool {
    serial.contains(':') || serial.contains("._adb-tls-connect.")
}

/// `adb devices -l` lines as (serial, model field), online devices only.
fn parse_devices(text: &str) -> Vec<(String, Option<String>)> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let serial = words.next()?;
            if words.next()? != "device" {
                return None;
            }
            let model = words
                .find_map(|w| w.strip_prefix("model:"))
                .map(|m| m.replace('_', " "));
            Some((serial.to_string(), model))
        })
        .collect()
}

/// Phone names, looked up once per serial: asking the phone takes a moment.
static NAMES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn phone_name(adb: &Path, serial: &str, model: Option<String>) -> String {
    if let Some(name) = NAMES
        .lock()
        .ok()
        .and_then(|n| n.as_ref().and_then(|n| n.get(serial).cloned()))
    {
        return name;
    }
    let prop = |key: &str| {
        let mut cmd = Command::new(adb);
        duelnote_capture::quiet(&mut cmd);
        cmd.args(["-s", serial, "shell", "getprop", key])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let name = prop("ro.product.marketname")
        .or_else(|| prop("ro.product.model"))
        .or(model)
        .map(|n| capitalised(&n))
        .unwrap_or_else(|| "Android phone".into());
    if let Ok(mut names) = NAMES.lock() {
        names
            .get_or_insert_with(HashMap::new)
            .insert(serial.to_string(), name.clone());
    }
    name
}

/// Some makers give the name all in lower case ("motorola razr 60 ultra");
/// those get capital initials. Names with any capitals are kept as they are.
fn capitalised(name: &str) -> String {
    if name.chars().any(char::is_uppercase) {
        return name.to_string();
    }
    name.split(' ')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        })
        .collect::<Vec<String>>()
        .join(" ")
}

/// The phones adb can see right now.
pub fn phones(adb: &Path) -> Vec<Phone> {
    let mut cmd = Command::new(adb);
    duelnote_capture::quiet(&mut cmd);
    let Ok(out) = cmd.args(["devices", "-l"]).output() else {
        return Vec::new();
    };
    parse_devices(&String::from_utf8_lossy(&out.stdout))
        .into_iter()
        .map(|(serial, model)| Phone {
            name: phone_name(adb, &serial, model),
            wireless: is_wireless(&serial),
            serial,
        })
        .collect()
}

/// Of the phones seen, the one to watch: the one chosen in Settings while
/// it's connected, else the address that worked last, else the first.
pub fn chosen_phone<'a>(
    phones: &'a [Phone],
    chosen: Option<&str>,
    last: Option<&str>,
) -> Option<&'a Phone> {
    let by = |s: Option<&str>| s.and_then(|s| phones.iter().find(|p| p.serial == s));
    by(chosen).or_else(|| by(last)).or_else(|| phones.first())
}

/// The capture card to read: the chosen one, else the first.
pub fn chosen_card(store: Option<&Store>) -> u32 {
    store
        .and_then(|s| s.setting(keys::DEVICE).ok().flatten())
        .and_then(|d| d.strip_prefix("card:").and_then(|i| i.parse().ok()))
        .unwrap_or(0)
}

/// The phones and cards seen lately, kept fresh by a background thread so
/// the interface never waits on adb.
#[derive(Clone, Default)]
pub struct Seen {
    pub phones: Arc<Mutex<Vec<Phone>>>,
    pub cards: Arc<Mutex<Vec<(u32, String)>>>,
    /// Look for cards too; only while the source is a capture card.
    pub cards_wanted: Arc<Mutex<bool>>,
}

impl Seen {
    /// Starts looking every two seconds.
    pub fn start(paths: Paths) -> Self {
        let seen = Seen::default();
        let s = seen.clone();
        thread::Builder::new()
            .name("duelnote-devices".into())
            .spawn(move || {
                loop {
                    let phones = paths.adb().map(|a| phones(&a)).unwrap_or_default();
                    if let Ok(mut p) = s.phones.lock() {
                        *p = phones;
                    }
                    if s.cards_wanted.lock().is_ok_and(|w| *w) {
                        let cards = duelnote_capture::list_cards()
                            .map(|c| c.into_iter().map(|c| (c.index, c.name)).collect())
                            .unwrap_or_default();
                        if let Ok(mut c) = s.cards.lock() {
                            *c = cards;
                        }
                    }
                    thread::sleep(Duration::from_secs(2));
                }
            })
            .expect("device thread");
        seen
    }
}

/// A quality kept in the store as "size,fps,mbps".
pub fn quality(store: &Store, wireless: bool) -> Quality {
    let key = if wireless {
        keys::VIEWER_WIRELESS
    } else {
        keys::VIEWER_USB
    };
    let default = if wireless {
        Quality::WIRELESS
    } else {
        Quality::USB
    };
    store
        .setting(key)
        .ok()
        .flatten()
        .and_then(|v| {
            let mut n = v.split(',').map(|n| n.parse::<u32>().ok());
            Some(Quality {
                size: n.next()??,
                fps: n.next()??,
                mbps: n.next()??,
            })
        })
        .unwrap_or(default)
}

pub fn quality_value(q: Quality) -> String {
    format!("{},{},{}", q.size, q.fps, q.mbps)
}

/// The scrcpy arguments for watching `serial` at `q`.
pub fn viewer_args(serial: &str, name: &str, q: Quality) -> Vec<String> {
    vec![
        format!("--serial={serial}"),
        format!("--max-size={}", q.size),
        format!("--max-fps={}", q.fps),
        format!("--video-bit-rate={}M", q.mbps),
        format!("--window-title=Duelnote screen viewer: {name}"),
    ]
}

/// Opens scrcpy for the phone. It runs on its own; closing it is up to you.
pub fn open_viewer(
    paths: &Paths,
    adb: &Path,
    phone: &Phone,
    q: Quality,
    running: &mut Option<Child>,
) -> Result<(), String> {
    if let Some(child) = running.as_mut()
        && child.try_wait().ok().flatten().is_none()
    {
        return Err("The screen viewer is already open".into());
    }
    let program: PathBuf = paths
        .viewer()
        .ok_or("The screen viewer is missing: reinstall Duelnote")?;
    let mut cmd = Command::new(program);
    duelnote_capture::quiet(&mut cmd);
    cmd.env("ADB", adb)
        .args(viewer_args(&phone.serial, &phone.name, q));
    // The same server version Duelnote reads with.
    if let Some(server) = paths.server.as_ref().map(|d| d.join("scrcpy-server")) {
        cmd.env("SCRCPY_SERVER_PATH", server);
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("The screen viewer wouldn't start: {e}"))?;
    *running = Some(child);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_adb_devices() {
        let text = "List of devices attached\n\
            ZY22ABC device usb:1-1 product:x model:razr_ultra_60 device:y transport_id:1\n\
            192.168.1.7:5555 device product:x model:razr_ultra_60 device:y transport_id:2\n\
            OFFLINE1 offline transport_id:3\n\
            NEW1 unauthorized usb:1-2 transport_id:4\n";
        let found = parse_devices(text);
        assert_eq!(
            found,
            [
                ("ZY22ABC".to_string(), Some("razr ultra 60".to_string())),
                (
                    "192.168.1.7:5555".to_string(),
                    Some("razr ultra 60".to_string())
                ),
            ]
        );
        assert!(is_wireless("192.168.1.7:5555"));
        assert!(is_wireless("adb-ZY22-abc._adb-tls-connect._tcp"));
        assert!(!is_wireless("ZY22ABC"));
        assert_eq!(address("192.168.1.7:5555"), "192.168.1.7");
        assert_eq!(
            capitalised("motorola razr 60 ultra"),
            "Motorola Razr 60 Ultra"
        );
        assert_eq!(capitalised("Galaxy S24 Ultra"), "Galaxy S24 Ultra");
    }

    #[test]
    fn the_chosen_phone_wins_while_connected() {
        let p = |s: &str| Phone {
            serial: s.into(),
            name: "phone".into(),
            wireless: is_wireless(s),
        };
        let phones = [p("USB1"), p("10.0.0.2:5555")];
        let pick = |c, l| chosen_phone(&phones, c, l).map(|p| p.serial.as_str());
        assert_eq!(pick(Some("10.0.0.2:5555"), None), Some("10.0.0.2:5555"));
        assert_eq!(
            pick(Some("GONE"), Some("10.0.0.2:5555")),
            Some("10.0.0.2:5555")
        );
        assert_eq!(pick(None, None), Some("USB1"));
        assert_eq!(chosen_phone(&[], Some("USB1"), None), None);
    }

    #[test]
    fn viewer_arguments_follow_the_quality() {
        let args = viewer_args("USB1", "razr", Quality::WIRELESS);
        assert!(args.contains(&"--max-size=1920".to_string()));
        assert!(args.contains(&"--max-fps=30".to_string()));
        assert!(args.contains(&"--video-bit-rate=8M".to_string()));
        assert!(args.contains(&"--serial=USB1".to_string()));
    }
}
