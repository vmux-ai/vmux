use std::io::{self, ErrorKind};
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
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskSpawned, CancelToken, JobSet, Lane,
};

use super::{CleanupIoData, CleanupIoFilter, PendingIoData, PendingIoFilter};

mod directory;
mod paths;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests;

pub(super) struct LinksIoPlugin;

impl Plugin for LinksIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<CleanupPathOutcome>::default(),
            BlockingTaskPlugin::<LinkPathOutcome>::default(),
            BlockingTaskPlugin::<UnlinkPathOutcome>::default(),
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
    for (entity, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<In>();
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

impl Receipt {
    fn cleanup_private(&self) -> Result<(), String> {
        let mut pending = {
            let mut queue = self.private.lock().map_err(|error| error.to_string())?;
            std::mem::take(&mut *queue)
        };
        while let Some(directory) = pending.pop() {
            if let Err(error) = directory.cleanup() {
                pending.push(directory);
                self.private
                    .lock()
                    .map_err(|error| error.to_string())?
                    .extend(pending);
                return Err(error.to_string());
            }
        }
        Ok(())
    }
    fn cleanup_directory(&mut self, directory: &OwnedDirectory) -> io::Result<()> {
        let current = match directory.parent.entry(&directory.name) {
            Ok(current) => current,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        if !NativeDirectory::same(&current, &directory.directory.file)? {
            return Ok(());
        }
        let slot = NativeDirectory::private(
            directory.parent.clone(),
            &mut self.unverified,
            &self.private,
        )?;
        let holder = std::ffi::OsString::from("entry");
        directory
            .parent
            .move_exclusive(&directory.name, &slot.directory, &holder)?;
        let entry = DisplacedEntry {
            parent: directory.parent.clone(),
            name: directory.name.clone(),
            slot,
            holder,
        };
        let moved = match entry.slot.directory.entry(&entry.holder) {
            Ok(moved) => moved,
            Err(error) => {
                self.displaced.push(entry);
                return Err(error);
            }
        };
        let same = NativeDirectory::same(&moved, &directory.directory.file);
        if matches!(same, Ok(true)) {
            match entry.slot.directory.remove(&entry.holder, true) {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => {}
                Err(error) => {
                    if entry.restore().is_err() {
                        self.displaced.push(entry);
                    }
                    return Err(error);
                }
            }
        }
        if let Err(error) = entry.restore() {
            self.displaced.push(entry);
            return Err(error);
        }
        same.map(|_| ())
    }
}

#[derive(Clone, Copy)]
pub struct PathReceiptOps<'a>(pub &'a PathReceipt);

impl PathReceiptOps<'_> {
    pub fn changed(self) -> bool {
        self.0
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .changed
    }

    pub fn pending(self) -> bool {
        let receipt = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        !receipt.directories.is_empty()
            || !receipt.displaced.is_empty()
            || !receipt.unverified.is_empty()
            || !receipt
                .private
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
    }

    pub fn commit(self) {
        self.0
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .directories
            .clear();
    }

    pub(super) fn record(self) {
        self.0
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .changed = true;
    }

    fn directory(self, directory: OwnedDirectory) {
        self.0
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .directories
            .push(directory);
    }

    fn displaced(self, entry: DisplacedEntry) {
        self.0
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .displaced
            .push(entry);
    }

    fn private(self, parent: Arc<NativeDirectory>) -> io::Result<OwnedDirectory> {
        let mut receipt = self
            .0
            .0
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let Receipt {
            unverified,
            private,
            ..
        } = &mut *receipt;
        NativeDirectory::private(parent, unverified, private)
    }

    fn reconcile(self) -> Result<(), String> {
        let mut receipt = self.0.0.lock().map_err(|error| error.to_string())?;
        while let Some(directory) = receipt.unverified.pop() {
            if let Err(error) = directory.released() {
                receipt.unverified.push(directory);
                return Err(error.to_string());
            }
        }
        while let Some(entry) = receipt.displaced.pop() {
            if let Err(error) = entry.restore() {
                receipt.displaced.push(entry);
                return Err(error.to_string());
            }
        }
        receipt.cleanup_private()?;
        while let Some(directory) = receipt.directories.pop() {
            if let Err(error) = receipt.cleanup_directory(&directory) {
                receipt.directories.push(directory);
                return Err(error.to_string());
            }
            if let Err(error) = receipt.cleanup_private() {
                receipt.directories.push(directory);
                return Err(error);
            }
        }
        receipt.cleanup_private()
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
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<CleanupPath>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let receipt = job.receipt.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                CleanupPathOutcome(
                    PathReceiptOps(&receipt)
                        .reconcile()
                        .map(|()| PathChanged(false)),
                )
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
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<LinkPath>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if cancel.is_canceled() {
                        return Err("link creation canceled".into());
                    }
                    let source = if job.boundary.is_some() && !job.source_may_be_missing {
                        job.source
                            .canonicalize()
                            .map_err(|error| error.to_string())?
                    } else {
                        job.source
                    };
                    let pair = LinkPaths::new(source, job.target, job.boundary)?;
                    let parent = pair
                        .parent(true, &job.receipt, &cancel)
                        .map_err(|error| error.to_string())?;
                    let name = pair.name()?;
                    match parent.entry(&name) {
                        Ok(entry) => {
                            if entry
                                .metadata()
                                .map_err(|error| error.to_string())?
                                .file_type()
                                .is_symlink()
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
                        Err(error) if error.kind() == ErrorKind::NotFound => {}
                        Err(error) => return Err(error.to_string()),
                    }
                    if cancel.is_canceled() {
                        return Err("link creation canceled".into());
                    }
                    let location = parent.location().map_err(|error| error.to_string())?;
                    let relative = PathBuf::from(RelativeLink {
                        from: &location,
                        to: &pair.source,
                    });
                    match parent.link(&relative, &name) {
                        Ok(()) => {
                            PathReceiptOps(&job.receipt).record();
                            Ok(PathChanged(true))
                        }
                        Err(error)
                            if error.kind() == ErrorKind::AlreadyExists
                                && bool::try_from(LinkMatch {
                                    directory: &parent,
                                    name: &name,
                                    original_parent: &parent,
                                    source: &pair.source,
                                })? =>
                        {
                            Ok(PathChanged(false))
                        }
                        Err(error) => Err(error.to_string()),
                    }
                })();
                LinkPathOutcome(result)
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
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<UnlinkPath>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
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
                    let pair = LinkPaths::new(job.source, job.target, job.boundary)?;
                    let parent = match pair.parent(false, &job.receipt, &cancel) {
                        Ok(parent) => parent,
                        Err(error) if error.kind() == ErrorKind::NotFound => {
                            return Ok(PathChanged(false));
                        }
                        Err(error) => return Err(error.to_string()),
                    };
                    let name = pair.name()?;
                    let original = match parent.entry(&name) {
                        Ok(entry) => entry,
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
                    DisplacedEntry::remove_verified(
                        &job.receipt,
                        &pair,
                        parent,
                        name,
                        original,
                        &cancel,
                    )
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
