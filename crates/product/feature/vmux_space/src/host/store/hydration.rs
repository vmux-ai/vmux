use bevy_asset::AssetServer;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::resource::IsResource;
use bevy_ecs::system::Command;
use bevy_reflect::TypeRegistry;
use bevy_world_serialization::DynamicWorld;
use bevy_world_serialization::serde::WorldDeserializer;
use moonshine_save::load::{LoadCommand, LoadInput};
use moonshine_save::prelude::*;
use serde::de::DeserializeSeed;
use vmux_contract::store::{WorkspaceRestore, WorkspaceRestoreValidator, WorkspaceStore};
use vmux_ecs::EntityTarget;
use vmux_path::AtomicFile;
use vmux_store::{AutoSave, RestoreValidatorOps, State};

use super::super::restored::Snapshot;
use super::recovery::{Warning, WorkspaceLoadRefused};
use super::schema::STORE_SCHEMA_VERSION;
use crate::platform::{ResetBackupPath, StoreBytes, StoreText};

pub(super) struct WorkspaceHydrationPlugin;

impl Plugin for WorkspaceHydrationPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(decoded_snapshot)
            .add_observer(materialized)
            .add_observer(restore_failed);
    }
}

pub(super) struct DecodeSnapshot {
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) path: PathBuf,
    pub(super) load: LoadWorld,
}

impl Command for DecodeSnapshot {
    type Out = ();

    fn apply(mut self, world: &mut World) {
        let snapshot = {
            let registry = world.resource::<AppTypeRegistry>().read();
            let mut assets = world.resource::<AssetServer>().clone();
            self.snapshot(&registry, &mut assets)
        };
        world.trigger(DecodedSnapshot {
            target: self.target,
            path: self.path,
            load: Some(self.load),
            snapshot: Some(snapshot),
        });
    }
}

impl DecodeSnapshot {
    fn snapshot(
        &mut self,
        registry: &TypeRegistry,
        assets: &mut AssetServer,
    ) -> Result<DynamicWorld, String> {
        let mut bytes = Vec::new();
        match self.load.input.consume() {
            Some(LoadInput::World(snapshot)) => {
                return Snapshot(snapshot).recover();
            }
            Some(LoadInput::File(path)) => {
                bytes = StoreBytes::try_from(path.as_path())
                    .map(|bytes| bytes.0)
                    .map_err(|error| error.to_string())?;
            }
            Some(LoadInput::Stream(mut stream)) => {
                stream
                    .read_to_end(&mut bytes)
                    .map_err(|error| error.to_string())?;
            }
            _ => return Err("workspace load input is unavailable".to_string()),
        }
        let mut deserializer =
            ron::Deserializer::from_bytes(&bytes).map_err(|error| error.to_string())?;
        let snapshot = WorldDeserializer {
            type_registry: registry,
            load_from_path: assets,
        }
        .deserialize(&mut deserializer)
        .map_err(|error| error.to_string())?;
        Snapshot(snapshot).recover()
    }
}

#[derive(Event)]
struct DecodedSnapshot {
    target: EntityTarget<AutoSave<WorkspaceStore>>,
    path: PathBuf,
    load: Option<LoadWorld>,
    snapshot: Option<Result<DynamicWorld, String>>,
}

fn decoded_snapshot(
    mut request: On<DecodedSnapshot>,
    validators: Query<&WorkspaceRestoreValidator>,
    registry: Res<AppTypeRegistry>,
    stores: Query<(), With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    let request = request.event_mut();
    if !stores.contains(vmux_ecs::EntityTargetOps(request.target).entity()) {
        return;
    }
    let Some(result) = request.snapshot.take() else {
        return;
    };
    let snapshot = match result {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(WorkspaceRestoreFailed {
                store: vmux_ecs::EntityTargetOps(request.target).entity(),
                path: request.path.clone(),
                error,
            });
            return;
        }
    };
    let registry = registry.read();
    for validator in &validators {
        if let Err(error) = RestoreValidatorOps(*validator).validate(&snapshot, &registry) {
            commands.trigger(WorkspaceRestoreFailed {
                store: vmux_ecs::EntityTargetOps(request.target).entity(),
                path: request.path.clone(),
                error: format!("{}: {error}", validator.name),
            });
            return;
        }
    }
    let Some(mut load) = request.load.take() else {
        return;
    };
    load.input = LoadInput::World(snapshot);
    commands.queue(MaterializeSnapshot {
        target: request.target,
        path: request.path.clone(),
        load,
    });
}

struct MaterializeSnapshot {
    target: EntityTarget<AutoSave<WorkspaceStore>>,
    path: PathBuf,
    load: LoadWorld,
}

