use std::any::TypeId;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_ecs::system::SystemParam;
use bevy_reflect::{
    FromReflect, GetTypeRegistration, PartialReflect, Reflect, ReflectFromReflect, ReflectRef,
    TypePath, TypeRegistry,
};
use bevy_world_serialization::{DynamicEntity, DynamicWorld};

pub struct StoreValidatorPlugin<T> {
    name: &'static str,
    rejects: fn(&str) -> bool,
    marker: PhantomData<fn() -> T>,
}

impl<T> StoreValidatorPlugin<T> {
    pub const fn new(name: &'static str, rejects: fn(&str) -> bool) -> Self {
        Self {
            name,
            rejects,
            marker: PhantomData,
        }
    }
}

impl<T> Plugin for StoreValidatorPlugin<T>
where
    T: Reflect + TypePath + GetTypeRegistration + 'static,
{
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.register_type::<T>();
        let rule = TypeId::of::<T>();
        if let Some(registration) = app
            .world()
            .resource::<AppTypeRegistry>()
            .write()
            .get_mut(rule)
        {
            registration.insert(ReflectStoreValidator::new(self.rejects));
        }
        let already_registered = app
            .world_mut()
            .query::<&StoreValidator>()
            .iter(app.world())
            .any(|validator| validator.rule == rule);
        if !already_registered {
            app.world_mut().spawn((
                Name::new(self.name),
                StoreValidator {
                    name: self.name,
                    rule,
                },
            ));
        }
    }
}

#[derive(Clone, Copy)]
pub struct ReflectStoreValidator {
    rejects: fn(&str) -> bool,
}

