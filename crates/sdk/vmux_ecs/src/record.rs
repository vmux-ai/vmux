use std::any::TypeId;
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
use std::mem;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::{AppTypeRegistry, ReflectComponent};
use bevy_reflect::{
    CreateTypeData, Reflect, ReflectDeserialize, ReflectSerialize, TypeInfo, TypeRegistration,
    TypeRegistry, Typed,
};
use serde::{Deserialize, Serialize};
use serde_json::value::Serializer;
use uuid::Uuid;

pub use crate::{Revision, Uuid as Id};
pub use error::RecordError;
pub use graph::Graph;
pub use schema::{
    CaptureSpec, Captured, Confirmed, Deleted, Dirty, Format, Persisted, Receipt,
    ReflectRelationship, RestoreSpec, Restored, Scope, Set, StoreOwner, StoreRoots,
    StoredComponent, StoredRelationship,
};

mod error;
mod graph;
mod schema;
#[cfg(test)]
mod tests;

pub struct RecordPlugin;

impl bevy_app::Plugin for RecordPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AppTypeRegistry>()
            .configure_sets(
                Update,
                (Set::Restore, Set::Detect, Set::Capture, Set::Confirm).chain(),
            )
            .add_systems(Update, restore.in_set(Set::Restore))
            .add_systems(Update, detect.in_set(Set::Detect))
            .add_systems(Update, capture.in_set(Set::Capture))
            .add_systems(Update, confirm.in_set(Set::Confirm));
        let registry = app.world().resource::<AppTypeRegistry>();
        let mut registry = registry.write();
        registry.register_derived_types();
        registry.register::<Name>();
        if let Some(registration) = registry.get_mut(TypeId::of::<Name>()) {
            registration.insert(ReflectStored::from((PhantomData::<Name>, "name", 1)));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub scope_id: Uuid,
    pub id: Uuid,
    pub revision: u64,
    pub deleted: bool,
    pub components: Vec<StoredComponent>,
    pub relationships: Vec<StoredRelationship>,
}

impl<T: Component + Reflect> TryFrom<(&TypeRegistry, &T)> for StoredComponent {
    type Error = RecordError;

    fn try_from((registry, value): (&TypeRegistry, &T)) -> Result<Self, Self::Error> {
        let registration = registry
            .get(TypeId::of::<T>())
            .ok_or(RecordError::ComponentNotRegistered)?;
        let metadata = registration
            .data::<ReflectStored>()
            .ok_or(RecordError::ComponentNotStored)?;
        let matches = registry
            .iter()
            .filter(|entry| {
                entry
                    .data::<ReflectStored>()
                    .is_some_and(|stored| stored.key == metadata.key)
            })
            .count();
        if matches > 1 {
            return Err(RecordError::AmbiguousComponentKey(metadata.key.to_string()));
        }
        if matches == 0 {
            return Err(RecordError::UnknownComponent(metadata.key.to_string()));
        }
        Self::try_from((metadata, registration, value as &dyn Reflect))
            .map_err(RecordError::EncodeFailed)
    }
}

impl From<&Record> for bool {
    fn from(record: &Record) -> Self {
        if record.scope_id.is_nil()
            || record.id.is_nil()
            || record.revision == 0
            || record.revision > i64::MAX as u64
        {
            return false;
        }
        let mut components = HashSet::new();
        for component in &record.components {
            if component.key.is_empty()
                || component.version <= 0
                || !components.insert(&component.key)
            {
                return false;
            }
        }
        let mut relationships = HashSet::new();
        for relationship in &record.relationships {
            if relationship.key.is_empty()
                || relationship.version <= 0
                || relationship.position < 0
                || relationship.target.is_nil()
                || !relationships.insert((&relationship.key, relationship.position))
            {
                return false;
            }
        }
        true
    }
}

