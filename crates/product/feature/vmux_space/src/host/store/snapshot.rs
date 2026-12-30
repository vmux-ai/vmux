#[cfg(test)]
use bevy_app::prelude::App;
use bevy_window::Window;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};

use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use bevy_ecs::world::DeferredWorld;
use bevy_tasks::IoTaskPool;
use bevy_window::PrimaryWindow;
use bevy_world_serialization::{DynamicWorld, DynamicWorldBuilder, WorldFilter};
use vmux_contract::layout::window::WindowHost;
#[cfg(test)]
use vmux_contract::store::WorkspaceStored;
use vmux_contract::store::{WorkspaceSaveRequest, WorkspaceStore};
use vmux_ecs::{EntityTarget, JobWake, Uuid};
use vmux_path::AtomicFile;
use vmux_store::{AutoSave, Save};

use super::commit::SnapshotCaptured;
use super::hydration::StoreFiles;
use super::persistence::{Captured, DirectCompleted, Orphaned};
#[cfg(test)]
use super::persistence::{ImmediateSave, WorkspacePersistencePlugin};
use super::schema::STORE_SCHEMA_VERSION;
use crate::platform::WrittenStoreFile;

fn preserve_pending(mut world: DeferredWorld, context: HookContext) {
    let target = world
        .get::<EntityTarget<AutoSave<WorkspaceStore>>>(context.entity)
        .copied()
        .unwrap_or_else(|| EntityTarget::new(context.entity));
    let pending = {
        let Some(mut pending) = world.get_mut::<PendingWrite>(context.entity) else {
            return;
        };
        let Some(result) = pending.result.take() else {
            return;
        };
        PendingWrite {
            capture: pending.capture.clone(),
            revision: pending.revision,
            path: pending.path.clone(),
            result: Some(result),
        }
    };
    world.commands().trigger(Orphaned {
        target,
        pending: Some(pending),
    });
}

#[derive(Component)]
#[component(storage = "SparseSet", on_discard = preserve_pending)]
pub(super) struct PendingWrite {
    pub(super) capture: Uuid,
    pub(super) revision: u64,
    pub(super) path: PathBuf,
    pub(super) result: Option<Mutex<mpsc::Receiver<Result<(), String>>>>,
}

pub(super) struct WorkspaceSavePlan {
    pub(super) exclude_secondary_windows: bool,
    pub(super) components: WorldFilter,
}

pub(super) struct SnapshotWriter {
    pub(super) world: DynamicWorld,
    registry: AppTypeRegistry,
    pub(super) path: PathBuf,
    pub(super) filter: WorldFilter,
}

impl SnapshotWriter {
    pub(super) fn poll_pending_write(write: &mut PendingWrite) -> Option<Result<(), String>> {
        let receiver = match write.result.as_mut()?.get_mut() {
            Ok(receiver) => receiver,
            Err(poisoned) => poisoned.into_inner(),
        };
        let result = receiver.try_recv();
        match result {
            Ok(result) => {
                write.result = None;
                Some(result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                write.result = None;
                Some(Err("Workspace writer stopped before completion".to_string()))
            }
        }
    }

    pub(super) fn finish_pending_write(write: &mut PendingWrite) -> Result<(), String> {
        let receiver = match write
            .result
            .take()
            .ok_or("workspace writer result already consumed")?
            .into_inner()
        {
            Ok(receiver) => receiver,
            Err(poisoned) => poisoned.into_inner(),
        };
        receiver.recv().map_err(|error| error.to_string())?
    }
    fn write(self) -> Result<(), String> {
        let data = self
            .world
            .serialize(&self.registry.read())
            .map_err(|error| error.to_string())?;
        Self::write_snapshot(&self.path, &data).map_err(|error| error.to_string())?;
        Self::write_schema_version(&self.path).map_err(|error| error.to_string())
    }

    fn write_snapshot(path: &Path, data: &str) -> io::Result<()> {
        WrittenStoreFile::try_from((path, data)).map(|_| ())
    }

    pub(super) fn write_schema_version(path: &Path) -> io::Result<()> {
        AtomicFile::write(
            StoreFiles(path).version_path(),
            STORE_SCHEMA_VERSION.to_string().as_bytes(),
        )
    }
}

pub(super) struct CaptureSnapshot {
    pub(super) capture: Uuid,
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) revision: u64,
    pub(super) path: PathBuf,
    pub(super) save: WorkspaceSavePlan,
    pub(super) commit: bool,
}

impl Command for CaptureSnapshot {
    type Out = ();