impl Command for MaterializeSnapshot {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut baseline = HashSet::new();
        for archetype in world.archetypes().iter() {
            for entity in archetype.entities() {
                baseline.insert(entity.id());
            }
        }
        let result = LoadCommand(self.load)
            .apply(world)
            .map_err(|error| error.to_string());
        if result.is_err() {
            let mut resources = Vec::new();
            for (_, entity) in world.resource_entities().iter() {
                if !baseline.contains(&entity) {
                    resources.push(entity);
                }
            }
            for entity in resources {
                world.entity_mut(entity).remove::<IsResource>();
            }
            world.flush();
            let mut discarded = Vec::new();
            for archetype in world.archetypes().iter() {
                for entity in archetype.entities() {
                    if !baseline.contains(&entity.id()) {
                        discarded.push(entity.id());
                    }
                }
            }
            for entity in discarded {
                world.despawn(entity);
            }
        }
        world.trigger(Materialized {
            target: self.target,
            path: self.path,
            result,
        });
    }
}

#[derive(Event)]
struct Materialized {
    target: EntityTarget<AutoSave<WorkspaceStore>>,
    path: PathBuf,
    result: Result<(), String>,
}

fn materialized(request: On<Materialized>, mut commands: Commands) {
    if let Err(error) = &request.result {
        commands.trigger(WorkspaceRestoreFailed {
            store: vmux_ecs::EntityTargetOps(request.target).entity(),
            path: request.path.clone(),
            error: error.clone(),
        });
    }
}

#[derive(EntityEvent)]
struct WorkspaceRestoreFailed {
    #[event_target]
    store: Entity,
    path: PathBuf,
    error: String,
}

impl Command for WorkspaceRestoreFailed {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

fn restore_failed(
    request: On<WorkspaceRestoreFailed>,
    mut stores: Query<
        (Option<&mut WorkspaceRestore>, Option<&mut State>),
        With<AutoSave<WorkspaceStore>>,
    >,
    mut exits: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    tracing::warn!(
        "Workspace restore failed for {:?}: {}",
        request.path,
        request.error
    );
    let failure = StoreFiles(&request.path).preserve_restore_failure();
    match &failure.backup {
        Some(backup) => {
            commands.queue(Warning {
                message: "workspace-store-recovered",
                path: backup.clone(),
            });
        }
        None => {
            commands.insert_resource(WorkspaceLoadRefused);
            exits.write(AppExit::error());
            commands.queue(Warning {
                message: "workspace-store-refused",
                path: request.path.clone(),
            });
        }
    }
    let Ok((restore, state)) = stores.get_mut(request.store) else {
        return;
    };
    if let Some(mut restore) = restore {
        restore.store_present = false;
        restore.complete = true;
    }
    if let Some(mut state) = state {
        if failure.backup.is_some() {
            state.phase = vmux_store::Phase::Ready;
        } else {
            {
                state.phase = vmux_store::Phase::Failed;
                state.error = Some(request.error.clone());
            }
        }
    }
    commands
        .entity(request.store)
        .remove::<vmux_ecs::Loading>()
        .insert(failure);
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RestoreFailure {
    pub(super) backup: Option<PathBuf>,
}

pub(super) struct StoreFiles<'a>(pub(super) &'a Path);

impl StoreFiles<'_> {
    fn preserve_restore_failure(&self) -> RestoreFailure {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let backup = self.0.with_extension(format!("ron.restore-failed-{stamp}"));
        match self.copy_restore_backup(&backup) {
            Ok(()) => {
                tracing::warn!("Preserved failed workspace restore at {backup:?}");
                RestoreFailure {
                    backup: Some(backup),
                }
            }
            Err(error) => {
                tracing::warn!(
                    "Unable to back up failed workspace restore from {:?}: {error}",
                    self.0
                );
                RestoreFailure { backup: None }
            }
        }
    }

    fn copy_restore_backup(&self, backup: &Path) -> std::io::Result<()> {
        let body = StoreBytes::try_from(self.0)?.0;
        AtomicFile::write(backup, &body)?;
        let version = self.version_path();
        match StoreBytes::try_from(version.as_path()) {
            Ok(StoreBytes(version)) => {
                AtomicFile::write(StoreFiles(backup).backup_version_path(), &version)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(super) fn backup_version_path(&self) -> PathBuf {
        let mut path = self.0.as_os_str().to_os_string();
        path.push(".version");
        PathBuf::from(path)
    }

    pub(super) fn version_path(&self) -> PathBuf {
        self.0
            .parent()
            .map(|parent| parent.join("store.version"))
            .unwrap_or_else(|| PathBuf::from("store.version"))
    }

    pub(super) fn schema_version(&self) -> Option<u32> {
        StoreText::try_from(self.version_path().as_path())
            .ok()
            .and_then(|value| value.0.trim().parse::<u32>().ok())
    }

    pub(super) fn backup_for_reset(&self) -> std::io::Result<PathBuf> {
        ResetBackupPath::try_from((self.0, self.version_path().as_path(), STORE_SCHEMA_VERSION))
            .map(|backup| backup.0)
    }
}
