use std::marker::PhantomData;

use bevy_ecs::prelude::*;
use bevy_ecs::relationship::{Relationship, RelationshipTarget};
use bevy_reflect::{CreateTypeData, Reflect, TypeInfo, Typed};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::Id;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Deleted;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredComponent {
    pub key: String,
    pub version: i32,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredRelationship {
    pub key: String,
    pub version: i32,
    pub target: Uuid,
    pub position: i32,
    pub owned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub operation_id: Uuid,
    pub entity_id: Uuid,
    pub revision: u64,
}

#[derive(Reflect)]
pub struct Format {
    pub key: String,
    pub version: i32,
}

impl From<(&str, i32)> for Format {
    fn from((key, version): (&str, i32)) -> Self {
        assert!(!key.is_empty() && version > 0);
        Self {
            key: key.to_string(),
            version,
        }
    }
}

#[derive(Clone)]
pub struct ReflectRelationship {
    pub(super) key: &'static str,
    pub(super) version: i32,
    pub(super) owned: bool,
    pub(super) encode: fn(&World, Entity) -> Result<Option<Uuid>, String>,
    pub(super) decode: fn(&mut World, Entity, Entity) -> Result<(), String>,
}

impl<R: Relationship + Typed> CreateTypeData<R> for ReflectRelationship {
    fn create_type_data(_: ()) -> Self {
        let format = match R::type_info() {
            TypeInfo::Struct(info) => info.get_attribute::<Format>(),
            TypeInfo::TupleStruct(info) => info.get_attribute::<Format>(),
            TypeInfo::Enum(info) => info.get_attribute::<Format>(),
            _ => None,
        }
        .expect("stored types require a Format reflection attribute");
        Self::from((PhantomData::<R>, format.key.as_str(), format.version))
    }
}

impl<R: Relationship> From<(PhantomData<R>, &'static str, i32)> for ReflectRelationship {
    fn from((_, key, version): (PhantomData<R>, &'static str, i32)) -> Self {
        assert!(!key.is_empty() && version > 0);
        Self {
            key,
            version,
            owned: <R::RelationshipTarget as RelationshipTarget>::LINKED_SPAWN,
            encode: |world, entity| {
                let Some(relationship) = world.get::<R>(entity) else {
                    return Ok(None);
                };
                let source_scope = world
                    .get::<Scope>(entity)
                    .ok_or("missing relationship source scope")?;
                let target_scope = world
                    .get::<Scope>(relationship.get())
                    .ok_or("missing relationship target scope")?;
                if source_scope.0 != target_scope.0 {
                    return Err("cross-scope relationship".to_string());
                }
                let target = world
                    .get::<Id>(relationship.get())
                    .ok_or("relationship target has no stable identity")?;
                let id = target
                    .0
                    .parse()
                    .map_err(|_| "invalid relationship target identity")?;
                Ok(Some(id))
            },
            decode: |world, source, target| {
                if source == target && !R::ALLOW_SELF_REFERENTIAL {
                    return Err("self relationship is not allowed".to_string());
                }
                world.entity_mut(source).insert(R::from(target));
                Ok(())
            },
        }
    }
}

#[derive(Component)]
pub struct Scope(pub Uuid);

#[derive(Component)]
pub struct Persisted(pub u64);

pub type Dirty = crate::Dirty<super::Record>;

#[derive(Component)]
#[relationship(relationship_target = StoreRoots)]
pub struct StoreOwner(pub Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = StoreOwner, linked_spawn)]
pub struct StoreRoots(Vec<Entity>);

#[derive(Component)]
pub struct RestoreSpec(pub super::Graph);

#[derive(Component)]
pub struct Restored(pub Result<Vec<Entity>, String>);

#[derive(Component)]
pub struct CaptureSpec {
    pub scope_id: Uuid,
    pub entities: Vec<Entity>,
}

#[derive(Component)]
pub struct Captured(pub Result<Vec<super::Record>, String>);

#[derive(Component)]
pub struct Confirmed(pub Vec<(Entity, Receipt)>);

#[crate::system_set]
pub enum Set {
    Restore,
    Detect,
    Capture,
    Confirm,
}
