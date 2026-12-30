use std::collections::BTreeMap;
#[cfg(test)]
use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::result;

use crate::Result;

pub const GIB: u64 = 1024 * 1024 * 1024;

const ENV_SPECS: [(&str, &str, &str); 6] = [
    (
        "VMUX_BUILD_STORAGE_MIN_GIB",
        "20",
        "Invalid storage minimum",
    ),
    (
        "VMUX_BUILD_STORAGE_WARN_GIB",
        "50",
        "Invalid storage warning",
    ),
    ("VMUX_BUILD_STORAGE_CACHE_GIB", "50", "Invalid cache budget"),
    (
        "VMUX_BUILD_STORAGE_LOCAL_KEEP",
        "3",
        "Invalid artifact retention",
    ),
    (
        "VMUX_BUILD_STORAGE_INCREMENTAL_GIB",
        "8",
        "Invalid incremental budget",
    ),
    ("VMUX_BUILD_STORAGE_DEPS_GIB", "16", "Invalid deps budget"),
];

#[derive(Clone)]
pub struct Policy {
    pub minimum: u64,
    pub warning: u64,
    pub cache_limit: u64,
    pub incremental_limit: u64,
    pub deps_limit: u64,
    pub local_keep: usize,
}

impl Policy {
    pub fn configured(environment: &crate::environment::Environment) -> Result<Self> {
        let mut values = [""; 6];
        for (slot, (key, default, label)) in values.iter_mut().zip(ENV_SPECS) {
            *slot = environment
                .get(key)
                .unwrap_or(OsStr::new(default))
                .to_str()
                .ok_or(label)?;
        }
        Self::try_from(values)
    }

