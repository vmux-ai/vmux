use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::task::Waker;

use async_lock::{Semaphore, SemaphoreGuardArc};
use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DotfilesManifest {
    #[serde(default)]
    pub packages: Vec<String>,
}

impl DotfilesManifest {
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolsManifest {
    #[serde(default = "ToolsManifestVersion::default")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub packages: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "DotfilesManifest::is_empty")]
    pub dotfiles: DotfilesManifest,
}

#[derive(Clone, Copy)]
struct ToolsManifestVersion;

impl ToolsManifestVersion {
    fn default() -> u32 {
        ToolsManifest::VERSION
    }
}

impl Default for ToolsManifest {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            packages: BTreeMap::new(),
            dotfiles: DotfilesManifest::default(),
        }
    }
}

impl ToolsManifest {
    const VERSION: u32 = 1;

    pub fn parse(source: &str) -> Result<Self, String> {
        let mut manifest: Self = ron::from_str(source).map_err(|error| error.to_string())?;
        if manifest.version != Self::VERSION {
            return Err(format!(
                "unsupported tools manifest version: {}",
                manifest.version
            ));
        }
        ToolsManifestMut(&mut manifest).normalize();
        Ok(manifest)
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        if path.file_name().and_then(|name| name.to_str()) == Some("tools.ron")
            && let Some(config_dir) = path.parent()
        {
            crate::driver::storage::LegacyToolsMigration::migrate_config_dir(config_dir)?;
        }
        if !path.is_file() {
            return Ok(Self::default());
        }
        let source =
            crate::driver::fs::LocalFs::read_to_string(path).map_err(|error| error.to_string())?;
        Self::parse(&source)
    }
}

impl TryFrom<&ToolsManifest> for String {
    type Error = String;

    fn try_from(manifest: &ToolsManifest) -> Result<Self, Self::Error> {
        let mut manifest = manifest.clone();
        manifest.version = ToolsManifest::VERSION;
        ToolsManifestMut(&mut manifest).normalize();
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut source =
            ron::ser::to_string_pretty(&manifest, pretty).map_err(|error| error.to_string())?;
        source.push('\n');
        Ok(source)
    }
}

#[derive(Clone, Copy)]
pub struct ToolsManifestOps<'a>(pub &'a ToolsManifest);

impl ToolsManifestOps<'_> {
    pub fn contains(self, provider: &str, name: &str) -> bool {
        self.0
            .packages
            .get(provider)
            .is_some_and(|packages| packages.iter().any(|package| package == name))
    }

    pub fn managed_packages(self, provider: &str) -> BTreeSet<String> {
        self.0
            .packages
            .get(provider)
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    }

    pub fn write_to(self, path: &Path) -> Result<(), String> {
        let source = String::try_from(self.0)?;
        vmux_path::AtomicFile::write(path, source.as_bytes()).map_err(|error| error.to_string())
    }

    pub(crate) fn valid_brew_package(name: &str) -> bool {
        !name.is_empty()
            && !name.starts_with('-')
            && !name.contains("..")
            && name.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'@' | b'.' | b'_' | b'+' | b'/' | b'-')
            })
    }

    pub(crate) fn normalize_names(names: &mut Vec<String>) {
        BrewPackageNames(names).normalize();
    }
}

pub struct ToolsManifestMut<'a>(pub &'a mut ToolsManifest);

impl ToolsManifestMut<'_> {
    pub fn set_package(&mut self, provider: &str, name: &str, enabled: bool) {
        if enabled {
            let packages = self.0.packages.entry(provider.to_string()).or_default();
            if !packages.iter().any(|package| package == name) {
                packages.push(name.to_string());
            }
        } else if let Some(packages) = self.0.packages.get_mut(provider) {
            packages.retain(|package| package != name);
            if packages.is_empty() {
                self.0.packages.remove(provider);
            }
        }
        self.normalize();
    }

    pub fn set_dotfile_package(&mut self, name: &str, enabled: bool) {
        if enabled {
            if !self
                .0
                .dotfiles
                .packages
                .iter()
                .any(|package| package == name)
            {
                self.0.dotfiles.packages.push(name.to_string());
            }
        } else {
            self.0.dotfiles.packages.retain(|package| package != name);
        }
        self.normalize();
    }

    pub(crate) fn add_packages(&mut self, provider: &str, names: &[String]) -> usize {
        let mut imported = 0;
        for name in names {
            imported += usize::from(!ToolsManifestOps(self.0).contains(provider, name));
            self.set_package(provider, name, true);
        }
        imported
    }

    pub(crate) fn normalize(&mut self) {
        self.0.packages.retain(|_, packages| {
            packages.sort_by_key(|package| package.to_ascii_lowercase());
            packages.dedup();
            !packages.is_empty()
        });
        self.0
            .dotfiles
            .packages
            .sort_by_key(|package| package.to_ascii_lowercase());
        self.0.dotfiles.packages.dedup();
    }
}

