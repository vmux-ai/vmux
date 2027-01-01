use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
#[cfg(any(not(target_os = "ios"), test))]
use std::future::Future;
use std::ops::Not;
use std::path::{Path, PathBuf};
#[cfg(any(not(target_os = "ios"), test))]
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::task::Waker;
#[cfg(any(not(target_os = "ios"), test))]
use std::task::{Context, Poll};

use bevy_ecs::prelude::Component;
use ron::ser::{self, PrettyConfig};
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use vmux_path::BoundedRegular;

use crate::storage::{LegacyToolsMigration, MAX_CONFIG_READ_BYTES, Migrated};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DotfilesManifest {
    #[serde(default)]
    pub packages: Vec<String>,
}

impl Not for &DotfilesManifest {
    type Output = bool;

    fn not(self) -> Self::Output {
        self.packages.is_empty()
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolsManifest {
    pub version: u32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub packages: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dotfiles: DotfilesManifest,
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

impl Error for ToolsManifestError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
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

impl From<&mut ToolsManifest> for () {
    fn from(manifest: &mut ToolsManifest) -> Self {
        manifest.packages.retain(|_, packages| {
            packages.sort_by_key(|package| package.to_ascii_lowercase());
            packages.dedup();
            !packages.is_empty()
        });
        manifest
            .dotfiles
            .packages
            .sort_by_key(|package| package.to_ascii_lowercase());
        manifest.dotfiles.packages.dedup();
    }
}

impl TryFrom<&str> for ToolsManifest {
    type Error = ToolsManifestError;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let mut manifest: Self =
            ron::from_str(source).map_err(|error| ToolsManifestError::Parse(error.to_string()))?;
        if manifest.version != Self::VERSION {
            return Err(ToolsManifestError::UnsupportedVersion(manifest.version));
        }
        let () = (&mut manifest).into();
        Ok(manifest)
    }
}

impl ToolsManifest {
    const VERSION: u32 = 1;
}

impl TryFrom<&PathBuf> for ToolsManifest {
    type Error = ToolsManifestError;

    fn try_from(path: &PathBuf) -> Result<Self, Self::Error> {
        Self::try_from(path.as_path())
    }
}

impl TryFrom<&Path> for ToolsManifest {
    type Error = ToolsManifestError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        if path.file_name().and_then(|name| name.to_str()) == Some("tools.ron")
            && let Some(config_dir) = path.parent()
        {
            let _ = Migrated::try_from(&LegacyToolsMigration(config_dir))?;
        }
        if !path.is_file() {
            return Ok(Self::default());
        }
        let source = String::try_from(BoundedRegular(path, MAX_CONFIG_READ_BYTES))
            .map_err(|error| ToolsManifestError::Io(error.to_string()))?;
        Self::try_from(source.as_str())
    }
}

impl From<(Self, &str, &str, bool)> for ToolsManifest {
    fn from((mut manifest, provider, name, enabled): (Self, &str, &str, bool)) -> Self {
        if enabled {
            let packages = manifest.packages.entry(provider.to_string()).or_default();
            if !packages.iter().any(|package| package == name) {
                packages.push(name.to_string());
            }
        } else if let Some(packages) = manifest.packages.get_mut(provider) {
            packages.retain(|package| package != name);
            if packages.is_empty() {
                manifest.packages.remove(provider);
            }
        }
        let () = (&mut manifest).into();
        manifest
    }
}

impl From<(Self, &str, bool)> for ToolsManifest {
    fn from((mut manifest, name, enabled): (Self, &str, bool)) -> Self {
        if enabled {
            if !manifest
                .dotfiles
                .packages
                .iter()
                .any(|package| package == name)
            {
                manifest.dotfiles.packages.push(name.to_string());
            }
        } else {
            manifest.dotfiles.packages.retain(|package| package != name);
        }
        let () = (&mut manifest).into();
        manifest
    }
}

impl TryFrom<&ToolsManifest> for String {
    type Error = String;

