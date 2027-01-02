use bevy_asset::AssetServer;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::prelude::*;
use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_ecs::resource::IsResource;
use bevy_ecs::system::Command;
use bevy_world_serialization::DynamicWorld;
use bevy_world_serialization::serde::WorldDeserializer;
use serde::de::DeserializeSeed;
use vmux_contract::store::{WorkspaceRestore, WorkspaceRestoreValidator, WorkspaceStore};
use vmux_ecs::EntityTarget;
use vmux_path::{AtomicPublication, BoundedSymlink};
use vmux_store::{AutoSave, Save, State, ValidatedRestore};

use super::super::restored::Snapshot;
use super::recovery::{Warning, WorkspaceLoadRefused};
use super::schema::STORE_SCHEMA_VERSION;
use crate::platform::{MAX_STORE_BYTES, ResetBackupPath, StoreBytes};

pub(super) struct WorkspaceHydrationPlugin;

impl Plugin for WorkspaceHydrationPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(decoded_snapshot)
            .add_observer(materialized)
            .add_observer(restore_failed);
    }
}

#[derive(Event)]
pub(super) struct WorkspaceLoaded {
    pub(super) entity_map: EntityHashMap<Entity>,
}

pub(super) struct DecodeSnapshot {
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) path: PathBuf,
    pub(super) source: Option<String>,
}

impl Command for DecodeSnapshot {
    type Out = ();

    fn apply(mut self, world: &mut World) {
        let bytes = match self.source.take() {
            Some(source) => Ok(source.into_bytes()),
            None => StoreBytes::try_from(self.path.as_path())
                .map(|bytes| bytes.0)
                .map_err(|error| error.to_string()),
        };
        let snapshot = match bytes {
            Ok(bytes) => {
                let registry = world.resource::<AppTypeRegistry>().read();
                let mut assets = world.resource::<AssetServer>().clone();
                match ron::Deserializer::from_bytes(&bytes) {
                    Ok(mut deserializer) => match (WorldDeserializer {
                        type_registry: &registry,
                        load_from_path: &mut assets,
                    })
                    .deserialize(&mut deserializer)
                    {
                        Ok(snapshot) => DynamicWorld::try_from(Snapshot(snapshot)),
                        Err(error) => Err(error.to_string()),
                    },
                    Err(error) => Err(error.to_string()),
                }
            }
            Err(error) => Err(error),
        };
        world.trigger(DecodedSnapshot {
            target: self.target,
            path: self.path,
            snapshot: Some(snapshot),
        });
    }
}

#[derive(Event)]
struct DecodedSnapshot {
    target: EntityTarget<AutoSave<WorkspaceStore>>,
    path: PathBuf,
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
    if !stores.contains(Entity::from(request.target)) {
        return;
    }
    let Some(result) = request.snapshot.take() else {
        return;
    };
    let snapshot = match result {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(WorkspaceRestoreFailed {
                store: Entity::from(request.target),
                path: request.path.clone(),
                error,
            });
            return;
        }
    };
    let registry = registry.read();
    for validator in &validators {
        if let Err(error) = ValidatedRestore::try_from((*validator, &snapshot, &*registry)) {
            commands.trigger(WorkspaceRestoreFailed {
                store: Entity::from(request.target),
                path: request.path.clone(),
                error: format!("{}: {error}", validator.name),
            });
            return;
        }
    }
    commands.queue(MaterializeSnapshot {
        target: request.target,
        path: request.path.clone(),
        snapshot,
    });
}

struct MaterializeSnapshot {
    target: EntityTarget<AutoSave<WorkspaceStore>>,
    path: PathBuf,
    snapshot: DynamicWorld,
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
        let unload: Vec<Entity> = world
            .query_filtered::<Entity, With<Save>>()
            .iter(world)
            .collect();
        for entity in unload {
            if let Ok(entity) = world.get_entity_mut(entity) {
                entity.despawn();
            }
        }
        let mut entity_map = EntityHashMap::default();
        let result = {
            let registry = world.resource::<AppTypeRegistry>().clone();
            let registry = registry.read();
            self.snapshot
                .write_to_world_with(world, &mut entity_map, &registry)
                .map_err(|error| error.to_string())
        };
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
        } else {
            world.trigger(WorkspaceLoaded { entity_map });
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
            store: Entity::from(request.target),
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
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let backup = request
        .path
        .with_extension(format!("ron.restore-failed-{stamp}"));
    let copy_result = StoreBytes::try_from(request.path.as_path()).and_then(|StoreBytes(body)| {
        AtomicPublication::from((backup.as_ref(), body.as_ref())).result?;
        let version = PathBuf::from(StoreFiles(&request.path));
        match StoreBytes::try_from(version.as_path()) {
            Ok(StoreBytes(version)) => {
                let mut backup_version = backup.as_os_str().to_os_string();
                backup_version.push(".version");
                AtomicPublication::from((
                    (PathBuf::from(backup_version)).as_ref(),
                    version.as_ref(),
                ))
                .result
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    });
    let failure = match copy_result {
        Ok(()) => {
            tracing::warn!("Preserved failed workspace restore at {backup:?}");
            RestoreFailure {
                backup: Some(backup),
            }
        }
        Err(error) => {
            tracing::warn!(
                "Unable to back up failed workspace restore from {:?}: {error}",
                request.path
            );
            RestoreFailure { backup: None }
        }
    };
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

#[derive(Clone, Copy)]
pub(super) struct StoreFiles<'a>(pub(super) &'a Path);

impl From<StoreFiles<'_>> for PathBuf {
    fn from(files: StoreFiles<'_>) -> Self {
        files
            .0
            .parent()
            .map(|parent| parent.join("store.version"))
            .unwrap_or_else(|| PathBuf::from("store.version"))
    }
}

impl From<StoreFiles<'_>> for Option<u32> {
    fn from(files: StoreFiles<'_>) -> Self {
        String::try_from(BoundedSymlink(
            PathBuf::from(files).as_path(),
            MAX_STORE_BYTES,
        ))
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
    }
}

impl TryFrom<StoreFiles<'_>> for ResetBackupPath {
    type Error = io::Error;

    fn try_from(files: StoreFiles<'_>) -> io::Result<Self> {
        let version = PathBuf::from(files);
        Self::try_from((files.0, version.as_path(), STORE_SCHEMA_VERSION))
    }
}

impl TryFrom<StoreFiles<'_>> for () {
    type Error = io::Error;

    fn try_from(files: StoreFiles<'_>) -> io::Result<Self> {
        AtomicPublication::from((
            (PathBuf::from(files)).as_ref(),
            STORE_SCHEMA_VERSION.to_string().as_bytes(),
        ))
        .result
    }
}
