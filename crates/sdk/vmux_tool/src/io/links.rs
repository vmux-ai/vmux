use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::{Commands, Component as EcsComponent, IntoScheduleConfigs, Query, Res};
use bevy_ecs::world::DeferredWorld;
use directory::{
    DisplacedEntry, NativeDirectory, OwnedDirectory, OwnedDirectoryRemoved, PrivateCleanup,
    UnverifiedDirectory,
};
use paths::{LinkMatch, LinkPaths, RelativeLink};
use vmux_ecs::channel::{AsyncChannel, ChannelSender};
use vmux_ecs::{JobWake, OperationPolicy, OperationState};
use vmux_job::{CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskSpawned};

use super::{CleanupIoData, CleanupIoFilter, PendingIoData, PendingIoFilter};
use crate::platform::{DirectoryLocation, OpenedEntry, SymlinkedAt};

mod directory;
mod paths;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests;

pub(super) struct LinksIoPlugin;

impl Plugin for LinksIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<CleanupPathOutcome>::default(),
            WorkerTaskPlugin::<LinkPathOutcome>::default(),
            WorkerTaskPlugin::<UnlinkPathOutcome>::default(),
        ))
        .add_systems(
            Update,
            (submit_cleanup, submit_create, submit_remove).in_set(JobSet::Submit),
        )
        .add_systems(
            PostUpdate,
            (
                cleanup_request::<CleanupPath>,
                cleanup_request::<LinkPath>,
                cleanup_request::<UnlinkPath>,
            )
                .in_set(JobSet::Cleanup),
        );
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

fn cleanup_request<In: EcsComponent>(
    requests: Query<CleanupIoData, CleanupIoFilter<In>>,
    mut commands: Commands,
) {
    for row in &requests {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<In>();
        }
    }
}

#[derive(Clone, Default)]
pub struct PathReceipt(Arc<Receipt>);

struct Receipt {
    changed: AtomicBool,
    directories_tx: ChannelSender<OwnedDirectory>,
    directories_rx: AsyncChannel<OwnedDirectory>,
    directories_len: AtomicUsize,
    displaced_tx: ChannelSender<DisplacedEntry>,
    displaced_rx: AsyncChannel<DisplacedEntry>,
    displaced_len: AtomicUsize,
    unverified_tx: ChannelSender<UnverifiedDirectory>,
    unverified_rx: AsyncChannel<UnverifiedDirectory>,
    unverified_len: AtomicUsize,
    private_tx: ChannelSender<PrivateCleanup>,
    private_rx: AsyncChannel<PrivateCleanup>,
    private_len: AtomicUsize,
}

impl Default for Receipt {
    fn default() -> Self {
        let (directories_tx, directories_rx) = ChannelSender::unbounded();
        let (displaced_tx, displaced_rx) = ChannelSender::unbounded();
        let (unverified_tx, unverified_rx) = ChannelSender::unbounded();
        let (private_tx, private_rx) = ChannelSender::unbounded();
        Self {
            changed: AtomicBool::new(false),
            directories_tx,
            directories_rx,
            directories_len: AtomicUsize::new(0),
            displaced_tx,
            displaced_rx,
            displaced_len: AtomicUsize::new(0),
            unverified_tx,
            unverified_rx,
            unverified_len: AtomicUsize::new(0),
            private_tx,
            private_rx,
            private_len: AtomicUsize::new(0),
        }
    }
}

impl TryFrom<&Receipt> for () {
    type Error = String;

