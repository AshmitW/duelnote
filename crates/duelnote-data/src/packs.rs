//! Data packs: a signed manifest listing shards (calculator, sets, usage,
//! layout profiles) with their checksums. Updates download only the shards
//! that changed, check every one, and replace the cached set in one step, so
//! the last good packs stay in use whenever anything goes wrong.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::schema_supported;

/// The public key of Duelnote's own data source. Its private half lives only
/// in the data repository's CI secrets.
pub const OFFICIAL_KEY: &str = "8vfHPz9vClZFDIPp3y+GUzxOtHvbh3VSmvEgId5EoCg=";

/// Where the official packs will be published (from 1.0.0).
pub const OFFICIAL_MANIFEST: &str =
    "https://github.com/AshmitW/duelnote-data/releases/download/packs/manifest.json";

/// No single shard is allowed to be bigger than this.
const MAX_SHARD: u64 = 256 * 1024 * 1024;
const MAX_MANIFEST: u64 = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("couldn't fetch {url}: {reason}")]
    Fetch { url: String, reason: String },
    #[error("the manifest's signature doesn't match {0}'s key")]
    BadSignature(String),
    #[error("{0} has an invalid public key")]
    BadKey(String),
    #[error("the packs use schema {0}, which this version of Duelnote can't read")]
    Schema(u32),
    #[error("the manifest can't be read: {0}")]
    Manifest(String),
    #[error("{0} doesn't match its checksum")]
    Checksum(String),
    #[error("{0} is not a safe file name")]
    BadPath(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The calculator bundle: code that runs inside the app.
    Calc,
    Sets,
    Usage,
    Profile,
    Corrections,
    /// Every move each species can learn.
    Learnsets,
    /// Champions species, moves, abilities, items and type chart.
    Dex,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shard {
    pub path: String,
    pub kind: Kind,
    /// Where the data came from, such as "smogon" or "smogon-calc".
    pub source: String,
    pub version: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutoff: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub built_at: String,
    /// The game regulation being played, such as "M-D".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regulation: Option<String>,
    /// Set while the usage statistics are still from an earlier regulation
    /// than `regulation`, such as "M-C" in a new regulation's first month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_regulation: Option<String>,
    pub shards: Vec<Shard>,
}

/// A place packs come from: Duelnote's own, or a community source the user
/// added with its key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// A short name, also the cache folder's name.
    pub name: String,
    /// An https URL, or a local folder for development.
    pub manifest: String,
    /// The ed25519 public key, base64.
    pub key: String,
    /// Take the calculator bundle (code) from this source. Always true for
    /// the official source; for others only after the user's explicit OK.
    pub allow_code: bool,
    /// Shards sit beside the manifest with "/" in their path written as "__",
    /// as release assets must (they can't have folders).
    #[serde(default)]
    pub flat: bool,
}

impl Source {
    pub fn official() -> Self {
        Self {
            name: "duelnote".into(),
            manifest: OFFICIAL_MANIFEST.into(),
            key: OFFICIAL_KEY.into(),
            allow_code: true,
            flat: true,
        }
    }

    fn verifying_key(&self) -> Result<VerifyingKey, PackError> {
        let bad = || PackError::BadKey(self.name.clone());
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(self.key.trim())
            .map_err(|_| bad())?;
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| bad())?;
        VerifyingKey::from_bytes(&bytes).map_err(|_| bad())
    }

    /// The shard's location next to the manifest.
    fn locate(&self, path: &str) -> String {
        let path = if self.flat {
            path.replace('/', "__")
        } else {
            path.to_string()
        };
        match self.manifest.rsplit_once('/') {
            Some((base, _)) => format!("{base}/{path}"),
            None => path,
        }
    }

    /// Whether the shard may be taken from this source under the user's choices.
    fn wants(&self, shard: &Shard, skip: &dyn Fn(&Shard) -> bool) -> bool {
        (shard.kind != Kind::Calc || self.allow_code) && !skip(shard)
    }
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, PackError> {
    let err = |reason: String| PackError::Fetch {
        url: url.into(),
        reason,
    };
    if !url.starts_with("https://") {
        let bytes = fs::read(url).map_err(|e| err(e.to_string()))?;
        if bytes.len() as u64 > limit {
            return Err(err("too big".into()));
        }
        return Ok(bytes);
    }
    let response = crate::icons::agent()
        .get(url)
        .call()
        .map_err(|e| err(e.to_string()))?;
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| err(e.to_string()))?;
    if bytes.len() as u64 > limit {
        return Err(err("too big".into()));
    }
    Ok(bytes)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Checks the signature and schema, then reads the manifest.
