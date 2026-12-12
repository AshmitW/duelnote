//! The local icon cache. Menu icons are never shipped with Duelnote: with the
//! user's OK they are downloaded from a pinned commit of a community repo,
//! every file is checked against its git blob hash, and they stay on this
//! machine. Everything that uses them must also work without them.

use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use serde::Deserialize;
use sha1::{Digest, Sha1};

#[derive(Clone, Debug, Deserialize)]
pub struct IconManifest {
    pub repo: String,
    pub commit: String,
    pub icons: Vec<IconEntry>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct IconEntry {
    /// Path in the repo, such as `sprites/garchomp.png`.
    pub path: String,
    /// Git blob hash (SHA-1 of `blob <size>\0<bytes>`).
    pub hash: String,
    pub size: u64,
}

impl IconEntry {
    /// The Showdown-style name, such as `garchomp` or `charizard-mega-x`.
    pub fn name(&self) -> &str {
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        file.strip_suffix(".png").unwrap_or(file)
    }
}

impl IconManifest {
    /// The manifest this build of the app was made with.
    pub fn builtin() -> Self {
        toml::from_str(include_str!("../icons/manifest.toml"))
            .expect("the built-in icon manifest parses")
    }

    fn url(&self, entry: &IconEntry) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/{}/{}",
            self.repo, self.commit, entry.path
        )
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IconError {
    #[error("could not use the icon folder {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("could not download {url}: {reason}")]
    Download { url: String, reason: String },
    #[error("{name} did not match its checksum, so it was not saved")]
    Checksum { name: String },
}

/// Git's hash of a file's contents.
pub fn git_blob_hash(bytes: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", bytes.len()).as_bytes());
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheStatus {
    pub present: usize,
    pub total: usize,
    /// Bytes still to download for the missing icons.
    pub missing_bytes: u64,
}

impl CacheStatus {
    pub fn complete(&self) -> bool {
        self.present == self.total
    }
}

pub struct IconCache {
    dir: PathBuf,
}

impl IconCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        IconCache { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, entry: &IconEntry) -> PathBuf {
        self.dir.join(format!("{}.png", entry.name()))
    }

    /// How many of the manifest's icons are cached. Sizes are compared, not
    /// hashes, so this stays quick; files are hashed when downloaded.
    pub fn status(&self, manifest: &IconManifest) -> CacheStatus {
        let (mut present, mut missing_bytes) = (0, 0);
        for e in &manifest.icons {
            if std::fs::metadata(self.file(e)).is_ok_and(|m| m.len() == e.size) {
                present += 1;
            } else {
                missing_bytes += e.size;
            }
        }
        CacheStatus {
            present,
            total: manifest.icons.len(),
            missing_bytes,
        }
    }

    /// Downloads every missing icon, several at once. Only call this after
    /// the user agreed. `progress` gets (done, total) after each file.
    pub fn download(
        &self,
        manifest: &IconManifest,
        progress: impl FnMut(usize, usize) + Send,
    ) -> Result<(), IconError> {
        std::fs::create_dir_all(&self.dir).map_err(|source| IconError::Io {
            path: self.dir.clone(),
            source,
        })?;
        let agent = agent();
        let total = manifest.icons.len();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::atomic::AtomicUsize::new(0);
        let progress = std::sync::Mutex::new(progress);
        let failed: std::sync::Mutex<Option<IconError>> = std::sync::Mutex::new(None);
        std::thread::scope(|scope| {
            for _ in 0..PARALLEL {
                scope.spawn(|| {
                    loop {
                        if failed.lock().is_ok_and(|f| f.is_some()) {
                            return;
                        }
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(entry) = manifest.icons.get(i) else {
                            return;
                        };
                        if let Err(e) = self.fetch_one(&agent, manifest, entry)
                            && let Ok(mut f) = failed.lock()
                        {
                            f.get_or_insert(e);
                            return;
                        }
                        let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                        if let Ok(mut p) = progress.lock() {
                            p(n, total);
                        }
                    }
                });
            }
        });
        match failed.into_inner().ok().flatten() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Downloads one icon unless it's already cached, checking its hash.
    fn fetch_one(
        &self,
        agent: &ureq::Agent,
        manifest: &IconManifest,
        entry: &IconEntry,
    ) -> Result<(), IconError> {
        let path = self.file(entry);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() == entry.size) {
            return Ok(());
        }
        let bytes = fetch(agent, &manifest.url(entry), entry.size)?;
        if git_blob_hash(&bytes) != entry.hash {
            return Err(IconError::Checksum {
                name: entry.name().to_string(),
            });
        }
        let part = path.with_extension("part");
        std::fs::write(&part, &bytes).map_err(|source| IconError::Io {
            path: part.clone(),
            source,
        })?;
        std::fs::rename(&part, &path).map_err(|source| IconError::Io {
            path: path.clone(),
            source,
        })
    }

    /// Reads a cached icon's PNG bytes.
    pub fn read(&self, entry: &IconEntry) -> Option<Vec<u8>> {
        std::fs::read(self.file(entry)).ok()
    }

    /// Deletes the cache, for a refresh or when the user turns icons off.
    pub fn clear(&self) -> Result<(), IconError> {
        match std::fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(IconError::Io {
                path: self.dir.clone(),
                source: e,
            }),
            _ => Ok(()),
        }
    }
}