    fn try_from(receipt: &Receipt) -> Result<Self, Self::Error> {
        let mut pending = receipt.private_rx.drain();
        while let Some(directory) = pending.pop() {
            if let Err(error) = <()>::try_from(&directory) {
                pending.push(directory);
                for item in pending {
                    let _ = receipt.private_tx.send(item);
                }
                return Err(error.to_string());
            }
            receipt.private_len.fetch_sub(1, Ordering::AcqRel);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathReceiptStatus {
    pub changed: bool,
    pub pending: bool,
}

impl From<&PathReceipt> for PathReceiptStatus {
    fn from(receipt: &PathReceipt) -> Self {
        let pending = receipt.0.directories_len.load(Ordering::Acquire) > 0
            || receipt.0.displaced_len.load(Ordering::Acquire) > 0
            || receipt.0.unverified_len.load(Ordering::Acquire) > 0
            || receipt.0.private_len.load(Ordering::Acquire) > 0;
        Self {
            changed: receipt.0.changed.load(Ordering::Acquire),
            pending,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathReceiptCommit;

impl From<&PathReceipt> for PathReceiptCommit {
    fn from(receipt: &PathReceipt) -> Self {
        let drained = receipt.0.directories_rx.drain();
        receipt
            .0
            .directories_len
            .fetch_sub(drained.len(), Ordering::AcqRel);
        Self
    }
}

impl From<&PathReceipt> for PathChanged {
    fn from(receipt: &PathReceipt) -> Self {
        receipt.0.changed.store(true, Ordering::Release);
        Self(true)
    }
}

impl TryFrom<&PathReceipt> for PathReceipt {
    type Error = String;

    fn try_from(handle: &PathReceipt) -> Result<Self, Self::Error> {
        let receipt = &*handle.0;
        let mut unverified = receipt.unverified_rx.drain();
        while let Some(directory) = unverified.pop() {
            if let Err(error) = <()>::try_from(&directory) {
                unverified.push(directory);
                for item in unverified {
                    let _ = receipt.unverified_tx.send(item);
                }
                return Err(error.to_string());
            }
            receipt.unverified_len.fetch_sub(1, Ordering::AcqRel);
        }
        let mut displaced = receipt.displaced_rx.drain();
        while let Some(entry) = displaced.pop() {
            if let Err(error) = <()>::try_from(&entry) {
                displaced.push(entry);
                for item in displaced {
                    let _ = receipt.displaced_tx.send(item);
                }
                return Err(error.to_string());
            }
            receipt.displaced_len.fetch_sub(1, Ordering::AcqRel);
        }
        <()>::try_from(receipt)?;
        let mut directories = receipt.directories_rx.drain();
        while let Some(directory) = directories.pop() {
            if let Err(error) = OwnedDirectoryRemoved::try_from((handle, &directory)) {
                directories.push(directory);
                for item in directories {
                    let _ = receipt.directories_tx.send(item);
                }
                return Err(error.to_string());
            }
            if let Err(error) = <()>::try_from(receipt) {
                directories.push(directory);
                for item in directories {
                    let _ = receipt.directories_tx.send(item);
                }
                return Err(error);
            }
            receipt.directories_len.fetch_sub(1, Ordering::AcqRel);
        }
        <()>::try_from(receipt)?;
        Ok(handle.clone())
    }
}

#[derive(Clone, Copy)]
pub struct PathChanged(pub bool);

#[derive(EcsComponent, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct CleanupPath {
    pub receipt: PathReceipt,
}

#[derive(EcsComponent)]
pub struct CleanupPathOutcome(pub Result<PathChanged, String>);

fn submit_cleanup(
    pending: Query<PendingIoData<CleanupPath>, PendingIoFilter<CleanupPathOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<CleanupPath>();
            continue;
        }
        if row.policy == Some(&OperationPolicy::SerializePerTarget) && !row.admitted {
            continue;
        }
        let entity = row.entity;
        let receipt = row.job.receipt.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                CleanupPathOutcome(PathReceipt::try_from(&receipt).map(|_| PathChanged(false)))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<CleanupPath>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(EcsComponent, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct LinkPath {
    pub source: PathBuf,
    pub source_may_be_missing: bool,
    pub target: PathBuf,
    pub boundary: Option<PathBuf>,
    pub receipt: PathReceipt,
}

#[derive(EcsComponent)]
pub struct LinkPathOutcome(pub Result<PathChanged, String>);

fn submit_create(
    pending: Query<PendingIoData<LinkPath>, PendingIoFilter<LinkPathOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<LinkPath>();
            continue;
        }
        if row.policy == Some(&OperationPolicy::SerializePerTarget) && !row.admitted {
            continue;
        }
        let entity = row.entity;
        let job = row.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                LinkPathOutcome((|| {
                    if bool::from(&cancel) {
                        return Err("link creation canceled".into());
                    }
                    let source = if job.boundary.is_some() && !job.source_may_be_missing {
                        job.source.canonicalize().map_err(|e| e.to_string())?
                    } else {
                        job.source
                    };
                    let pair = LinkPaths::try_from((source, job.target, job.boundary))?;
                    let parent = NativeDirectory::try_from((&pair, true, &job.receipt, &cancel))
                        .map_err(|e| e.to_string())?;
                    let dir = &*parent.file;
                    let name = OsString::try_from(&pair)?;
                    let entry_name = name.as_os_str();
                    match OpenedEntry::try_from((dir, entry_name)) {
                        Ok(entry) => {
                            let meta = entry.0.metadata().map_err(|e| e.to_string())?;
                            if meta.file_type().is_symlink()
                                && bool::try_from(LinkMatch {
                                    directory: &parent,
                                    name: &name,
                                    original_parent: &parent,
                                    source: &pair.source,
                                })?
                            {
                                return Ok(PathChanged(false));
                            }
                            return Err(format!(
                                "link target is occupied: {}",
                                pair.target.display()
                            ));
                        }
                        Err(e) if e.kind() == ErrorKind::NotFound => {}
                        Err(e) => return Err(e.to_string()),
                    }
                    if bool::from(&cancel) {
                        return Err("link creation canceled".into());
                    }
                    let location = DirectoryLocation::try_from(dir)
                        .map_err(|e| e.to_string())?
                        .0;
                    let relative = PathBuf::from(RelativeLink {
                        from: &location,
                        to: &pair.source,
                    });
                    match SymlinkedAt::try_from((dir, relative.as_path(), entry_name)) {
                        Ok(_) => Ok(PathChanged::from(&job.receipt)),
                        Err(e)
                            if e.kind() == ErrorKind::AlreadyExists
                                && bool::try_from(LinkMatch {
                                    directory: &parent,
                                    name: &name,
                                    original_parent: &parent,
                                    source: &pair.source,
                                })? =>
                        {
                            Ok(PathChanged(false))
                        }
                        Err(e) => Err(e.to_string()),
                    }
                })())
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<LinkPath>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(EcsComponent, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct UnlinkPath {
    pub source: PathBuf,
    pub target: PathBuf,
    pub boundary: Option<PathBuf>,
    pub receipt: PathReceipt,
}

#[derive(EcsComponent)]
pub struct UnlinkPathOutcome(pub Result<PathChanged, String>);

fn submit_remove(
    pending: Query<PendingIoData<UnlinkPath>, PendingIoFilter<UnlinkPathOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<UnlinkPath>();
            continue;
        }
        if row.policy == Some(&OperationPolicy::SerializePerTarget) && !row.admitted {
            continue;
        }
        let entity = row.entity;
        let job = row.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if bool::from(&cancel) {
                        return Err("link removal canceled".into());
                    }
                    let pair = LinkPaths::try_from((job.source, job.target, job.boundary))?;
                    let parent =
                        match NativeDirectory::try_from((&pair, false, &job.receipt, &cancel)) {
                            Ok(parent) => parent,
                            Err(error) if error.kind() == ErrorKind::NotFound => {
                                return Ok(PathChanged(false));
                            }
                            Err(error) => return Err(error.to_string()),
                        };
                    let name = OsString::try_from(&pair)?;
                    let original = match OpenedEntry::try_from((&*parent.file, name.as_os_str())) {
                        Ok(entry) => entry.0,
                        Err(error) if error.kind() == ErrorKind::NotFound => {
                            return Ok(PathChanged(false));
                        }
                        Err(error) => return Err(error.to_string()),
                    };
                    if !original
                        .metadata()
                        .map_err(|error| error.to_string())?
                        .file_type()
                        .is_symlink()
                        || !bool::try_from(LinkMatch {
                            directory: &parent,
                            name: &name,
                            original_parent: &parent,
                            source: &pair.source,
                        })?
                    {
                        return Ok(PathChanged(false));
                    }
                    PathChanged::try_from((&job.receipt, &pair, parent, name, original, &cancel))
                })();
                UnlinkPathOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<UnlinkPath>()
                .try_insert(OperationState::Running);
        }
    }
}
