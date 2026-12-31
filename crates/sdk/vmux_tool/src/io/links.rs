use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::mem;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::{Commands, Component as EcsComponent, IntoScheduleConfigs, Query, Res};
use bevy_ecs::world::DeferredWorld;
use directory::{
    DisplacedEntry, NativeDirectory, OwnedDirectory, PrivateCleanup, UnverifiedDirectory,
};
use paths::{LinkMatch, LinkPaths, RelativeLink};
use vmux_ecs::{JobWake, OperationPolicy, OperationState};
use vmux_job::{CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskSpawned};

use super::{CleanupIoData, CleanupIoFilter, PendingIoData, PendingIoFilter};
use crate::platform::{
    DirectoryLocation, ExclusiveRenameAt, OpenedEntry, SameFile, SymlinkedAt, UnlinkedAt,
};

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
pub struct PathReceipt(Arc<Mutex<Receipt>>);

#[derive(Default)]
struct Receipt {
    changed: bool,
    directories: Vec<OwnedDirectory>,
    displaced: Vec<DisplacedEntry>,
    unverified: Vec<UnverifiedDirectory>,
    private: Arc<Mutex<Vec<PrivateCleanup>>>,
}

impl TryFrom<&Receipt> for () {
    type Error = String;

    fn try_from(receipt: &Receipt) -> Result<Self, Self::Error> {
        let mut pending = {
            let mut queue = receipt.private.lock().map_err(|error| error.to_string())?;
            mem::take(&mut *queue)
        };
        while let Some(directory) = pending.pop() {
            if let Err(error) = <()>::try_from(&directory) {
                pending.push(directory);
                receipt
                    .private
                    .lock()
                    .map_err(|error| error.to_string())?
                    .extend(pending);
                return Err(error.to_string());
            }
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
        let receipt = receipt.0.lock().unwrap_or_else(PoisonError::into_inner);
        let pending = !receipt.directories.is_empty()
            || !receipt.displaced.is_empty()
            || !receipt.unverified.is_empty()
            || !receipt
                .private
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty();
        Self {
            changed: receipt.changed,
            pending,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathReceiptCommit;

impl From<&PathReceipt> for PathReceiptCommit {
    fn from(receipt: &PathReceipt) -> Self {
        receipt
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .directories
            .clear();
        Self
    }
}

impl From<&PathReceipt> for PathChanged {
    fn from(receipt: &PathReceipt) -> Self {
        receipt
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .changed = true;
        Self(true)
    }
}

impl TryFrom<(&PathReceipt, NativeDirectory)> for OwnedDirectory {
    type Error = io::Error;

    fn try_from((receipt, parent): (&PathReceipt, NativeDirectory)) -> io::Result<Self> {
        let mut receipt = receipt
            .0
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let Receipt {
            unverified,
            private,
            ..
        } = &mut *receipt;
        Self::try_from((parent, unverified, &*private))
    }
}

impl TryFrom<&PathReceipt> for PathReceipt {
    type Error = String;

    fn try_from(handle: &PathReceipt) -> Result<Self, Self::Error> {
        let mut receipt = handle.0.lock().map_err(|error| error.to_string())?;
        while let Some(directory) = receipt.unverified.pop() {
            if let Err(error) = <()>::try_from(&directory) {
                receipt.unverified.push(directory);
                return Err(error.to_string());
            }
        }
        while let Some(entry) = receipt.displaced.pop() {
            if let Err(error) = <()>::try_from(&entry) {
                receipt.displaced.push(entry);
                return Err(error.to_string());
            }
        }
        <()>::try_from(&*receipt)?;
        while let Some(directory) = receipt.directories.pop() {
            let step: io::Result<()> = (|| {
                let current = match OpenedEntry::try_from((
                    &*directory.parent.file,
                    directory.name.as_os_str(),
                )) {
                    Ok(current) => current.0,
                    Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
                    Err(error) => return Err(error),
                };
                if !SameFile::try_from((&current, &*directory.directory.file))?.0 {
                    return Ok(());
                }
                let slot = {
                    let Receipt {
                        unverified,
                        private,
                        ..
                    } = &mut *receipt;
                    OwnedDirectory::try_from((directory.parent.clone(), unverified, &*private))?
                };
                let holder = OsString::from("entry");
                ExclusiveRenameAt::try_from((
                    &*directory.parent.file,
                    directory.name.as_os_str(),
                    &*slot.directory.file,
                    holder.as_os_str(),
                ))?;
                let entry = DisplacedEntry {
                    parent: directory.parent.clone(),
                    name: directory.name.clone(),
                    slot,
                    holder,
                };
                let moved = match OpenedEntry::try_from((
                    &*entry.slot.directory.file,
                    entry.holder.as_os_str(),
                )) {
                    Ok(moved) => moved.0,
                    Err(error) => {
                        receipt.displaced.push(entry);
                        return Err(error);
                    }
                };
                let same =
                    SameFile::try_from((&moved, &*directory.directory.file)).map(|same| same.0);
                if matches!(same, Ok(true)) {
                    match UnlinkedAt::try_from((
                        &*entry.slot.directory.file,
                        entry.holder.as_os_str(),
                        true,
                    )) {
                        Ok(_) => return Ok(()),
                        Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => {}
                        Err(error) => {
                            if <()>::try_from(&entry).is_err() {
                                receipt.displaced.push(entry);
                            }
                            return Err(error);
                        }
                    }
                }
                if let Err(error) = <()>::try_from(&entry) {
                    receipt.displaced.push(entry);
                    return Err(error);
                }
                same.map(|_| ())
            })();
            if let Err(error) = step {
                receipt.directories.push(directory);
                return Err(error.to_string());
            }
            if let Err(error) = <()>::try_from(&*receipt) {
                receipt.directories.push(directory);
                return Err(error);
            }
        }
        <()>::try_from(&*receipt)?;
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
                    if cancel.is_canceled() {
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
                    if cancel.is_canceled() {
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
                    if cancel.is_canceled() {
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