    pub fn check(&self, free: u64) -> Result<()> {
        if free < self.minimum {
            return Err(format!("Insufficient build space: need {} GiB free; stop unused apps/builds and run vmux cache clean --apply", self.minimum as f64 / GIB as f64).into());
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn environment() -> Result<Self> {
        let minimum = env::var("VMUX_BUILD_STORAGE_MIN_GIB").unwrap_or_else(|_| "20".into());
        let warning = env::var("VMUX_BUILD_STORAGE_WARN_GIB").unwrap_or_else(|_| "50".into());
        let cache = env::var("VMUX_BUILD_STORAGE_CACHE_GIB").unwrap_or_else(|_| "50".into());
        let keep = env::var("VMUX_BUILD_STORAGE_LOCAL_KEEP").unwrap_or_else(|_| "3".into());
        let incremental =
            env::var("VMUX_BUILD_STORAGE_INCREMENTAL_GIB").unwrap_or_else(|_| "8".into());
        let deps = env::var("VMUX_BUILD_STORAGE_DEPS_GIB").unwrap_or_else(|_| "16".into());
        Self::try_from([
            minimum.as_str(),
            warning.as_str(),
            cache.as_str(),
            keep.as_str(),
            incremental.as_str(),
            deps.as_str(),
        ])
    }
}

impl TryFrom<[&str; 6]> for Policy {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(values: [&str; 6]) -> Result<Self> {
        let minimum = ByteThreshold::try_from(values[0])?.0;
        let warning = ByteThreshold::try_from(values[1])?.0;
        let cache_limit = ByteThreshold::try_from(values[2])?.0;
        let local_keep = values[3].parse()?;
        let incremental_limit = ByteThreshold::try_from(values[4])?.0;
        let deps_limit = ByteThreshold::try_from(values[5])?.0;
        if local_keep < 1 || warning < minimum {
            return Err("Keep at least one local app and set warning >= minimum".into());
        }
        Ok(Self {
            minimum,
            warning,
            cache_limit,
            incremental_limit,
            deps_limit,
            local_keep,
        })
    }
}

pub(crate) struct PrunableDeps(pub(crate) Vec<(PathBuf, Metadata)>);

impl From<&[(PathBuf, Metadata)]> for PrunableDeps {
    fn from(entries: &[(PathBuf, Metadata)]) -> Self {
        let mut selected = Vec::new();
        for (path, metadata) in entries {
            if path
                .extension()
                .is_some_and(|extension| extension == "dylib" || extension == "so")
            {
                continue;
            }
            selected.push((path.clone(), metadata.clone()));
        }
        Self(selected)
    }
}

pub(crate) struct StaleDeps(pub(crate) Vec<(PathBuf, Metadata)>, pub(crate) u64);

impl From<(&Policy, &[(PathBuf, Metadata)], u64)> for StaleDeps {
    fn from((policy, entries, usage): (&Policy, &[(PathBuf, Metadata)], u64)) -> Self {
        if usage <= policy.deps_limit {
            return Self(Vec::new(), usage);
        }
        let mut by_stem = BTreeMap::new();
        for (path, metadata) in entries {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Ok(HashedArtifact(stem, hash)) = HashedArtifact::try_from(name) else {
                continue;
            };
            let Ok(modified) = metadata.modified() else {
                continue;
            };
            let protected = path
                .extension()
                .is_some_and(|extension| extension == "dylib" || extension == "so");
            let hashes = by_stem.entry(stem.to_owned()).or_insert_with(BTreeMap::new);
            let entry = hashes
                .entry(hash.to_owned())
                .or_insert_with(|| (modified, 0u64, false, Vec::new()));
            if modified > entry.0 {
                entry.0 = modified;
            }
            entry.1 = entry.1.saturating_add(metadata.len());
            entry.2 |= protected;
            entry.3.push((path.clone(), metadata.clone()));
        }
        let mut superseded = Vec::new();
        for (_, mut hashes) in by_stem {
            if hashes.len() < 2 {
                continue;
            }
            let mut newest = None;
            for (hash, (modified, _, _, _)) in &hashes {
                if newest.as_ref().is_none_or(|(best_time, best_hash)| {
                    (*modified, hash) > (*best_time, *best_hash)
                }) {
                    newest = Some((*modified, hash));
                }
            }
            let Some((_, newest_hash)) = newest else {
                continue;
            };
            let newest_hash = newest_hash.clone();
            hashes.remove(&newest_hash);
            for (_, (modified, size, protected, files)) in hashes {
                if !protected {
                    superseded.push((modified, size, files));
                }
            }
        }
        superseded.sort_by_key(|(modified, _, _)| *modified);
        let mut remaining = usage;
        let mut selected = Vec::new();
        for (_, size, files) in superseded {
            if remaining <= policy.deps_limit {
                break;
            }
            selected.extend(files);
            remaining = remaining.saturating_sub(size);
        }
        Self(selected, remaining)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct IsHashedArtifact(pub(crate) bool);

impl From<&Path> for IsHashedArtifact {
    fn from(path: &Path) -> Self {
        Self(
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| HashedArtifact::try_from(name).is_ok()),
        )
    }
}

struct HashedArtifact<'a>(&'a str, &'a str);

impl<'a> TryFrom<&'a str> for HashedArtifact<'a> {
    type Error = ();

    fn try_from(name: &'a str) -> result::Result<Self, ()> {
        let base = name.split('.').next().ok_or(())?;
        let (stem, hash) = base.rsplit_once('-').ok_or(())?;
        if stem.is_empty()
            || hash.len() != 16
            || !hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(());
        }
        Ok(Self(stem, hash))
    }
}

struct ByteThreshold(u64);

impl TryFrom<&str> for ByteThreshold {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(value: &str) -> Result<Self> {
        let value: f64 = value.parse()?;
        let bytes = value * GIB as f64;
        if !value.is_finite() || value < 0.0 || bytes >= u64::MAX as f64 {
            return Err("Storage thresholds must be finite nonnegative numbers".into());
        }
        Ok(Self(bytes as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::Policy;

    #[test]
    fn rejects_invalid_storage_policies() {
        for values in [
            ["nan", "50", "50", "3"],
            ["20", "50", "-1", "3"],
            ["60", "50", "50", "3"],
            ["20", "50", "50", "0"],
            ["inf", "inf", "50", "3"],
        ] {
            assert!(
                Policy::try_from([values[0], values[1], values[2], values[3], "8", "16"]).is_err()
            );
        }
        for invalid in ["-1", "NaN", "inf", "invalid"] {
            assert!(Policy::try_from(["20", "50", "50", "3", invalid, "16"]).is_err());
            assert!(Policy::try_from(["20", "50", "50", "3", "8", invalid]).is_err());
        }
    }

    #[test]
    fn warning_threshold_does_not_refuse_a_build() {
        let policy = Policy::try_from(["20", "50", "50", "3", "8", "16"]).unwrap();
        assert!(policy.check(10 * super::GIB).is_err());
        assert!(policy.check(30 * super::GIB).is_ok());
    }
}
