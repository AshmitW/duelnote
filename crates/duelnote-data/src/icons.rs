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

    pub fn is_shiny(&self) -> bool {
        self.path.starts_with("sprites/shiny/")
    }

    pub fn is_item(&self) -> bool {
        self.path.starts_with("items/")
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
        if entry.is_shiny() {
            self.dir.join("shiny").join(format!("{}.png", entry.name()))
        } else if entry.is_item() {
            self.dir.join("items").join(format!("{}.png", entry.name()))
        } else {
            self.dir.join(format!("{}.png", entry.name()))
        }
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
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| IconError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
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

    /// Path to a cached species picture, matching any display or Showdown form
    /// of the name (`"Mega Charizard X"`, `"Indeedee-F"`, `"Mr. Mime"`, ...).
    /// Returns `None` when no matching file is on disk.
    pub fn path(&self, species: &str) -> Option<PathBuf> {
        for stem in species_candidates(species) {
            let file = self.dir.join(format!("{stem}.png"));
            if file.is_file() {
                return Some(file);
            }
        }
        None
    }

    /// Path to a cached held-item picture (`"Choice Scarf"` -> `items/choice-scarf.png`).
    pub fn item_path(&self, item: &str) -> Option<PathBuf> {
        let stem = slugify(item);
        if stem.is_empty() {
            return None;
        }
        let file = self.dir.join("items").join(format!("{stem}.png"));
        file.is_file().then_some(file)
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

/// Candidate file stems (without `.png`) for a species name, most specific first.
/// Handles accents, punctuation, in-game prefixes ("Mega Charizard X", "Alolan
/// Ninetales"), Showdown suffixes ("Indeedee-F", "Gourgeist-Super") and default
/// forms whose picture is stored under the base species ("Aegislash-Shield").
pub fn species_candidates(species: &str) -> Vec<String> {
    let trimmed = species.trim();
    let trimmed = trimmed
        .strip_suffix(" (M)")
        .or_else(|| trimmed.strip_suffix(" (F)"))
        .or_else(|| trimmed.strip_suffix(" (m)"))
        .or_else(|| trimmed.strip_suffix(" (f)"))
        .unwrap_or(trimmed);
    let slug = slugify(trimmed);
    if slug.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };

    // In-game prefix forms: "Mega Charizard X" -> "charizard-mega-x",
    // "Alolan Ninetales" -> "ninetales-alola", etc.
    if let Some(rest) = slug.strip_prefix("mega-") {
        if let Some(base) = rest.strip_suffix("-x") {
            push(format!("{base}-mega-x"));
        } else if let Some(base) = rest.strip_suffix("-y") {
            push(format!("{base}-mega-y"));
        } else if let Some(base) = rest.strip_suffix("-z") {
            push(format!("{base}-mega-z"));
        } else {
            push(format!("{rest}-mega"));
            if rest == "tatsugiri" {
                push("tatsugiri-curly-mega".into());
            }
        }
    } else if let Some(rest) = slug.strip_prefix("alolan-") {
        push(format!("{rest}-alola"));
    } else if let Some(rest) = slug.strip_prefix("hisuian-") {
        push(format!("{rest}-hisui"));
    } else if let Some(rest) = slug.strip_prefix("galarian-") {
        push(format!("{rest}-galar"));
    } else if let Some(rest) = slug.strip_prefix("paldean-") {
        push(format!("{rest}-paldea"));
    }

    push(slug.clone());

    // Showdown form aliases whose icon filename differs.
    if slug == "tatsugiri-mega" {
        push("tatsugiri-curly-mega".into());
    }
    if let Some(base) = slug.strip_suffix("-f") {
        push(format!("{base}-female"));
    } else if let Some(base) = slug.strip_suffix("-m") {
        push(base.to_string());
    }
    if let Some(base) = slug.strip_suffix("-super") {
        push(format!("{base}-jumbo"));
    }
    if let Some(base) = slug.strip_suffix("-breed") {
        push(base.to_string());
    }
    if let Some(base) = slug.strip_suffix("-plumage") {
        push(base.to_string());
    }
    if slug == "maushold-family-of-three" {
        push("maushold-three".into());
    }

    // Progressively strip trailing form suffixes down to the base species
    // (e.g. "aegislash-shield" -> "aegislash", "morpeko-full-belly" -> "morpeko"),
    // unless the hyphen is part of the species name itself.
    let mut cur = slug.as_str();
    while let Some((prefix, _)) = cur.rsplit_once('-') {
        if matches!(
            prefix,
            "mr" | "mime" | "porygon" | "kommo" | "hakamo" | "jangmo" | "ho" | "type" | "tapu"
        ) {
            break;
        }
        push(prefix.to_string());
        cur = prefix;
    }

    out
}

fn slugify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut dash = false;
    for c in text.chars() {
        let c = match c {
            'à'..='å' | 'À'..='Å' => 'a',
            'è'..='ë' | 'È'..='Ë' => 'e',
            'ì'..='ï' | 'Ì'..='Ï' => 'i',
            'ò'..='ö' | 'Ò'..='Ö' => 'o',
            'ù'..='ü' | 'Ù'..='Ü' => 'u',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c.to_ascii_lowercase());
        } else if matches!(c, ' ' | '-' | '_' | ':') {
            dash = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_pinned_and_complete() {
        let m = IconManifest::builtin();
        assert_eq!(m.commit.len(), 40);
        assert_eq!(m.icons.len(), 1026);
        assert_eq!(m.icons.iter().filter(|e| e.is_shiny()).count(), 424);
        assert_eq!(m.icons.iter().filter(|e| e.is_item()).count(), 178);
        assert!(
            m.icons
                .iter()
                .all(|e| e.hash.len() == 40 && e.path.ends_with(".png"))
        );
        assert!(
            m.icons
                .iter()
                .any(|e| !e.is_shiny() && !e.is_item() && e.name() == "garchomp")
        );
        assert!(
            m.icons
                .iter()
                .any(|e| e.is_shiny() && e.name() == "incineroar")
        );
        assert!(
            m.icons
                .iter()
                .any(|e| e.is_item() && e.name() == "slowbronite")
        );
        let cache = IconCache::new("/tmp/icon-cache-layout-test");
        let item = m
            .icons
            .iter()
            .find(|e| e.is_item() && e.name() == "choice-scarf")
            .unwrap();
        assert!(cache.file(item).ends_with("items/choice-scarf.png"));
        let normal = m
            .icons
            .iter()
            .find(|e| !e.is_shiny() && e.name() == "incineroar")
            .unwrap();
        let shiny = m
            .icons
            .iter()
            .find(|e| e.is_shiny() && e.name() == "incineroar")
            .unwrap();
        assert_ne!(cache.file(normal), cache.file(shiny));
        assert!(cache.file(shiny).ends_with("shiny/incineroar.png"));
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

    #[test]
    fn resolves_species_names_to_manifest_stems() {
        let m = IconManifest::builtin();
        let stems: std::collections::HashSet<&str> = m.icons.iter().map(|e| e.name()).collect();
        let resolve = |name: &str| {
            species_candidates(name)
                .into_iter()
                .find(|s| stems.contains(s.as_str()))
        };
        assert_eq!(resolve("Garchomp").as_deref(), Some("garchomp"));
        assert_eq!(resolve("garchomp").as_deref(), Some("garchomp"));
        assert_eq!(resolve("Mega Garchomp").as_deref(), Some("garchomp-mega"));
        assert_eq!(
            resolve("Mega Charizard X").as_deref(),
            Some("charizard-mega-x")
        );
        assert_eq!(
            resolve("Charizard-Mega-Y").as_deref(),
            Some("charizard-mega-y")
        );
        assert_eq!(resolve("Mega Absol Z").as_deref(), Some("absol-mega-z"));
        assert_eq!(
            resolve("Mega Tatsugiri").as_deref(),
            Some("tatsugiri-curly-mega")
        );
        assert_eq!(resolve("Indeedee-F").as_deref(), Some("indeedee-female"));
        assert_eq!(
            resolve("Indeedee-Female").as_deref(),
            Some("indeedee-female")
        );
        assert_eq!(
            resolve("Basculegion-F").as_deref(),
            Some("basculegion-female")
        );
        assert_eq!(resolve("Indeedee-M").as_deref(), Some("indeedee"));
        assert_eq!(
            resolve("Alolan Ninetales").as_deref(),
            Some("ninetales-alola")
        );
        assert_eq!(
            resolve("Ninetales-Alola").as_deref(),
            Some("ninetales-alola")
        );
        assert_eq!(
            resolve("Hisuian Arcanine").as_deref(),
            Some("arcanine-hisui")
        );
        assert_eq!(
            resolve("Galarian Slowbro").as_deref(),
            Some("slowbro-galar")
        );
        assert_eq!(
            resolve("Tauros-Paldea-Aqua-Breed").as_deref(),
            Some("tauros-paldea-aqua")
        );
        assert_eq!(resolve("Mr. Mime").as_deref(), Some("mr-mime"));
        assert_eq!(resolve("Farfetch'd").as_deref(), Some("farfetchd"));
        assert_eq!(resolve("Sirfetch'd").as_deref(), Some("sirfetchd"));
        assert_eq!(slugify("Flabébé"), "flabebe");
        assert_eq!(
            resolve("Floette-Eternal").as_deref(),
            Some("floette-eternal")
        );
        assert_eq!(resolve("Florges-Red").as_deref(), Some("florges"));
        assert_eq!(resolve("Porygon-Z").as_deref(), Some("porygon-z"));
        assert_eq!(resolve("Kommo-o").as_deref(), Some("kommo-o"));
        assert_eq!(resolve("Maushold-Four").as_deref(), Some("maushold"));
        assert_eq!(
            resolve("Maushold-Family-of-Three").as_deref(),
            Some("maushold-three")
        );
        assert_eq!(
            resolve("Gourgeist-Super").as_deref(),
            Some("gourgeist-jumbo")
        );
        assert_eq!(resolve("Tatsugiri-Curly").as_deref(), Some("tatsugiri"));
        assert_eq!(resolve("Aegislash-Shield").as_deref(), Some("aegislash"));
        assert_eq!(resolve("Palafin-Zero").as_deref(), Some("palafin"));
        assert_eq!(resolve("Morpeko-Full-Belly").as_deref(), Some("morpeko"));
        assert_eq!(
            resolve("Squawkabilly-Blue-Plumage").as_deref(),
            Some("squawkabilly-blue")
        );
        assert_eq!(resolve("Pelipper (M)").as_deref(), Some("pelipper"));
        assert_eq!(resolve("Sparky"), None);
        assert_eq!(resolve(""), None);
    }

    #[test]
    fn cache_path_finds_present_file_and_skips_missing() {
        let dir =
            std::env::temp_dir().join(format!("duelnote-icon-path-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("indeedee-female.png");
        std::fs::write(&file, b"png").unwrap();
        let cache = IconCache::new(&dir);
        assert_eq!(cache.path("Indeedee-F"), Some(file));
        assert_eq!(cache.path("Garchomp"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