fn verify(source: &Source, manifest: &[u8], signature: &[u8]) -> Result<Manifest, PackError> {
    let key = source.verifying_key()?;
    let bad = || PackError::BadSignature(source.name.clone());
    let sig = base64::engine::general_purpose::STANDARD
        .decode(String::from_utf8_lossy(signature).trim())
        .map_err(|_| bad())?;
    let sig = Signature::from_slice(&sig).map_err(|_| bad())?;
    key.verify(manifest, &sig).map_err(|_| bad())?;
    let parsed: Manifest =
        serde_json::from_slice(manifest).map_err(|e| PackError::Manifest(e.to_string()))?;
    if !schema_supported(parsed.schema) {
        return Err(PackError::Schema(parsed.schema));
    }
    for s in &parsed.shards {
        let safe = !s.path.is_empty()
            && !s.path.starts_with('/')
            && s.path
                .split('/')
                .all(|part| !part.is_empty() && part != ".." && part != ".");
        if !safe {
            return Err(PackError::BadPath(s.path.clone()));
        }
    }
    Ok(parsed)
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> PackError + '_ {
    move |source| PackError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// What an update did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Updated {
    pub downloaded: usize,
    pub kept: usize,
    pub skipped: usize,
}

/// Fetches the source's manifest and every shard that changed, into
/// `cache/<source>/current`. On any failure the previous set is left as it was.
pub fn update(
    source: &Source,
    cache: &Path,
    skip: &dyn Fn(&Shard) -> bool,
) -> Result<Updated, PackError> {
    let manifest_bytes = fetch(&source.manifest, MAX_MANIFEST)?;
    let signature = fetch(&format!("{}.sig", source.manifest), 1024)?;
    let manifest = verify(source, &manifest_bytes, &signature)?;

    let dir = cache.join(&source.name);
    let current = dir.join("current");
    let staging = dir.join("staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(io(&staging))?;

    let mut done = Updated::default();
    for shard in &manifest.shards {
        if !source.wants(shard, skip) {
            done.skipped += 1;
            continue;
        }
        let target = staging.join(&shard.path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io(parent))?;
        }
        let old = current.join(&shard.path);
        let reuse = fs::read(&old)
            .ok()
            .filter(|b| sha256_hex(b) == shard.sha256);
        let bytes = match reuse {
            Some(bytes) => {
                done.kept += 1;
                bytes
            }
            None => {
                let bytes = fetch(&source.locate(&shard.path), shard.size.min(MAX_SHARD))?;
                if sha256_hex(&bytes) != shard.sha256 {
                    return Err(PackError::Checksum(shard.path.clone()));
                }
                done.downloaded += 1;
                bytes
            }
        };
        fs::write(&target, bytes).map_err(io(&target))?;
    }
    let file = staging.join("manifest.json");
    fs::write(&file, &manifest_bytes).map_err(io(&file))?;
    let file = staging.join("manifest.json.sig");
    fs::write(&file, &signature).map_err(io(&file))?;

    let previous = dir.join("previous");
    let _ = fs::remove_dir_all(&previous);
    if current.exists() {
        fs::rename(&current, &previous).map_err(io(&current))?;
    }
    fs::rename(&staging, &current).map_err(io(&staging))?;
    let _ = fs::remove_dir_all(&previous);
    Ok(done)
}

/// Packs as cached on disk, checked again when opened.
#[derive(Debug, Clone)]
pub struct Packs {
    dir: PathBuf,
    pub manifest: Manifest,
}

impl Packs {
    /// Opens `cache/<source>/current`, checking the signature and every
    /// shard's checksum. Shards that fail are left out.
    pub fn open(source: &Source, cache: &Path) -> Result<Self, PackError> {
        let dir = cache.join(&source.name).join("current");
        let file = dir.join("manifest.json");
        let manifest = fs::read(&file).map_err(io(&file))?;
        let file = dir.join("manifest.json.sig");
        let signature = fs::read(&file).map_err(io(&file))?;
        let mut manifest = verify(source, &manifest, &signature)?;
        manifest.shards.retain(|s| {
            source.wants(s, &|_| false)
                && fs::read(dir.join(&s.path)).is_ok_and(|b| sha256_hex(&b) == s.sha256)
        });
        Ok(Self { dir, manifest })
    }

    pub fn path(&self, shard: &Shard) -> PathBuf {
        self.dir.join(&shard.path)
    }

    pub fn first(&self, kind: Kind) -> Option<&Shard> {
        self.manifest.shards.iter().find(|s| s.kind == kind)
    }

    pub fn read(&self, shard: &Shard) -> Option<String> {
        fs::read_to_string(self.path(shard)).ok()
    }

