use std::any::TypeId;
use std::error::Error;
use std::fmt;
use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_asset::{AssetPath, AssetServer, LoadFromPath, UntypedHandle};
use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_ecs::system::Command;
use bevy_reflect::Reflect;
use bevy_world_serialization::serde::WorldDeserializer;
use bevy_world_serialization::{DynamicWorldBuilder, WorldFilter};
use serde::de::DeserializeSeed;
use vmux_path::{AtomicPublication, BoundedRegular};

const DEFAULT_MAX_BYTES: u64 = 16 * 1024 * 1024;

#[vmux_macro::system_set]
pub enum SnapshotSet {
    Load,
    Save,
}

#[derive(Default)]
pub struct SnapshotPlugin;

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AppTypeRegistry>()
            .register_type::<SaveEntity>()
            .register_type::<ChildOf>()
            .register_type::<Children>()
            .register_type::<Name>()
            .add_message::<SaveSnapshotRequest>()
            .add_message::<LoadSnapshotRequest>()
            .add_message::<SnapshotSaved>()
            .add_message::<SnapshotLoaded>()
            .add_message::<SnapshotFailed>()
            .configure_sets(Update, (SnapshotSet::Load, SnapshotSet::Save).chain())
            .add_systems(Update, load_snapshots.in_set(SnapshotSet::Load))
            .add_systems(Update, save_snapshots.in_set(SnapshotSet::Save));
    }
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq, Reflect)]
#[reflect(Component)]
pub struct SaveEntity;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnloadEntity;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SaveSnapshotRequest {
    pub path: PathBuf,
    pub schema_version: u32,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct LoadSnapshotRequest {
    pub path: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotSaved {
    pub path: PathBuf,
    pub entity_count: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotLoaded {
    pub path: PathBuf,
    pub entity_count: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SnapshotFailed {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    Io(String),
    Serialize(String),
    Deserialize(String),
    Spawn(String),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(formatter, "snapshot I/O failed: {message}"),
            Self::Serialize(message) => {
                write!(formatter, "snapshot serialization failed: {message}")
            }
            Self::Deserialize(message) => {
                write!(formatter, "snapshot deserialization failed: {message}")
            }
            Self::Spawn(message) => write!(formatter, "snapshot entity spawn failed: {message}"),
        }
    }
}

impl Error for SnapshotError {}

pub struct SaveWorldSnapshot<F: QueryFilter + Send + Sync + 'static = With<SaveEntity>> {
    pub path: PathBuf,
    pub components: WorldFilter,
    pub resources: WorldFilter,
    pub schema_version: u32,
    pub filter: PhantomData<fn() -> F>,
}

impl<F: QueryFilter + Send + Sync + 'static> From<PathBuf> for SaveWorldSnapshot<F> {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            components: WorldFilter::allow_all(),
            resources: WorldFilter::deny_all(),
            schema_version: 0,
            filter: PhantomData,
        }
    }
}

impl<F: QueryFilter + Send + Sync + 'static> From<(PathBuf, WorldFilter)> for SaveWorldSnapshot<F> {
    fn from((path, components): (PathBuf, WorldFilter)) -> Self {
        Self {
            path,
            components,
            resources: WorldFilter::deny_all(),
            schema_version: 0,
            filter: PhantomData,
        }
    }
}

impl<F: QueryFilter + Send + Sync + 'static> Command for SaveWorldSnapshot<F> {
    type Out = Result<usize, SnapshotError>;

    fn apply(self, world: &mut World) -> Self::Out {
        let entities: Vec<Entity> = world.query_filtered::<Entity, F>().iter(world).collect();
        let registry = world
            .get_resource::<AppTypeRegistry>()
            .ok_or_else(|| SnapshotError::Serialize("AppTypeRegistry resource missing".into()))?
            .clone();
        let (entity_count, serialized) = {
            let registry = registry.read();
            let snapshot = DynamicWorldBuilder::from_world(world, &registry)
                .with_component_filter(self.components)
                .with_resource_filter(self.resources)
                .extract_resources()
                .extract_entities(entities.iter().copied())
                .build();
            let entity_count = snapshot.entities.len();
            let serialized = snapshot
                .serialize(&registry)
                .map_err(|error| SnapshotError::Serialize(error.to_string()))?;
            (entity_count, serialized)
        };
        AtomicPublication::from((self.path.as_ref(), serialized.as_bytes()))
            .result
            .map_err(|error| SnapshotError::Io(error.to_string()))?;
        Ok(entity_count)
    }
}