    fn apply(self, world: &mut World) {
        let primary_window = self
            .save
            .exclude_secondary_windows
            .then(|| {
                world
                    .query_filtered::<Entity, With<PrimaryWindow>>()
                    .single(world)
                    .ok()
            })
            .flatten();
        let saved: Vec<Entity> = world
            .query_filtered::<Entity, With<Save>>()
            .iter(world)
            .collect();
        let entities: Vec<Entity> = match primary_window {
            Some(primary) => saved
                .into_iter()
                .filter(|&entity| {
                    if world.get::<Window>(entity).is_some() {
                        return entity == primary;
                    }
                    let mut current = entity;
                    let window = loop {
                        if let Some(host) = world.get::<WindowHost>(current) {
                            break Some(host.0);
                        }
                        let Some(parent) = world.get::<ChildOf>(current) else {
                            break None;
                        };
                        current = parent.parent();
                    };
                    !window.is_some_and(|window| window != primary)
                })
                .collect(),
            None => saved,
        };
        let registry = world.resource::<AppTypeRegistry>().clone();
        let filter = self.save.components;
        let snapshot = {
            let registry = registry.read();
            DynamicWorldBuilder::from_world(world, &registry)
                .with_component_filter(filter.clone())
                .with_resource_filter(WorldFilter::deny_all())
                .extract_entities(entities.iter().copied())
                .build()
        };
        let writer = SnapshotWriter {
            world: snapshot,
            registry,
            path: self.path,
            filter,
        };
        world.trigger(SnapshotCaptured {
            capture: self.capture,
            target: self.target,
            revision: self.revision,
            commit: self.commit,
            writer: Some(writer),
        });
    }
}

pub(super) struct SubmitSnapshot {
    pub(super) capture: Uuid,
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) revision: u64,
    pub(super) writer: SnapshotWriter,
}

impl Command for SubmitSnapshot {
    type Out = ();

    fn apply(self, world: &mut World) {
        let path = self.writer.path.clone();
        let writer = self.writer;
        let wake = (world.get_resource::<JobWake>()).map(|wake: &JobWake| wake.0.clone());
        let (send, result) = mpsc::channel();
        IoTaskPool::get()
            .spawn(async move {
                let _ = send.send(writer.write());
                if let Some(wake) = wake {
                    wake.wake();
                }
            })
            .detach();
        world.trigger(Captured {
            target: self.target,
            pending: Some(PendingWrite {
                capture: self.capture,
                revision: self.revision,
                path,
                result: Some(Mutex::new(result)),
            }),
        });
    }
}

pub(super) struct SnapshotSave {
    pub(super) request: WorkspaceSaveRequest,
    pub(super) save: WorkspaceSavePlan,
}

impl Command for SnapshotSave {
    type Out = ();

    fn apply(self, world: &mut World) {
        let primary_window = self
            .save
            .exclude_secondary_windows
            .then(|| {
                world
                    .query_filtered::<Entity, With<PrimaryWindow>>()
                    .single(world)
                    .ok()
            })
            .flatten();
        let saved: Vec<Entity> = world
            .query_filtered::<Entity, With<Save>>()
            .iter(world)
            .collect();
        let entities: Vec<Entity> = match primary_window {
            Some(primary) => saved
                .into_iter()
                .filter(|&entity| {
                    if world.get::<Window>(entity).is_some() {
                        return entity == primary;
                    }
                    let mut current = entity;
                    let window = loop {
                        if let Some(host) = world.get::<WindowHost>(current) {
                            break Some(host.0);
                        }
                        let Some(parent) = world.get::<ChildOf>(current) else {
                            break None;
                        };
                        current = parent.parent();
                    };
                    !window.is_some_and(|window| window != primary)
                })
                .collect(),
            None => saved,
        };
        let registry = world.resource::<AppTypeRegistry>().clone();
        let filter = self.save.components;
        let snapshot = {
            let registry = registry.read();
            DynamicWorldBuilder::from_world(world, &registry)
                .with_component_filter(filter.clone())
                .with_resource_filter(WorldFilter::deny_all())
                .extract_entities(entities.iter().copied())
                .build()
        };
        let result = SnapshotWriter {
            world: snapshot,
            registry,
            path: self.request.path.clone(),
            filter,
        }
        .write();
        world.trigger(DirectCompleted { result });
    }
}

#[cfg(test)]
pub(super) fn save_space_to_path(app: &mut App, path: PathBuf) {
    if !app.is_plugin_added::<WorkspacePersistencePlugin>() {
        app.add_plugins(WorkspacePersistencePlugin);
    }
    let world = app.world_mut();
    let components = WorkspaceStored::filter(&world.resource::<AppTypeRegistry>().read())
        .allow::<Save>()
        .allow::<ChildOf>()
        .allow::<Children>()
        .allow::<Name>();
    let save = WorkspaceSavePlan {
        exclude_secondary_windows: false,
        components,
    };
    world.trigger(ImmediateSave {
        request: WorkspaceSaveRequest { path },
        save: Some(save),
    });
    world.flush();
}