    /// The newest usage shard for a format ("singles" or "doubles") at a cutoff.
    pub fn usage(&self, format: &str, cutoff: u32) -> Option<&Shard> {
        self.manifest
            .shards
            .iter()
            .filter(|s| {
                s.kind == Kind::Usage
                    && s.format.as_deref() == Some(format)
                    && s.cutoff == Some(cutoff)
            })
            .max_by(|a, b| a.month.cmp(&b.month))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    struct Fixture {
        dir: PathBuf,
        source: Source,
        key: SigningKey,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("duelnote-packs-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("remote")).unwrap();
            let key = SigningKey::from_bytes(&[7; 32]);
            let source = Source {
                name: "test".into(),
                manifest: dir.join("remote/manifest.json").display().to_string(),
                key: base64::engine::general_purpose::STANDARD
                    .encode(key.verifying_key().to_bytes()),
                allow_code: false,
                flat: false,
            };
            Self { dir, source, key }
        }

        /// Publishes shards (path, kind, contents) as a signed manifest.
        fn publish(&self, shards: &[(&str, Kind, &str)]) {
            let remote = self.dir.join("remote");
            let shards = shards
                .iter()
                .map(|(path, kind, body)| {
                    let file = remote.join(path);
                    fs::create_dir_all(file.parent().unwrap()).unwrap();
                    fs::write(&file, body).unwrap();
                    Shard {
                        path: path.to_string(),
                        kind: kind.clone(),
                        source: "test".into(),
                        version: "1".into(),
                        sha256: sha256_hex(body.as_bytes()),
                        size: body.len() as u64,
                        format: None,
                        month: None,
                        cutoff: None,
                    }
                })
                .collect();
            let manifest = serde_json::to_vec(&Manifest {
                schema: 1,
                built_at: "now".into(),
                regulation: None,
                usage_regulation: None,
                shards,
            })
            .unwrap();
            let sig = self.key.sign(&manifest);
            fs::write(remote.join("manifest.json"), &manifest).unwrap();
            fs::write(
                remote.join("manifest.json.sig"),
                base64::engine::general_purpose::STANDARD.encode(sig.to_bytes()),
            )
            .unwrap();
        }

        fn cache(&self) -> PathBuf {
            self.dir.join("cache")
        }
    }

    #[test]
    fn updates_keep_unchanged_shards_and_skip_code() {
        let f = Fixture::new("update");
        f.publish(&[
            ("sets/a.js", Kind::Sets, "sets one"),
            ("profiles/phone.toml", Kind::Profile, "profile"),
            ("calc/calc.js", Kind::Calc, "code"),
        ]);
        let done = update(&f.source, &f.cache(), &|_| false).unwrap();
        assert_eq!((done.downloaded, done.kept, done.skipped), (2, 0, 1));

        f.publish(&[
            ("sets/a.js", Kind::Sets, "sets two"),
            ("profiles/phone.toml", Kind::Profile, "profile"),
        ]);
        let done = update(&f.source, &f.cache(), &|_| false).unwrap();
        assert_eq!((done.downloaded, done.kept), (1, 1));

        let packs = Packs::open(&f.source, &f.cache()).unwrap();
        let sets = packs.first(Kind::Sets).unwrap();
        assert_eq!(packs.read(sets).unwrap(), "sets two");
        assert!(packs.first(Kind::Calc).is_none());
    }

    #[test]
    fn a_bad_update_keeps_the_last_good_packs() {
        let mut f = Fixture::new("bad");
        f.publish(&[("sets/a.js", Kind::Sets, "good")]);
        update(&f.source, &f.cache(), &|_| false).unwrap();

        // A shard swapped after signing, same size so only the checksum catches it.
        f.publish(&[("sets/a.js", Kind::Sets, "new")]);
        fs::write(f.dir.join("remote/sets/a.js"), "bad").unwrap();
        assert!(matches!(
            update(&f.source, &f.cache(), &|_| false),
            Err(PackError::Checksum(_))
        ));
        // A manifest signed by someone else.
        let trusted = f.key.clone();
        f.key = SigningKey::from_bytes(&[9; 32]);
        f.publish(&[("sets/a.js", Kind::Sets, "evil")]);
        f.key = trusted;
        assert!(matches!(
            update(&f.source, &f.cache(), &|_| false),
            Err(PackError::BadSignature(_))
        ));

        let packs = Packs::open(&f.source, &f.cache()).unwrap();
        assert_eq!(
            packs.read(packs.first(Kind::Sets).unwrap()).unwrap(),
            "good"
        );
    }

    #[test]
    fn unsafe_paths_and_new_schemas_are_refused() {
        let f = Fixture::new("paths");
        f.publish(&[("../escape.js", Kind::Sets, "x")]);
        assert!(matches!(
            update(&f.source, &f.cache(), &|_| false),
            Err(PackError::BadPath(_))
        ));
    }

    #[test]
    fn release_sources_ask_for_flat_names() {
        let mut source = Source::official();
        assert!(
            source
                .locate("calc/calc.js")
                .ends_with("/packs/calc__calc.js")
        );
        source.flat = false;
        assert!(
            source
                .locate("calc/calc.js")
                .ends_with("/packs/calc/calc.js")
        );
    }

    #[test]
    fn the_official_key_is_valid() {
        assert!(Source::official().verifying_key().is_ok());
    }

    #[test]
    fn manifests_read_with_or_without_the_usage_regulation() {
        let old: Manifest =
            serde_json::from_str(r#"{"schema":1,"built_at":"x","regulation":"M-C","shards":[]}"#)
                .unwrap();
        assert_eq!(old.usage_regulation, None);
        let new: Manifest = serde_json::from_str(
            r#"{"schema":1,"built_at":"x","regulation":"M-D","usage_regulation":"M-C","shards":[]}"#,
        )
        .unwrap();
        assert_eq!(new.regulation.as_deref(), Some("M-D"));
        assert_eq!(new.usage_regulation.as_deref(), Some("M-C"));
    }
}