pub struct LoadWorldSnapshot<F: QueryFilter + Send + Sync + 'static = With<UnloadEntity>> {
    pub path: PathBuf,
    pub source: Option<String>,
    pub max_bytes: u64,
    pub unload_filter: PhantomData<fn() -> F>,
}

impl<F: QueryFilter + Send + Sync + 'static> From<PathBuf> for LoadWorldSnapshot<F> {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            source: None,
            max_bytes: DEFAULT_MAX_BYTES,
            unload_filter: PhantomData,
        }
    }
}

impl<F: QueryFilter + Send + Sync + 'static> From<(PathBuf, String)> for LoadWorldSnapshot<F> {
    fn from((path, source): (PathBuf, String)) -> Self {
        Self {
            path,
            source: Some(source),
            max_bytes: DEFAULT_MAX_BYTES,
            unload_filter: PhantomData,
        }
    }
}

impl<F: QueryFilter + Send + Sync + 'static> Command for LoadWorldSnapshot<F> {
    type Out = Result<usize, SnapshotError>;

    fn apply(self, world: &mut World) -> Self::Out {
        let raw = match self.source {
            Some(raw) => raw,
            None => String::try_from(BoundedRegular(self.path.as_ref(), self.max_bytes))
                .map_err(|error| SnapshotError::Io(error.to_string()))?,
        };
        let registry = world
            .get_resource::<AppTypeRegistry>()
            .ok_or_else(|| SnapshotError::Deserialize("AppTypeRegistry resource missing".into()))?
            .clone();
        let mut loader = SnapshotAssetLoader(world.get_resource::<AssetServer>().cloned());
        let snapshot = {
            let registry = registry.read();
            let mut deserializer = ron::Deserializer::from_str(&raw)
                .map_err(|error| SnapshotError::Deserialize(error.to_string()))?;
            WorldDeserializer {
                type_registry: &registry,
                load_from_path: &mut loader,
            }
            .deserialize(&mut deserializer)
            .map_err(|error| SnapshotError::Deserialize(error.to_string()))?
        };
        let unload: Vec<Entity> = world.query_filtered::<Entity, F>().iter(world).collect();
        for entity in unload {
            if let Ok(entity) = world.get_entity_mut(entity) {
                entity.despawn();
            }
        }
        let mut entity_map = EntityHashMap::default();
        {
            let registry = registry.read();
            snapshot
                .write_to_world_with(world, &mut entity_map, &registry)
                .map_err(|error| SnapshotError::Spawn(error.to_string()))?;
        }
        Ok(entity_map.len())
    }
}

struct SnapshotAssetLoader(Option<AssetServer>);

impl LoadFromPath for SnapshotAssetLoader {
    fn load_from_path_erased(
        &mut self,
        type_id: TypeId,
        path: AssetPath<'static>,
    ) -> UntypedHandle {
        match &mut self.0 {
            Some(server) => server.load_from_path_erased(type_id, path),
            None => UntypedHandle::default_for_type(type_id),
        }
    }
}

fn load_snapshots(world: &mut World) {
    let requests: Vec<LoadSnapshotRequest> = {
        let Some(mut messages) = world.get_resource_mut::<Messages<LoadSnapshotRequest>>() else {
            return;
        };
        messages.drain().collect()
    };
    for request in requests {
        let path = request.path.clone();
        let command = LoadWorldSnapshot::<With<UnloadEntity>>::from(request.path);
        match command.apply(world) {
            Ok(entity_count) => {
                world.write_message(SnapshotLoaded { path, entity_count });
            }
            Err(error) => {
                world.write_message(SnapshotFailed {
                    path,
                    reason: error.to_string(),
                });
            }
        }
    }
}

fn save_snapshots(world: &mut World) {
    let requests: Vec<SaveSnapshotRequest> = {
        let Some(mut messages) = world.get_resource_mut::<Messages<SaveSnapshotRequest>>() else {
            return;
        };
        messages.drain().collect()
    };
    for request in requests {
        let path = request.path.clone();
        let command = SaveWorldSnapshot::<With<SaveEntity>> {
            path: request.path,
            components: WorldFilter::allow_all(),
            resources: WorldFilter::deny_all(),
            schema_version: request.schema_version,
            filter: PhantomData,
        };
        match command.apply(world) {
            Ok(entity_count) => {
                world.write_message(SnapshotSaved { path, entity_count });
            }
            Err(error) => {
                world.write_message(SnapshotFailed {
                    path,
                    reason: error.to_string(),
                });
            }
        }
    }
}