struct BrewPackageNames<'a>(&'a mut Vec<String>);

impl BrewPackageNames<'_> {
    fn normalize(self) {
        for name in self.0.iter_mut() {
            let trimmed = name.trim();
            if trimmed.len() != name.len() {
                *name = trimmed.to_string();
            }
        }
        self.0
            .retain(|name| ToolsManifestOps::valid_brew_package(name));
        self.0.sort_by_key(|name| name.to_ascii_lowercase());
        self.0.dedup();
    }
}

#[derive(Component, Clone, Debug)]
pub struct ToolStore {
    config_dir: PathBuf,
    home: PathBuf,
    execution: Arc<Execution>,
}

impl PartialEq for ToolStore {
    fn eq(&self, other: &Self) -> bool {
        self.config_dir == other.config_dir && self.home == other.home
    }
}

impl Eq for ToolStore {}

#[derive(Clone)]
pub struct Lease {
    execution: Arc<Execution>,
    guard: Option<Arc<SemaphoreGuardArc>>,
}

impl Lease {
    pub fn matches(&self, store: &ToolStore) -> bool {
        Arc::ptr_eq(&self.execution, &store.execution)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.guard.take();
        let waker = self.execution.waker.lock().unwrap().clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

#[derive(Debug)]
struct Execution {
    permit: Arc<Semaphore>,
    waker: Mutex<Option<Waker>>,
}

type Executions = Mutex<BTreeMap<PathBuf, Weak<Execution>>>;

static EXECUTIONS: OnceLock<Executions> = OnceLock::new();

impl Execution {
    fn for_root(root: &Path) -> Arc<Self> {
        let root = vmux_path::PathIdentity::resolve(root)
            .as_path()
            .to_path_buf();
        let mut executions = EXECUTIONS.get_or_init(Mutex::default).lock().unwrap();
        executions.retain(|_, execution| execution.strong_count() > 0);
        if let Some(execution) = executions.get(&root).and_then(Weak::upgrade) {
            return execution;
        }
        let execution = Arc::new(Self {
            permit: Arc::new(Semaphore::new(1)),
            waker: Mutex::new(None),
        });
        executions.insert(root, Arc::downgrade(&execution));
        execution
    }
}

impl Default for ToolStore {
    fn default() -> Self {
        Self::current()
    }
}

impl ToolStore {
    pub fn current() -> Self {
        let paths = vmux_profile::ProfilePaths::current();
        Self::new(paths.config(), paths.tool_home())
    }

    pub fn new(config_dir: impl Into<PathBuf>, home: impl Into<PathBuf>) -> Self {
        let config_dir = config_dir.into();
        let execution = Execution::for_root(&config_dir.join("tools"));
        Self {
            config_dir,
            home: home.into(),
            execution,
        }
    }
}

#[derive(Clone, Copy)]
pub struct ToolStoreOps<'a>(pub &'a ToolStore);

impl<'a> ToolStoreOps<'a> {
    #[cfg(any(not(target_os = "ios"), test))]
    pub fn is_busy(self) -> bool {
        self.0.execution.permit.try_acquire().is_none()
    }

    pub fn lease(self) -> Option<Lease> {
        Some(Lease {
            execution: Arc::clone(&self.0.execution),
            guard: Some(Arc::new(self.0.execution.permit.try_acquire_arc()?)),
        })
    }

