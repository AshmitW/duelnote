//! Data packs: sources, download, signature check and the local cache.

pub mod adb;
pub mod dex;
pub mod icons;
pub mod packs;

/// Pack schema versions this build of the app can read.
pub const SUPPORTED_SCHEMA_VERSIONS: std::ops::RangeInclusive<u32> = 1..=1;

/// Whether a pack with the given schema version can be loaded.
pub fn schema_supported(version: u32) -> bool {
    SUPPORTED_SCHEMA_VERSIONS.contains(&version)
}

#[cfg(test)]
mod tests {
    use super::schema_supported;

    #[test]
    fn only_known_schemas_load() {
        assert!(schema_supported(1));
        assert!(!schema_supported(0));
        assert!(!schema_supported(2));
    }
}
