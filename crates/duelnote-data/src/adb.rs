//! Google's platform-tools, downloaded on the user's request so Duelnote can
//! use adb without the user installing it. Only adb and the files it needs are
//! kept, in Duelnote's own folder; nothing else on the system changes.

use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// The pinned platform-tools release.
pub const VERSION: &str = "r37.0.4";

/// Google's terms for the download, shown before it starts.
pub const TERMS: &str = "https://developer.android.com/studio/terms";

/// One system's archive and the files taken from it.
#[derive(Debug, Clone, Copy)]
pub struct Archive {
    pub url: &'static str,
    pub sha256: &'static str,
    /// Download size in bytes, for the button.
    pub size: u64,
    files: &'static [&'static str],
}

const WINDOWS: Archive = Archive {
    url: "https://dl.google.com/android/repository/platform-tools_r37.0.4-win.zip",
    sha256: "03970b47fa3fa4115287c1ed1a47226bbee4d7af467abf42b31ddcdbac02722a",
    size: 8_186_951,
    files: &["adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll", "NOTICE.txt"],
};
const MACOS: Archive = Archive {
    url: "https://dl.google.com/android/repository/platform-tools_r37.0.4-darwin.zip",
    sha256: "afc79bd65189cd57bbd55ee86cecbf5ceac7df986eb44c089fe20b2797112045",
    size: 16_602_139,
    files: &["adb", "NOTICE.txt"],
};
const LINUX: Archive = Archive {
    url: "https://dl.google.com/android/repository/platform-tools_r37.0.4-linux.zip",
    sha256: "dc3b78d8707b2163a510bc6a4715315e7735df71282d5112544fceeb96ad9ec8",
    size: 9_562_182,
    files: &["adb", "NOTICE.txt"],
};

/// The archive for the system Duelnote runs on.
pub fn archive() -> Option<Archive> {
    if cfg!(windows) {
        Some(WINDOWS)
    } else if cfg!(target_os = "macos") {
        Some(MACOS)
    } else if cfg!(target_os = "linux") {
        Some(LINUX)
    } else {
        None
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AdbError {
    #[error("platform-tools aren't offered for this system")]
    Unsupported,
    #[error("couldn't download platform-tools: {0}")]
    Download(String),
    #[error("the download doesn't match its checksum")]
    Checksum,
    #[error("the download couldn't be opened: {0}")]
    Archive(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "adb.exe" } else { "adb" }
}

/// Duelnote's own adb in `dir`, when it has been downloaded.
pub fn installed(dir: &Path) -> Option<PathBuf> {
    let path = dir.join(exe_name());
    path.is_file().then_some(path)
}

/// Downloads, checks and unpacks adb into `dir`. Only call this after the
/// user asked for it.
pub fn download(dir: &Path) -> Result<PathBuf, AdbError> {
    let archive = archive().ok_or(AdbError::Unsupported)?;
    let response = crate::icons::agent()
        .get(archive.url)
        .call()
        .map_err(|e| AdbError::Download(e.to_string()))?;
    let mut bytes = Vec::with_capacity(archive.size as usize);
    response
        .into_body()
        .into_reader()
        .take(archive.size + 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| AdbError::Download(e.to_string()))?;
    unpack(&bytes, &archive, dir)
}

fn unpack(bytes: &[u8], archive: &Archive, dir: &Path) -> Result<PathBuf, AdbError> {
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest != archive.sha256 {
        return Err(AdbError::Checksum);
    }
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| AdbError::Io { path, source }
    };
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| AdbError::Archive(e.to_string()))?;
    // Unpacked beside the final folder, then swapped in, so a failure never
    // leaves half an adb behind.
    let staging = dir.with_extension("part");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(io(&staging))?;
    for name in archive.files {
        let mut entry = zip
            .by_name(&format!("platform-tools/{name}"))
            .map_err(|e| AdbError::Archive(e.to_string()))?;
        let mut data = Vec::new();
        entry
            .read_to_end(&mut data)
            .map_err(|e| AdbError::Archive(e.to_string()))?;
        let path = staging.join(name);
        fs::write(&path, data).map_err(io(&path))?;
        #[cfg(unix)]
        if *name == "adb" {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).map_err(io(&path))?;
        }
    }
    let _ = fs::remove_dir_all(dir);
    fs::rename(&staging, dir).map_err(io(dir))?;
    installed(dir).ok_or_else(|| AdbError::Archive("adb is missing from the download".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_has_a_pinned_archive() {
        for a in [WINDOWS, MACOS, LINUX] {
            assert!(a.url.contains(VERSION));
            assert_eq!(a.sha256.len(), 64);
            assert!(a.files.iter().any(|f| f.starts_with("adb")));
        }
        assert!(archive().is_some());
    }

    #[test]
    fn a_wrong_download_is_refused_and_leaves_nothing() {
        let dir = std::env::temp_dir().join(format!("duelnote-adb-{}", std::process::id()));
        let err = unpack(b"not a zip", &LINUX, &dir).unwrap_err();
        assert!(matches!(err, AdbError::Checksum));
        assert!(!dir.exists());
    }

    /// Checks the real archive when it's been fetched to the scratch folder by hand.
    #[test]
    fn unpacks_the_real_archive() {
        let Ok(bytes) = fs::read(std::env::var("DUELNOTE_ADB_ZIP").unwrap_or_default()) else {
            eprintln!("skipped: set DUELNOTE_ADB_ZIP to the Linux platform-tools zip");
            return;
        };
        let dir = std::env::temp_dir().join(format!("duelnote-adb-real-{}", std::process::id()));
        let adb = unpack(&bytes, &LINUX, &dir).unwrap();
        assert!(adb.ends_with("adb") && dir.join("NOTICE.txt").is_file());
        fs::remove_dir_all(&dir).unwrap();
    }
}