    #[cfg(any(not(target_os = "ios"), test))]
    pub async fn lease_async(self) -> Lease {
        Lease {
            execution: Arc::clone(&self.0.execution),
            guard: Some(Arc::new(self.0.execution.permit.acquire_arc().await)),
        }
    }

    #[cfg(any(not(target_os = "ios"), test))]
    pub fn bind_waker(self, waker: Waker) {
        let mut current = self.0.execution.waker.lock().unwrap();
        if current
            .as_ref()
            .is_some_and(|current| current.will_wake(&waker))
        {
            return;
        }
        *current = Some(waker.clone());
        drop(current);
        if !self.is_busy() {
            waker.wake();
        }
    }

    pub fn config_dir(self) -> &'a Path {
        &self.0.config_dir
    }

    pub fn root(self) -> PathBuf {
        self.0.config_dir.join("tools")
    }

    pub fn manifest_path(self) -> PathBuf {
        self.0.config_dir.join("tools.ron")
    }

    pub fn brewfile_path(self) -> PathBuf {
        self.root().join("Brewfile")
    }

    pub fn dotfiles_dir(self) -> PathBuf {
        self.root().join("dotfiles")
    }

    pub fn home(self) -> &'a Path {
        &self.0.home
    }

    pub fn expand_user_path(self, path: &Path) -> Result<PathBuf, String> {
        if let Ok(relative) = path.strip_prefix("~") {
            return Ok(self.0.home.join(relative));
        }
        if path.is_absolute() {
            Ok(path.to_path_buf())
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .map_err(|error| error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Notify {
        execution: Weak<Execution>,
        sender: std::sync::mpsc::SyncSender<bool>,
    }

    impl Notify {
        fn waker(store: &ToolStore, sender: std::sync::mpsc::SyncSender<bool>) -> Waker {
            Waker::from(Arc::new(Self {
                execution: Arc::downgrade(&store.execution),
                sender,
            }))
        }
    }

    impl std::task::Wake for Notify {
        fn wake(self: Arc<Self>) {
            let available = self
                .execution
                .upgrade()
                .is_some_and(|execution| execution.permit.try_acquire().is_some());
            let _ = self.sender.try_send(available);
        }
    }

    #[test]
    fn releasing_a_store_lease_notifies_after_the_store_is_available() {
        let root = tempfile::tempdir().unwrap();
        let store = ToolStore::new(root.path(), root.path());
        let other = ToolStore::new(root.path(), root.path());
        let lease = ToolStoreOps(&store).lease().unwrap();
        let (sender, receiver) = std::sync::mpsc::sync_channel(8);
        let waker = Notify::waker(&other, sender);
        ToolStoreOps(&other).bind_waker(waker.clone());
        assert!(receiver.try_recv().is_err());
        drop(lease);
        assert!(
            receiver
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap()
        );
        ToolStoreOps(&other).bind_waker(waker);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn registering_after_lease_release_does_not_lose_the_available_notification() {
        let root = tempfile::tempdir().unwrap();
        let store = ToolStore::new(root.path(), root.path());
        drop(ToolStoreOps(&store).lease().unwrap());
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        ToolStoreOps(&store).bind_waker(Notify::waker(&store, sender));
        assert!(
            receiver
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap()
        );
    }

    #[test]
    fn waiting_for_the_same_store_from_a_fresh_instance_does_not_block_the_worker_pool() {
        let root = tempfile::tempdir().unwrap();
        let store = ToolStore::new(root.path(), root.path());
        let other = ToolStore::new(root.path(), root.path());
        let held = ToolStoreOps(&store).lease().unwrap();
        let pool = bevy_tasks::TaskPoolBuilder::new().num_threads(1).build();
        let (started_tx, started_rx) = std::sync::mpsc::sync_channel(1);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let waiting = pool.spawn(async move {
            started_tx.send(()).unwrap();
            let _lease = ToolStoreOps(&other).lease_async().await;
            ready_tx.send(()).unwrap();
        });
        started_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        let (progress_tx, progress_rx) = std::sync::mpsc::sync_channel(1);
        let progress = pool.spawn(async move {
            progress_tx.send(()).unwrap();
        });
        progress_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert!(ready_rx.try_recv().is_err());
        drop(held);
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        drop((waiting, progress));
    }
}