#[derive(Clone)]
pub struct ReflectStored {
    key: &'static str,
    version: i32,
    insert: fn(&mut EntityWorldMut<'_>, Box<dyn Reflect>) -> Result<(), String>,
}

impl<T: Component + Typed> CreateTypeData<T> for ReflectStored {
    fn create_type_data(_: ()) -> Self {
        let format = match T::type_info() {
            TypeInfo::Struct(info) => info.get_attribute::<Format>(),
            TypeInfo::TupleStruct(info) => info.get_attribute::<Format>(),
            TypeInfo::Enum(info) => info.get_attribute::<Format>(),
            _ => None,
        }
        .expect("stored types require a Format reflection attribute");
        Self::from((PhantomData::<T>, format.key.as_str(), format.version))
    }
}

impl<T: Component + Reflect> From<(PhantomData<T>, &'static str, i32)> for ReflectStored {
    fn from((_, key, version): (PhantomData<T>, &'static str, i32)) -> Self {
        assert!(!key.is_empty() && version > 0);
        Self {
            key,
            version,
            insert: |entity, value| {
                let component = value
                    .take::<T>()
                    .map_err(|_| "decoded component type mismatch".to_string())?;
                entity.insert(component);
                Ok(())
            },
        }
    }
}

impl TryFrom<(&ReflectStored, &TypeRegistration, &dyn Reflect)> for StoredComponent {
    type Error = String;

    fn try_from(
        (metadata, registration, value): (&ReflectStored, &TypeRegistration, &dyn Reflect),
    ) -> Result<Self, Self::Error> {
        let serializer = registration
            .data::<ReflectSerialize>()
            .ok_or_else(|| format!("missing serde serialization for {}", metadata.key))?;
        let value = serializer
            .serialize(value, Serializer)
            .map_err(|error| error.to_string())?;
        Ok(Self {
            key: metadata.key.to_string(),
            version: metadata.version,
            value,
        })
    }
}

struct RestoreGraph {
    graph: Graph,
    registry: AppTypeRegistry,
}

impl Command for RestoreGraph {
    type Out = Result<Vec<Entity>, String>;

    fn apply(self, world: &mut World) -> Self::Out {
        <()>::try_from(&self.graph)?;
        let registry = self.registry.read();
        let mut stored_by_key = HashMap::<&str, Option<(&TypeRegistration, &ReflectStored)>>::new();
        let mut rel_by_key = HashMap::<&str, Option<&ReflectRelationship>>::new();
        for registration in registry.iter() {
            if let Some(metadata) = registration.data::<ReflectStored>() {
                stored_by_key
                    .entry(metadata.key)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some((registration, metadata)));
            }
            if let Some(codec) = registration.data::<ReflectRelationship>() {
                rel_by_key
                    .entry(codec.key)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(codec));
            }
        }
        let mut identities = HashMap::new();
        let mut entities = Vec::new();
        for record in &self.graph.0 {
            let mut entity = world.spawn((
                Id(record.id.to_string()),
                Revision(record.revision),
                Scope(record.scope_id),
            ));
            if record.deleted {
                entity.insert(Deleted);
            }
            identities.insert(record.id, entity.id());
            entities.push(entity.id());
        }
        let result = (|| -> Result<(), String> {
            for record in &self.graph.0 {
                let mut entity = world.entity_mut(identities[&record.id]);
                let mut seen = HashSet::new();
                for stored in record.components.clone() {
                    if !seen.insert(stored.key.clone()) {
                        return Err(format!("duplicate component {}", stored.key));
                    }
                    let (registration, metadata) = stored_by_key
                        .get(stored.key.as_str())
                        .ok_or_else(|| format!("unknown component {}", stored.key))?
                        .ok_or_else(|| format!("ambiguous component key {}", stored.key))?;
                    if metadata.version != stored.version {
                        return Err(format!("unsupported version of {}", stored.key));
                    }
                    let deserializer =
                        registration.data::<ReflectDeserialize>().ok_or_else(|| {
                            format!("missing serde deserialization for {}", stored.key)
                        })?;
                    let value = deserializer
                        .deserialize(stored.value)
                        .map_err(|error| error.to_string())?;
                    registration.data::<ReflectComponent>().ok_or_else(|| {
                        format!("missing component reflection for {}", stored.key)
                    })?;
                    (metadata.insert)(&mut entity, value)?;
                }
            }
            for record in self.graph.0 {
                for rel in record.relationships {
                    let codec = rel_by_key
                        .get(rel.key.as_str())
                        .ok_or_else(|| format!("unknown relationship {}", rel.key))?
                        .ok_or_else(|| format!("ambiguous relationship key {}", rel.key))?;
                    if codec.version != rel.version || codec.owned != rel.owned || rel.position != 0
                    {
                        return Err(format!("unsupported relationship schema {}", rel.key));
                    }
                    (codec.decode)(world, identities[&record.id], identities[&rel.target])?;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            for entity in &entities {
                if let Ok(entity) = world.get_entity_mut(*entity) {
                    entity.despawn();
                }
            }
            return Err(error);
        }
        Ok(entities)
    }
}

fn restore(world: &mut World, pending: &mut QueryState<Entity, With<RestoreSpec>>) {
    let requests = pending.iter(world).collect::<Vec<_>>();
    if requests.is_empty() {
        return;
    }
    let registry = world.resource::<AppTypeRegistry>().clone();
    for request in requests {
        let Some(RestoreSpec(graph)) = world.entity_mut(request).take::<RestoreSpec>() else {
            continue;
        };
        let mut metadata = Vec::new();
        for record in &graph.0 {
            metadata.push((
                record.scope_id,
                record.revision,
                !record.relationships.iter().any(|relation| relation.owned),
            ));
        }
        let restored = RestoreGraph {
            graph,
            registry: registry.clone(),
        }
        .apply(world);
        if let Ok(entities) = &restored {
            for (entity, (scope, revision, root)) in entities.iter().zip(metadata) {
                let mut entity = world.entity_mut(*entity);
                entity.insert((Scope(scope), Persisted(revision)));
                if root {
                    entity.insert(StoreOwner(request));
                }
            }
        }
        world.entity_mut(request).insert(Restored(restored));
    }
}

fn detect(
    changed: Query<(Entity, &Revision, &Persisted), Changed<Revision>>,
    mut commands: Commands,
) {
    for (entity, revision, persisted) in &changed {
        if revision.0 > persisted.0 {
            commands.entity(entity).insert(Dirty::default());
        }
    }
}

impl TryFrom<(&TypeRegistry, Uuid, &World, Entity)> for Record {
    type Error = String;

    fn try_from(
        (registry, scope_id, world, entity): (&TypeRegistry, Uuid, &World, Entity),
    ) -> Result<Self, Self::Error> {
        let scope = world.get::<Scope>(entity).ok_or("missing entity scope")?;
        if scope.0 != scope_id {
            return Err("entity scope mismatch".to_string());
        }
        let id = world
            .get::<Id>(entity)
            .ok_or("missing stable entity identity")?;
        let revision = world
            .get::<Revision>(entity)
            .ok_or("missing entity revision")?;
        let mut relationships = Vec::new();
        let mut keys = HashSet::new();
        for registration in registry.iter() {
            let Some(codec) = registration.data::<ReflectRelationship>() else {
                continue;
            };
            if !keys.insert(codec.key) {
                return Err(format!("ambiguous relationship key {}", codec.key));
            }
            if let Some(target) = (codec.encode)(world, entity)? {
                relationships.push(StoredRelationship {
                    key: codec.key.to_string(),
                    version: codec.version,
                    target,
                    position: 0,
                    owned: codec.owned,
                });
            }
        }
        relationships.sort_by(|left, right| {
            left.key
                .cmp(&right.key)
                .then(left.position.cmp(&right.position))
        });
        let entity_ref = world.entity(entity);
        let mut components = Vec::new();
        let mut component_keys = HashSet::new();
        for registration in registry.iter() {
            let Some(metadata) = registration.data::<ReflectStored>() else {
                continue;
            };
            if !component_keys.insert(metadata.key) {
                return Err(format!("ambiguous component key {}", metadata.key));
            }
            let component = registration
                .data::<ReflectComponent>()
                .ok_or_else(|| format!("missing component reflection for {}", metadata.key))?;
            let Some(value) = component.reflect(entity_ref) else {
                continue;
            };
            components.push(StoredComponent::try_from((metadata, registration, value))?);
        }
        components.sort_by(|left, right| left.key.cmp(&right.key));
        let record = Self {
            scope_id,
            id: id.0.parse().map_err(|_| "invalid stable entity identity")?,
            revision: revision.0,
            deleted: world.get::<Deleted>(entity).is_some(),
            components,
            relationships,
        };
        if !bool::from(&record) {
            return Err("invalid entity record".to_string());
        }
        Ok(record)
    }
}

fn capture(world: &mut World, pending: &mut QueryState<Entity, With<CaptureSpec>>) {
    let requests = pending.iter(world).collect::<Vec<_>>();
    if requests.is_empty() {
        return;
    }
    let registry = world.resource::<AppTypeRegistry>().clone();
    let registry = registry.read();
    for entity in requests {
        let Some(request) = world.entity_mut(entity).take::<CaptureSpec>() else {
            continue;
        };
        let mut records = Vec::new();
        let mut result = Ok(());
        for entity in request.entities {
            match Record::try_from((&*registry, request.scope_id, &*world, entity)) {
                Ok(record) => records.push(record),
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        world
            .entity_mut(entity)
            .insert(Captured(result.map(|()| records)));
    }
}

fn confirm(
    mut requests: Query<(Entity, &mut Confirmed)>,
    mut revisions: Query<(&Id, &Revision, &mut Persisted)>,
    mut commands: Commands,
) {
    for (request, mut confirmed) in &mut requests {
        for (entity, receipt) in mem::take(&mut confirmed.0) {
            let Ok((id, revision, mut persisted)) = revisions.get_mut(entity) else {
                continue;
            };
            let Ok(id) = id.0.parse::<Uuid>() else {
                continue;
            };
            let committed = receipt.revision;
            if id != receipt.entity_id
                || receipt.operation_id.is_nil()
                || committed == 0
                || revision.0 < committed
            {
                continue;
            }
            persisted.0 = persisted.0.max(committed);
            if revision.0 == committed {
                commands.entity(entity).remove::<Dirty>();
            }
        }
        commands.entity(request).remove::<Confirmed>();
    }
}
