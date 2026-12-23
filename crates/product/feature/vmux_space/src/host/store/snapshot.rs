#[cfg(test)]
use bevy_app::prelude::App;
use bevy_window::Window;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};

use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Command, SystemParam};
use bevy_ecs::world::DeferredWorld;
use bevy_tasks::IoTaskPool;
use bevy_window::PrimaryWindow;
use bevy_world_serialization::{DynamicWorldBuilder, WorldFilter};
use moonshine_save::prelude::*;
use moonshine_save::save::{EntityFilter, SaveEvent};
#[cfg(test)]
use vmux_ecs::store::WorkspaceStored;
use vmux_ecs::store::{AutoSave, WorkspaceSaveRequest, WorkspaceStore};
use vmux_ecs::{EntityTarget, JobWake, Uuid};
use vmux_layout::window::WindowHierarchy;
use vmux_path::AtomicFile;

use super::commit::SnapshotCaptured;
use super::hydration::StoreFiles;
#[cfg(test)]
use super::persistence::WorkspacePersistencePlugin;
use super::persistence::{AutoSnapshot, Captured, DirectCompleted, ImmediateSave, Orphaned};
use super::schema::STORE_SCHEMA_VERSION;
use crate::platform::{Host, SpacePlatform};

#[derive(SystemParam)]
pub(super) struct SpaceSaveEntities<'w, 's> {
    saved: Query<'w, 's, Entity, With<Save>>,
    hierarchy: WindowHierarchy<'w, 's>,
    windows: Query<'w, 's, (), With<Window>>,
    primary_window: Query<'w, 's, Entity, With<PrimaryWindow>>,
}

impl SpaceSaveEntities<'_, '_> {
    pub(super) fn excluded(&self) -> Vec<Entity> {
        let Ok(primary_window) = self.primary_window.single() else {
            return Vec::new();
        };
        self.saved
            .iter()
            .filter(|entity| {
                if self.windows.contains(*entity) {
                    return *entity != primary_window;
                }
                self.hierarchy
                    .get(*entity)
                    .is_some_and(|window| window != primary_window)
            })
            .collect()
    }
}

#[derive(SystemParam)]
pub(super) struct SpaceSaver<'w, 's> {
    commands: Commands<'w, 's>,
}

impl SpaceSaver<'_, '_> {
    pub(super) fn save(
        &mut self,
        path: PathBuf,
        excluded: impl IntoIterator<Item = Entity>,
        components: WorldFilter,
    ) {
        let save = Self::snapshot(path.clone(), excluded, components);
        self.commands.trigger(ImmediateSave {
            request: WorkspaceSaveRequest { path },
            save: Some(save),
        });
    }

    pub(super) fn autosave(
        &mut self,
        entity: Entity,
        path: PathBuf,
        excluded: impl IntoIterator<Item = Entity>,
        components: WorldFilter,
        commit: bool,
    ) {
        let save = Self::snapshot(path.clone(), excluded, components);
        self.commands.trigger(AutoSnapshot {
            target: EntityTarget::new(entity),
            path,
            save: Some(save),
            commit,
        });
    }

    pub(super) fn snapshot(
        path: PathBuf,
        excluded: impl IntoIterator<Item = Entity>,
        components: WorldFilter,
    ) -> SaveWorld {
        let mut save = SaveWorld::default_into_file(path);
        save.entities = EntityFilter::block(excluded);
        save.components = components;
        save
    }
}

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

pub(super) struct SnapshotWriter {
    pub(super) saved: Saved,
    registry: AppTypeRegistry,
    pub(super) path: PathBuf,
    pub(super) filter: WorldFilter,
}

impl SnapshotWriter {
    pub(super) fn poll_pending_write(write: &mut PendingWrite) -> Option<Result<(), String>> {
        let result = write.result.as_mut()?.get_mut().unwrap().try_recv();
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
        write
            .result
            .take()
            .ok_or("workspace writer result already consumed")?
            .into_inner()
            .unwrap()
            .recv()
            .map_err(|error| error.to_string())?
    }
    fn write(self) -> Result<(), String> {
        let data = self
            .saved
            .world
            .serialize(&self.registry.read())
            .map_err(|error| error.to_string())?;
        Self::write_snapshot(&self.path, &data).map_err(|error| error.to_string())?;
        Self::write_schema_version(&self.path).map_err(|error| error.to_string())
    }

    fn write_snapshot(path: &Path, data: &str) -> std::io::Result<()> {
        Host::write_snapshot(path, data)
    }

    pub(super) fn write_schema_version(path: &Path) -> std::io::Result<()> {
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
    pub(super) save: SaveWorld,
    pub(super) commit: bool,
}

impl Command for CaptureSnapshot {
    type Out = ();

    fn apply(mut self, world: &mut World) {
        let mut entities = Vec::new();
        for entity in world.query_filtered::<Entity, With<Save>>().iter(world) {
            let included = match &self.save.entities {
                EntityFilter::Allow(allowed) => allowed.contains(&entity),
                EntityFilter::Block(blocked) => !blocked.contains(&entity),
            };
            if included {
                entities.push(entity);
            }
        }
        self.save.before_save(world);
        self.save.before_serialize(world, &entities);
        let registry = world.resource::<AppTypeRegistry>().clone();
        let filter = self.save.component_filter();
        let snapshot = {
            let registry = registry.read();
            DynamicWorldBuilder::from_world(world, &registry)
                .with_component_filter(filter.clone())
                .with_resource_filter(self.save.resource_filter())
                .extract_resources()
                .extract_entities(entities.iter().copied())
                .build()
        };
        let captured = Ok(Saved { world: snapshot });
        self.save.after_save(world, &captured);
        let Ok(saved) = captured else {
            return;
        };
        let writer = SnapshotWriter {
            saved,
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
    pub(super) save: SaveWorld,
}

impl Command for SnapshotSave {
    type Out = ();

    fn apply(mut self, world: &mut World) {
        let mut entities = Vec::new();
        for entity in world.query_filtered::<Entity, With<Save>>().iter(world) {
            let included = match &self.save.entities {
                EntityFilter::Allow(allowed) => allowed.contains(&entity),
                EntityFilter::Block(blocked) => !blocked.contains(&entity),
            };
            if included {
                entities.push(entity);
            }
        }
        self.save.before_save(world);
        self.save.before_serialize(world, &entities);
        let registry = world.resource::<AppTypeRegistry>().clone();
        let filter = self.save.component_filter();
        let snapshot = {
            let registry = registry.read();
            DynamicWorldBuilder::from_world(world, &registry)
                .with_component_filter(filter.clone())
                .with_resource_filter(self.save.resource_filter())
                .extract_resources()
                .extract_entities(entities.iter().copied())
                .build()
        };
        let captured = Ok(Saved { world: snapshot });
        self.save.after_save(world, &captured);
        let result = match captured {
            Ok(saved) => SnapshotWriter {
                saved,
                registry,
                path: self.request.path.clone(),
                filter,
            }
            .write(),
            Err(error) => Err(format!(
                "Workspace save failed for {:?}: {error}",
                self.request.path
            )),
        };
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
    let save = SpaceSaver::snapshot(path.clone(), std::iter::empty(), components);
    world.trigger(ImmediateSave {
        request: WorkspaceSaveRequest { path },
        save: Some(save),
    });
    world.flush();
}
