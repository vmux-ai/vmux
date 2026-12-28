use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::task::Waker;

use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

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
    #[serde(default = "ToolsManifestVersion::current")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub packages: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "DotfilesManifest::is_empty")]
    pub dotfiles: DotfilesManifest,
}

#[derive(Clone, Copy)]
struct ToolsManifestVersion(u32);

impl ToolsManifestVersion {
    const CURRENT: Self = Self(ToolsManifest::VERSION);

    fn current() -> u32 {
        Self::CURRENT.0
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolsManifestError {
    Parse(String),
    Encode(String),
    UnsupportedVersion(u32),
    Migration(crate::storage::LegacyMigrationError),
    Io(String),
}

impl fmt::Display for ToolsManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(detail) | Self::Encode(detail) | Self::Io(detail) => {
                formatter.write_str(detail)
            }
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported tools manifest version: {version}")
            }
            Self::Migration(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for ToolsManifestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Migration(error) => Some(error),
            _ => None,
        }
    }
}

impl From<crate::storage::LegacyMigrationError> for ToolsManifestError {
    fn from(error: crate::storage::LegacyMigrationError) -> Self {
        Self::Migration(error)
    }
}

impl ToolsManifest {
    const VERSION: u32 = 1;

    pub fn parse(source: &str) -> Result<Self, ToolsManifestError> {
        let manifest: Self =
            ron::from_str(source).map_err(|error| ToolsManifestError::Parse(error.to_string()))?;
        if manifest.version != Self::VERSION {
            return Err(ToolsManifestError::UnsupportedVersion(manifest.version));
        }
        Ok(manifest.normalized())
    }

    pub fn read(path: &Path) -> Result<Self, ToolsManifestError> {
        if path.file_name().and_then(|name| name.to_str()) == Some("tools.ron")
            && let Some(config_dir) = path.parent()
        {
            crate::storage::LegacyToolsMigration(config_dir).migrate()?;
        }
        if !path.is_file() {
            return Ok(Self::default());
        }
        let source = crate::storage::LocalFs(path)
            .read_to_string()
            .map_err(|error| ToolsManifestError::Io(error.to_string()))?;
        Self::parse(&source)
    }

    pub fn with_package(mut self, provider: &str, name: &str, enabled: bool) -> Self {
        if enabled {
            let packages = self.packages.entry(provider.to_string()).or_default();
            if !packages.iter().any(|package| package == name) {
                packages.push(name.to_string());
            }
        } else if let Some(packages) = self.packages.get_mut(provider) {
            packages.retain(|package| package != name);
            if packages.is_empty() {
                self.packages.remove(provider);
            }
        }
        self.normalized()
    }

    pub fn with_dotfile_package(mut self, name: &str, enabled: bool) -> Self {
        if enabled {
            if !self.dotfiles.packages.iter().any(|package| package == name) {
                self.dotfiles.packages.push(name.to_string());
            }
        } else {
            self.dotfiles.packages.retain(|package| package != name);
        }
        self.normalized()
    }

    pub(crate) fn normalized(mut self) -> Self {
        self.packages.retain(|_, packages| {
            packages.sort_by_key(|package| package.to_ascii_lowercase());
            packages.dedup();
            !packages.is_empty()
        });
        self.dotfiles
            .packages
            .sort_by_key(|package| package.to_ascii_lowercase());
        self.dotfiles.packages.dedup();
        self
    }
}

impl TryFrom<&ToolsManifest> for String {
    type Error = String;

    fn try_from(manifest: &ToolsManifest) -> Result<Self, Self::Error> {
        let mut manifest = manifest.clone().normalized();
        manifest.version = ToolsManifest::VERSION;
        let pretty = ron::ser::PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut source =
            ron::ser::to_string_pretty(&manifest, pretty).map_err(|error| error.to_string())?;
        source.push('\n');
        Ok(source)
    }
}

pub(crate) struct BrewPackageNames<'a>(pub(crate) &'a mut Vec<String>);

