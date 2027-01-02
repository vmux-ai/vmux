use std::path::{Path, PathBuf};
use std::thread;

use vmux_path::{
    AtomicPublication, BoundedRegular, DirectoryTreeCreated, DirectoryTreeRemoved, EntryRenamed,
    FileRemoved,
};

use super::runtime::PreparedRuntime;

pub(crate) struct ServiceWorkerCache {
    default_dir: PathBuf,
}

impl From<&Path> for ServiceWorkerCache {
    fn from(cef_profile: &Path) -> Self {
        Self {
            default_dir: cef_profile.join("Default"),
        }
    }
}

impl ServiceWorkerCache {
    const RUNTIME_FINGERPRINT: &str = ".extension-runtime-v2";
    const LEGACY_RUNTIME_MARKER: &str = ".stable-runtime-v1";
    const SERVICE_WORKER_DIR: &str = "Service Worker";
}

pub(crate) struct ReconcileServiceWorkerCache<'a> {
    pub(crate) cache: &'a ServiceWorkerCache,
    pub(crate) prepared: &'a [PreparedRuntime],
}

impl TryFrom<ReconcileServiceWorkerCache<'_>> for () {
    type Error = String;

    fn try_from(request: ReconcileServiceWorkerCache<'_>) -> Result<Self, Self::Error> {
        if request.prepared.is_empty() {
            return Ok(());
        }
        let mut lines = request
            .prepared
            .iter()
            .map(|runtime| format!("{} {}", runtime.extension_id, runtime.runtime_hash))
            .collect::<Vec<_>>();
        lines.sort();
        let fingerprint = lines.join("\n");
        let marker = request
            .cache
            .default_dir
            .join(ServiceWorkerCache::RUNTIME_FINGERPRINT);
        if String::try_from(BoundedRegular(marker.as_ref(), 1024 * 1024))
            .ok()
            .as_deref()
            == Some(fingerprint.as_str())
        {
            return Ok(());
        }
        let service_workers = request
            .cache
            .default_dir
            .join(ServiceWorkerCache::SERVICE_WORKER_DIR);
        if service_workers.exists() {
            let stale = service_workers.with_file_name(format!(
                "{}.vmux-stale-{}",
                ServiceWorkerCache::SERVICE_WORKER_DIR,
                uuid::Uuid::new_v4()
            ));
            EntryRenamed::try_from((service_workers.as_path(), stale.as_path()))
                .map_err(|error| error.to_string())?;
            let _ = thread::Builder::new()
                .name("extension-cache-cleanup".into())
                .spawn(move || {
                    let _ = DirectoryTreeRemoved::try_from(stale.as_path());
                });
        }
        DirectoryTreeCreated::try_from(request.cache.default_dir.as_path())
            .map_err(|error| error.to_string())?;
        let _ = FileRemoved::try_from(
            request
                .cache
                .default_dir
                .join(ServiceWorkerCache::LEGACY_RUNTIME_MARKER)
                .as_path(),
        );
        AtomicPublication::from((marker.as_ref(), fingerprint.as_bytes()))
            .result
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vmux_test::TempDir;

    use super::*;

    struct Profile {
        dir: TempDir,
    }

    impl Profile {
        fn with_cached_script() -> Self {
            let dir = TempDir::new("vmux-ext-sw-cache").unwrap();
            let profile = Self { dir };
            fs::create_dir_all(profile.script_cache().parent().unwrap()).unwrap();
            fs::write(profile.script_cache(), "cached background.js").unwrap();
            profile
        }

        fn cache(&self) -> ServiceWorkerCache {
            ServiceWorkerCache::from(self.dir.path())
        }

        fn reconcile(&self, prepared: &[PreparedRuntime]) -> Result<(), String> {
            let cache = self.cache();
            <()>::try_from(ReconcileServiceWorkerCache {
                cache: &cache,
                prepared,
            })
        }

        fn script_cache(&self) -> PathBuf {
            self.dir
                .path()
                .join("Default")
                .join(ServiceWorkerCache::SERVICE_WORKER_DIR)
                .join("ScriptCache")
                .join("entry_0")
        }

        fn legacy_marker(&self) -> PathBuf {
            self.dir
                .path()
                .join("Default")
                .join(ServiceWorkerCache::LEGACY_RUNTIME_MARKER)
        }
    }

    #[test]
    fn a_profile_that_predates_the_fingerprint_loses_its_cached_scripts() {
        let profile = Profile::with_cached_script();
        fs::write(profile.legacy_marker(), "nngceckbapebfimnlniiiahkandclblb").unwrap();

        profile
            .reconcile(&[PreparedRuntime::fixture(
                "nngceckbapebfimnlniiiahkandclblb",
                "runtime-hash",
            )])
            .unwrap();

        assert!(!profile.script_cache().exists());
        assert!(!profile.legacy_marker().exists());
    }

    #[test]
    fn a_reinstalled_extension_loses_the_scripts_cached_for_its_previous_package() {
        let profile = Profile::with_cached_script();
        let cache = profile.cache();
        <()>::try_from(ReconcileServiceWorkerCache {
            cache: &cache,
            prepared: &[PreparedRuntime::fixture("bitwarden", "runtime-2026.7.0")],
        })
        .unwrap();
        fs::create_dir_all(profile.script_cache().parent().unwrap()).unwrap();
        fs::write(profile.script_cache(), "cached background.js").unwrap();

        <()>::try_from(ReconcileServiceWorkerCache {
            cache: &cache,
            prepared: &[PreparedRuntime::fixture("bitwarden", "runtime-2026.5.1")],
        })
        .unwrap();

        assert!(!profile.script_cache().exists());
    }

    #[test]
    fn an_unchanged_extension_set_keeps_the_cached_scripts() {
        let profile = Profile::with_cached_script();
        let cache = profile.cache();
        let prepared = [
            PreparedRuntime::fixture("bitwarden", "runtime-hash"),
            PreparedRuntime::fixture("vimium", "other-hash"),
        ];
        <()>::try_from(ReconcileServiceWorkerCache {
            cache: &cache,
            prepared: &prepared,
        })
        .unwrap();
        fs::create_dir_all(profile.script_cache().parent().unwrap()).unwrap();
        fs::write(profile.script_cache(), "cached background.js").unwrap();

        <()>::try_from(ReconcileServiceWorkerCache {
            cache: &cache,
            prepared: &prepared,
        })
        .unwrap();

        assert!(profile.script_cache().exists());
    }

    #[test]
    fn the_fingerprint_ignores_the_order_extensions_were_prepared_in() {
        let profile = Profile::with_cached_script();
        let cache = profile.cache();
        <()>::try_from(ReconcileServiceWorkerCache {
            cache: &cache,
            prepared: &[
                PreparedRuntime::fixture("bitwarden", "runtime-hash"),
                PreparedRuntime::fixture("vimium", "other-hash"),
            ],
        })
        .unwrap();
        fs::create_dir_all(profile.script_cache().parent().unwrap()).unwrap();
        fs::write(profile.script_cache(), "cached background.js").unwrap();

        <()>::try_from(ReconcileServiceWorkerCache {
            cache: &cache,
            prepared: &[
                PreparedRuntime::fixture("vimium", "other-hash"),
                PreparedRuntime::fixture("bitwarden", "runtime-hash"),
            ],
        })
        .unwrap();

        assert!(profile.script_cache().exists());
    }
}