    fn try_from(manifest: &ToolsManifest) -> Result<Self, Self::Error> {
        let mut manifest = manifest.clone();
        let () = (&mut manifest).into();
        manifest.version = ToolsManifest::VERSION;
        let pretty = PrettyConfig::new()
            .struct_names(false)
            .separate_tuple_members(true);
        let mut source =
            ser::to_string_pretty(&manifest, pretty).map_err(|error| error.to_string())?;
        source.push('\n');
        Ok(source)
    }
}

pub(crate) struct BrewPackageNames<'a>(pub(crate) &'a mut Vec<String>);

impl From<BrewPackageNames<'_>> for () {
    fn from(names: BrewPackageNames<'_>) -> Self {
        for name in names.0.iter_mut() {
            let trimmed = name.trim();
            if trimmed.len() != name.len() {
                *name = trimmed.to_string();
            }
        }
        names.0.retain(|name| {
            !name.is_empty()
                && !name.starts_with('-')
                && !name.contains("..")
                && name.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(byte, b'@' | b'.' | b'_' | b'+' | b'/' | b'-')
                })
        });
        names.0.sort_by_key(|name| name.to_ascii_lowercase());
        names.0.dedup();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorePaths {
    pub config_dir: PathBuf,
    pub home: PathBuf,
}

#[derive(Clone, Copy, Debug)]
pub struct ManifestWrite<'a>(pub &'a StorePaths, pub &'a ToolsManifest);

impl TryFrom<ManifestWrite<'_>> for () {
    type Error = ToolsManifestError;

    fn try_from(ManifestWrite(paths, manifest): ManifestWrite<'_>) -> Result<Self, Self::Error> {
        let source = String::try_from(manifest).map_err(ToolsManifestError::Encode)?;
        vmux_path::AtomicPublication::from((
            paths.config_dir.join("tools.ron").as_path(),
            source.as_bytes(),
        ))
        .result
        .map_err(|error| ToolsManifestError::Io(error.to_string()))
    }
}

#[derive(Clone, Debug)]
pub struct StoreExecution(Arc<Execution>);

#[cfg(any(not(target_os = "ios"), test))]
impl From<&StoreExecution> for bool {
    fn from(execution: &StoreExecution) -> Self {
        execution.0.permit.try_acquire().is_err()
    }
}

impl TryFrom<&StoreExecution> for Lease {
    type Error = ();

    fn try_from(execution: &StoreExecution) -> Result<Self, Self::Error> {
        Ok(Self {
            execution: Arc::clone(&execution.0),
            guard: Some(Arc::new(
                Arc::clone(&execution.0.permit)
                    .try_acquire_owned()
                    .map_err(|_| ())?,
            )),
        })
    }
}

#[cfg(any(not(target_os = "ios"), test))]
pub struct LeaseAcquire(Pin<Box<dyn Future<Output = Lease> + Send>>);

#[cfg(any(not(target_os = "ios"), test))]
impl Future for LeaseAcquire {
    type Output = Lease;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().0.as_mut().poll(cx)
    }
}

#[cfg(any(not(target_os = "ios"), test))]
impl From<&StoreExecution> for LeaseAcquire {
    fn from(execution: &StoreExecution) -> Self {
        let execution = Arc::clone(&execution.0);
        Self(Box::pin(async move {
            let guard = Arc::clone(&execution.permit)
                .acquire_owned()
                .await
                .ok()
                .map(Arc::new);
            Lease { execution, guard }
        }))
    }
}

impl PartialEq<Lease> for StoreExecution {
    fn eq(&self, lease: &Lease) -> bool {
        Arc::ptr_eq(&self.0, &lease.execution)
    }
}

#[cfg(any(not(target_os = "ios"), test))]
#[derive(Clone, Copy, Debug)]
pub struct BoundStoreWaker;