/// One HTTPS client for the whole app. Making one loads the system
/// certificates and starts fresh connections, which took over a second per
/// file when each download made its own.
/// How many icons download at once.
const PARALLEL: usize = 8;

pub(crate) fn agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT
        .get_or_init(|| {
            // ring lacks post-quantum key exchange, hence the deprecation. That
            // is fine for public files that are hash-checked anyway, and the
            // other backend (aws-lc) carries a licence the project does not
            // allow.
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            ureq::Agent::config_builder()
                .https_only(true)
                // Generous on purpose: a slow connection is fine, only a
                // stuck one gives up (about 1 KB/s still fits every file).
                .timeout_global(Some(std::time::Duration::from_secs(10 * 60)))
                .timeout_connect(Some(std::time::Duration::from_secs(60)))
                .build()
                .into()
        })
        .clone()
}

fn fetch(agent: &ureq::Agent, url: &str, size: u64) -> Result<Vec<u8>, IconError> {
    let err = |reason: String| IconError::Download {
        url: url.into(),
        reason,
    };
    let response = agent.get(url).call().map_err(|e| err(e.to_string()))?;
    let mut bytes = Vec::with_capacity(size as usize);
    // A little over the expected size, so a wrong file cannot fill the disk.
    response
        .into_body()
        .into_reader()
        .take(size + 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| err(e.to_string()))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_pinned_and_complete() {
        let m = IconManifest::builtin();
        assert_eq!(m.commit.len(), 40);
        assert_eq!(m.icons.len(), 424);
        assert!(
            m.icons
                .iter()
                .all(|e| e.hash.len() == 40 && e.path.ends_with(".png"))
        );
        assert!(m.icons.iter().any(|e| e.name() == "garchomp"));
    }

    #[test]
    fn blob_hash_matches_git() {
        // `printf hello | git hash-object --stdin`
        assert_eq!(
            git_blob_hash(b"hello"),
            "b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0"
        );
    }

    #[test]
    fn empty_cache_reports_nothing_present() {
        let cache = IconCache::new(std::env::temp_dir().join("duelnote-no-such-icon-cache"));
        let status = cache.status(&IconManifest::builtin());
        assert_eq!(status.present, 0);
        assert!(!status.complete());
        let all: u64 = IconManifest::builtin().icons.iter().map(|e| e.size).sum();
        assert_eq!(status.missing_bytes, all);
    }
}