impl BrewPackageNames<'_> {
    pub(crate) fn is_valid(name: &str) -> bool {
        !name.is_empty()
            && !name.starts_with('-')
            && !name.contains("..")
            && name.bytes().all(|byte| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'@' | b'.' | b'_' | b'+' | b'/' | b'-')
            })
    }

    pub(crate) fn normalize(self) {
        for name in self.0.iter_mut() {
            let trimmed = name.trim();
            if trimmed.len() != name.len() {
                *name = trimmed.to_string();
            }
        }
        self.0.retain(|name| Self::is_valid(name));
        self.0.sort_by_key(|name| name.to_ascii_lowercase());
        self.0.dedup();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolStorePaths {
    config_dir: PathBuf,
    home: PathBuf,
}

impl ToolStorePaths {
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn root(&self) -> PathBuf {
        self.config_dir.join("tools")
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.config_dir.join("tools.ron")
    }

    pub fn brewfile_path(&self) -> PathBuf {
        self.root().join("Brewfile")
    }

    pub fn dotfiles_dir(&self) -> PathBuf {
        self.root().join("dotfiles")
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn expand_user_path(&self, path: &Path) -> Result<PathBuf, ToolsManifestError> {
        if let Ok(relative) = path.strip_prefix("~") {
            return Ok(self.home.join(relative));
        }
        if path.is_absolute() {
            Ok(path.to_path_buf())
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .map_err(|error| ToolsManifestError::Io(error.to_string()))
        }
    }

    pub fn write_manifest(&self, manifest: &ToolsManifest) -> Result<(), ToolsManifestError> {
        let source = String::try_from(manifest).map_err(ToolsManifestError::Encode)?;
        vmux_path::AtomicFile::write(self.manifest_path(), source.as_bytes())
            .map_err(|error| ToolsManifestError::Io(error.to_string()))
    }
}

#[derive(Clone, Debug)]
pub struct ToolStoreExecution(Arc<Execution>);

impl ToolStoreExecution {
    #[cfg(any(not(target_os = "ios"), test))]
    pub fn is_busy(&self) -> bool {
        self.0.permit.try_acquire().is_err()
    }

    pub fn lease(&self) -> Option<Lease> {
        Some(Lease {
            execution: Arc::clone(&self.0),
            guard: Some(Arc::new(
                Arc::clone(&self.0.permit).try_acquire_owned().ok()?,
            )),
        })
    }

    #[cfg(any(not(target_os = "ios"), test))]
    pub async fn lease_async(&self) -> Lease {
        Lease {
            execution: Arc::clone(&self.0),
            guard: Arc::clone(&self.0.permit)
                .acquire_owned()
                .await
                .ok()
                .map(Arc::new),
        }
    }

    pub fn owns_lease(&self, lease: &Lease) -> bool {
        Arc::ptr_eq(&self.0, &lease.execution)
    }

    #[cfg(any(not(target_os = "ios"), test))]
    pub fn bind_waker(&self, waker: Waker) {
        let mut current = self.0.waker.lock().unwrap_or_else(PoisonError::into_inner);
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
}

#[derive(Component, Clone, Debug)]
pub struct ToolStore {
    pub paths: ToolStorePaths,
    pub execution: ToolStoreExecution,
}

impl PartialEq for ToolStore {
    fn eq(&self, other: &Self) -> bool {
        self.paths == other.paths
    }
}

impl Eq for ToolStore {}

#[derive(Clone)]
pub struct Lease {
    execution: Arc<Execution>,
    guard: Option<Arc<OwnedSemaphorePermit>>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.guard.take();
        let waker = self
            .execution
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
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
        let mut executions = EXECUTIONS
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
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
        let execution = ToolStoreExecution(Execution::for_root(&config_dir.join("tools")));
        Self {
            paths: ToolStorePaths {
                config_dir,
                home: home.into(),
            },
            execution,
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
                execution: Arc::downgrade(&store.execution.0),
                sender,
            }))
        }
    }

    impl std::task::Wake for Notify {
        fn wake(self: Arc<Self>) {
            let available = self
                .execution
                .upgrade()
                .is_some_and(|execution| execution.permit.try_acquire().is_ok());
            let _ = self.sender.try_send(available);
        }
    }

    #[test]
    fn releasing_a_store_lease_notifies_after_the_store_is_available() {
        let root = tempfile::tempdir().unwrap();
        let store = ToolStore::new(root.path(), root.path());
        let other = ToolStore::new(root.path(), root.path());
        let lease = store.execution.lease().unwrap();
        let (sender, receiver) = std::sync::mpsc::sync_channel(8);
        let waker = Notify::waker(&other, sender);
        other.execution.bind_waker(waker.clone());
        assert!(receiver.try_recv().is_err());
        drop(lease);
        assert!(
            receiver
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap()
        );
        other.execution.bind_waker(waker);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn registering_after_lease_release_does_not_lose_the_available_notification() {
        let root = tempfile::tempdir().unwrap();
        let store = ToolStore::new(root.path(), root.path());
        drop(store.execution.lease().unwrap());
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        store.execution.bind_waker(Notify::waker(&store, sender));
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
        let held = store.execution.lease().unwrap();
        let pool = bevy_tasks::TaskPoolBuilder::new().num_threads(1).build();
        let (started_tx, started_rx) = std::sync::mpsc::sync_channel(1);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let waiting = pool.spawn(async move {
            started_tx.send(()).unwrap();
            let _lease = other.execution.lease_async().await;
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