#[cfg(any(not(target_os = "ios"), test))]
impl From<(&StoreExecution, Waker)> for BoundStoreWaker {
    fn from((execution, waker): (&StoreExecution, Waker)) -> Self {
        let mut current = execution
            .0
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if current
            .as_ref()
            .is_some_and(|current| current.will_wake(&waker))
        {
            return Self;
        }
        *current = Some(waker.clone());
        drop(current);
        if !bool::from(execution) {
            waker.wake();
        }
        Self
    }
}

#[derive(Component, Clone, Debug)]
pub struct Store {
    pub paths: StorePaths,
    pub execution: StoreExecution,
}

impl PartialEq for Store {
    fn eq(&self, other: &Self) -> bool {
        self.paths == other.paths
    }
}

impl Eq for Store {}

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

impl Default for Store {
    fn default() -> Self {
        let paths = vmux_profile::Paths::from(());
        Self::from((paths.config.clone(), vmux_profile::ToolHome::from(&paths).0))
    }
}

impl<A: Into<PathBuf>, B: Into<PathBuf>> From<(A, B)> for Store {
    fn from((config_dir, home): (A, B)) -> Self {
        let config_dir = config_dir.into();
        let root = PathBuf::from(vmux_path::PathIdentity::from(config_dir.join("tools")));
        let mut executions = EXECUTIONS
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        executions.retain(|_, execution| execution.strong_count() > 0);
        let shared = if let Some(execution) = executions.get(&root).and_then(Weak::upgrade) {
            execution
        } else {
            let execution = Arc::new(Execution {
                permit: Arc::new(Semaphore::new(1)),
                waker: Mutex::new(None),
            });
            executions.insert(root, Arc::downgrade(&execution));
            execution
        };
        drop(executions);
        Self {
            paths: StorePaths {
                config_dir,
                home: home.into(),
            },
            execution: StoreExecution(shared),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, SyncSender};
    use std::task::Wake;
    use std::time::Duration;

    use super::*;

    struct Notify {
        execution: Weak<Execution>,
        sender: SyncSender<bool>,
    }

    impl Notify {
        fn waker(store: &Store, sender: SyncSender<bool>) -> Waker {
            Waker::from(Arc::new(Self {
                execution: Arc::downgrade(&store.execution.0),
                sender,
            }))
        }
    }

    impl Wake for Notify {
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
        let store = Store::from((root.path(), root.path()));
        let other = Store::from((root.path(), root.path()));
        let lease = Lease::try_from(&store.execution).unwrap();
        let (sender, receiver) = mpsc::sync_channel(8);
        let waker = Notify::waker(&other, sender);
        let _ = BoundStoreWaker::from((&other.execution, waker.clone()));
        assert!(receiver.try_recv().is_err());
        drop(lease);
        assert!(receiver.recv_timeout(Duration::from_secs(2)).unwrap());
        let _ = BoundStoreWaker::from((&other.execution, waker));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn registering_after_lease_release_does_not_lose_the_available_notification() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::from((root.path(), root.path()));
        drop(Lease::try_from(&store.execution).unwrap());
        let (sender, receiver) = mpsc::sync_channel(1);
        let _ = BoundStoreWaker::from((&store.execution, Notify::waker(&store, sender)));
        assert!(receiver.recv_timeout(Duration::from_secs(2)).unwrap());
    }

    #[test]
    fn waiting_for_the_same_store_from_a_fresh_instance_does_not_block_the_worker_pool() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::from((root.path(), root.path()));
        let other = Store::from((root.path(), root.path()));
        let held = Lease::try_from(&store.execution).unwrap();
        let pool = bevy_tasks::TaskPoolBuilder::new().num_threads(1).build();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let waiting = pool.spawn(async move {
            started_tx.send(()).unwrap();
            let _lease = LeaseAcquire::from(&other.execution).await;
            ready_tx.send(()).unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let (progress_tx, progress_rx) = mpsc::sync_channel(1);
        let progress = pool.spawn(async move {
            progress_tx.send(()).unwrap();
        });
        progress_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(ready_rx.try_recv().is_err());
        drop(held);
        ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        drop((waiting, progress));
    }
}