impl ReflectStoreValidator {
    pub(crate) fn new(rejects: fn(&str) -> bool) -> Self {
        Self { rejects }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreValidator {
    pub name: &'static str,
    pub rule: TypeId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreValidatorKind {
    Unique,
    Ownership,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreValidationError {
    DuplicateComponent(&'static str),
    DuplicateEntity(Entity),
    MissingOwner {
        entity: Entity,
        owner: Entity,
    },
    OwnershipCycle(Entity),
    InvalidComponent {
        entity: Entity,
        type_name: &'static str,
    },
}

impl fmt::Display for RestoreValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateComponent(name) => write!(formatter, "duplicate {name}"),
            Self::DuplicateEntity(entity) => write!(formatter, "duplicate entity {entity}"),
            Self::MissingOwner { entity, owner } => {
                write!(formatter, "{entity} has missing owner {owner}")
            }
            Self::OwnershipCycle(entity) => write!(formatter, "ownership cycle contains {entity}"),
            Self::InvalidComponent { entity, type_name } => {
                write!(formatter, "invalid {type_name} on {entity}")
            }
        }
    }
}

impl std::error::Error for RestoreValidationError {}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestoreValidator {
    pub name: &'static str,
    pub kind: RestoreValidatorKind,
    pub type_id: TypeId,
    pub type_name: &'static str,
}

impl RestoreValidator {
    pub fn unique<T>(name: &'static str) -> Self
    where
        T: Component + FromReflect + Eq + Hash,
    {
        Self {
            name,
            kind: RestoreValidatorKind::Unique,
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
        }
    }

    pub fn ownership<R: Component>() -> Self {
        Self {
            name: "ownership graph",
            kind: RestoreValidatorKind::Ownership,
            type_id: TypeId::of::<R>(),
            type_name: std::any::type_name::<R>(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidatedRestore;

impl TryFrom<(RestoreValidator, &DynamicWorld, &TypeRegistry)> for ValidatedRestore {
    type Error = RestoreValidationError;

    fn try_from(
        (validator, snapshot, registry): (RestoreValidator, &DynamicWorld, &TypeRegistry),
    ) -> Result<Self, Self::Error> {
        let snapshot = RestoreSnapshot(snapshot);
        match validator.kind {
            RestoreValidatorKind::Unique => {
                snapshot.check_unique(validator.type_id, validator.type_name, registry)?;
            }
            RestoreValidatorKind::Ownership => snapshot.check_ownership(validator.type_id)?,
        }
        Ok(Self)
    }
}

struct RestoreSnapshot<'a>(&'a DynamicWorld);

impl RestoreSnapshot<'_> {
    fn check_unique(
        &self,
        type_id: TypeId,
        type_name: &'static str,
        registry: &TypeRegistry,
    ) -> Result<(), RestoreValidationError> {
        let from_reflect = registry.get_type_data::<ReflectFromReflect>(type_id);
        let mut seen: HashMap<u64, Vec<Box<dyn PartialReflect>>> = HashMap::new();
        for entity in &self.0.entities {
            let Some(component) = RestoreEntity(entity).raw_component(type_id) else {
                continue;
            };
            let validated = match from_reflect {
                Some(reflect) => reflect
                    .from_reflect(component)
                    .ok_or(RestoreValidationError::InvalidComponent {
                        entity: entity.entity,
                        type_name,
                    })?
                    .into_partial_reflect(),
                None => component.to_dynamic().map_err(|_| {
                    RestoreValidationError::InvalidComponent {
                        entity: entity.entity,
                        type_name,
                    }
                })?,
            };
            let dynamic =
                validated
                    .to_dynamic()
                    .map_err(|_| RestoreValidationError::InvalidComponent {
                        entity: entity.entity,
                        type_name,
                    })?;
            let mut hasher = DefaultHasher::new();
            RestoreEntity::hash_value(dynamic.as_ref(), &mut hasher);
            let bucket = seen.entry(hasher.finish()).or_default();
            if bucket
                .iter()
                .any(|existing| existing.reflect_partial_eq(dynamic.as_ref()) == Some(true))
            {
                return Err(RestoreValidationError::DuplicateComponent(type_name));
            }
            bucket.push(dynamic);
        }
        Ok(())
    }

    fn check_ownership(&self, root_type_id: TypeId) -> Result<(), RestoreValidationError> {
        let mut entities = HashSet::new();
        let mut parents = HashMap::new();
        for entity in &self.0.entities {
            if !entities.insert(entity.entity) {
                return Err(RestoreValidationError::DuplicateEntity(entity.entity));
            }
            if let Some(parent) = RestoreEntity(entity).component::<ChildOf>()? {
                parents.insert(entity.entity, parent.parent());
            }
        }
        for entity in &self.0.entities {
            let Some(parent) = parents.get(&entity.entity) else {
                continue;
            };
            if !entities.contains(parent) && !RestoreEntity(entity).contains_id(root_type_id) {
                return Err(RestoreValidationError::MissingOwner {
                    entity: entity.entity,
                    owner: *parent,
                });
            }
            let mut visited = HashSet::new();
            let mut current = entity.entity;
            while let Some(parent) = parents.get(&current) {
                if !visited.insert(current) {
                    return Err(RestoreValidationError::OwnershipCycle(current));
                }
                current = *parent;
            }
        }
        Ok(())
    }
}

struct RestoreEntity<'a>(&'a DynamicEntity);

impl<'a> RestoreEntity<'a> {
    fn hash_value(value: &dyn PartialReflect, state: &mut DefaultHasher) {
        if let Some(hash) = value.reflect_hash() {
            (0u8, hash).hash(state);
            return;
        }
        match value.reflect_ref() {
            ReflectRef::Struct(item) => {
                1u8.hash(state);
                for (name, field) in item.iter_fields() {
                    name.hash(state);
                    Self::hash_value(field, state);
                }
            }
            ReflectRef::TupleStruct(item) => {
                2u8.hash(state);
                for field in item.iter_fields() {
                    Self::hash_value(field, state);
                }
            }
            ReflectRef::Tuple(item) => {
                3u8.hash(state);
                for field in item.iter_fields() {
                    Self::hash_value(field, state);
                }
            }
            ReflectRef::List(item) => {
                4u8.hash(state);
                item.iter().for_each(|e| Self::hash_value(e, state));
            }
            ReflectRef::Array(item) => {
                5u8.hash(state);
                item.iter().for_each(|e| Self::hash_value(e, state));
            }
            ReflectRef::Enum(item) => {
                (6u8, item.variant_name()).hash(state);
                for field in item.iter_fields() {
                    Self::hash_value(field.value(), state);
                }
            }
            ReflectRef::Map(item) => {
                let mut combined = 0u64;
                for (key, entry) in item.iter() {
                    let mut h = DefaultHasher::new();
                    Self::hash_value(key, &mut h);
                    Self::hash_value(entry, &mut h);
                    combined ^= h.finish();
                }
                (7u8, combined).hash(state);
            }
            ReflectRef::Set(item) => {
                let mut combined = 0u64;
                for entry in item.iter() {
                    let mut h = DefaultHasher::new();
                    Self::hash_value(entry, &mut h);
                    combined ^= h.finish();
                }
                (8u8, combined).hash(state);
            }
            ReflectRef::Opaque(item) => (9u8, format!("{item:?}")).hash(state),
        }
    }
    fn contains_id(&self, type_id: TypeId) -> bool {
        self.0.components.iter().any(|component| {
            component
                .get_represented_type_info()
                .is_some_and(|info| info.type_id() == type_id)
        })
    }

    fn raw_component(&self, type_id: TypeId) -> Option<&'a dyn PartialReflect> {
        self.0.components.iter().find_map(|component| {
            component
                .get_represented_type_info()
                .is_some_and(|info| info.type_id() == type_id)
                .then(|| component.as_partial_reflect())
        })
    }

    fn component<T: FromReflect>(&self) -> Result<Option<T>, RestoreValidationError> {
        for component in &self.0.components {
            if component
                .get_represented_type_info()
                .is_none_or(|info| info.type_id() != TypeId::of::<T>())
            {
                continue;
            }
            return T::from_reflect(component.as_partial_reflect())
                .map(Some)
                .ok_or_else(|| RestoreValidationError::InvalidComponent {
                    entity: self.0.entity,
                    type_name: std::any::type_name::<T>(),
                });
        }
        Ok(None)
    }
}

#[derive(SystemParam)]
pub struct StoreValidators<'w, 's> {
    validators: Query<'w, 's, &'static StoreValidator>,
    registry: Res<'w, AppTypeRegistry>,
}

impl StoreValidators<'_, '_> {
    pub fn rejected_by(&self, body: &str) -> Option<&'static str> {
        let registry = self.registry.read();
        for validator in &self.validators {
            let Some(registration) = registry.get(validator.rule) else {
                continue;
            };
            let Some(reflect) = registration.data::<ReflectStoreValidator>() else {
                continue;
            };
            if (reflect.rejects)(body) {
                return Some(validator.name);
            }
        }
        None
    }
}
