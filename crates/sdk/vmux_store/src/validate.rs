use std::any::{TypeId, type_name};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_reflect::{
    FromReflect, GetTypeRegistration, PartialReflect, Reflect, ReflectFromReflect, ReflectRef,
    TypePath, TypeRegistry,
};
use bevy_world_serialization::DynamicWorld;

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
            registration.insert(ReflectStoreValidator {
                rejects: self.rejects,
            });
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

impl Error for RestoreValidationError {}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestoreValidator {
    pub name: &'static str,
    pub kind: RestoreValidatorKind,
    pub type_id: TypeId,
    pub type_name: &'static str,
}

impl<T> From<(PhantomData<T>, &'static str)> for RestoreValidator
where
    T: Component + FromReflect + Eq + Hash,
{
    fn from((_, name): (PhantomData<T>, &'static str)) -> Self {
        Self {
            name,
            kind: RestoreValidatorKind::Unique,
            type_id: TypeId::of::<T>(),
            type_name: type_name::<T>(),
        }
    }
}

impl<R: Component> From<PhantomData<R>> for RestoreValidator {
    fn from(_: PhantomData<R>) -> Self {
        Self {
            name: "ownership graph",
            kind: RestoreValidatorKind::Ownership,
            type_id: TypeId::of::<R>(),
            type_name: type_name::<R>(),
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
        match validator.kind {
            RestoreValidatorKind::Unique => {
                Self::try_from((validator.type_id, validator.type_name, snapshot, registry))
            }
            RestoreValidatorKind::Ownership => Self::try_from((validator.type_id, snapshot)),
        }
    }
}

impl TryFrom<(TypeId, &'static str, &DynamicWorld, &TypeRegistry)> for ValidatedRestore {
    type Error = RestoreValidationError;

    fn try_from(
        (type_id, type_name, snapshot, registry): (
            TypeId,
            &'static str,
            &DynamicWorld,
            &TypeRegistry,
        ),
    ) -> Result<Self, Self::Error> {
        let from_reflect = registry.get_type_data::<ReflectFromReflect>(type_id);
        let mut seen: HashMap<u64, Vec<Box<dyn PartialReflect>>> = HashMap::new();
        for entity in &snapshot.entities {
            let Some(component) = entity.components.iter().find_map(|c| {
                c.get_represented_type_info()
                    .is_some_and(|info| info.type_id() == type_id)
                    .then(|| c.as_partial_reflect())
            }) else {
                continue;
            };
            let invalid = || RestoreValidationError::InvalidComponent {
                entity: entity.entity,
                type_name,
            };
            let validated = match from_reflect {
                Some(reflect) => reflect
                    .from_reflect(component)
                    .ok_or_else(invalid)?
                    .into_partial_reflect(),
                None => component.to_dynamic().map_err(|_| invalid())?,
            };
            let dynamic = validated.to_dynamic().map_err(|_| invalid())?;
            let mut hasher = DefaultHasher::new();
            let _ = Self::from((dynamic.as_ref(), &mut hasher));
            let bucket = seen.entry(hasher.finish()).or_default();
            if bucket
                .iter()
                .any(|existing| existing.reflect_partial_eq(dynamic.as_ref()) == Some(true))
            {
                return Err(RestoreValidationError::DuplicateComponent(type_name));
            }
            bucket.push(dynamic);
        }
        Ok(Self)
    }
}

impl From<(&dyn PartialReflect, &mut DefaultHasher)> for ValidatedRestore {
    fn from((value, state): (&dyn PartialReflect, &mut DefaultHasher)) -> Self {
        if let Some(hash) = value.reflect_hash() {
            (0u8, hash).hash(state);
            return Self;
        }
        match value.reflect_ref() {
            ReflectRef::Struct(item) => {
                1u8.hash(state);
                for (name, field) in item.iter_fields() {
                    name.hash(state);
                    let _ = Self::from((field, &mut *state));
                }
            }
            ReflectRef::TupleStruct(item) => {
                2u8.hash(state);
                for field in item.iter_fields() {
                    let _ = Self::from((field, &mut *state));
                }
            }
            ReflectRef::Tuple(item) => {
                3u8.hash(state);
                for field in item.iter_fields() {
                    let _ = Self::from((field, &mut *state));
                }
            }
            ReflectRef::List(item) => {
                4u8.hash(state);
                for entry in item.iter() {
                    let _ = Self::from((entry, &mut *state));
                }
            }
            ReflectRef::Array(item) => {
                5u8.hash(state);
                for entry in item.iter() {
                    let _ = Self::from((entry, &mut *state));
                }
            }
            ReflectRef::Enum(item) => {
                (6u8, item.variant_name()).hash(state);
                for field in item.iter_fields() {
                    let _ = Self::from((field.value(), &mut *state));
                }
            }
            ReflectRef::Map(item) => {
                let mut combined = 0u64;
                for (key, entry) in item.iter() {
                    let mut h = DefaultHasher::new();
                    let _ = Self::from((key, &mut h));
                    let _ = Self::from((entry, &mut h));
                    combined ^= h.finish();
                }
                (7u8, combined).hash(state);
            }
            ReflectRef::Set(item) => {
                let mut combined = 0u64;
                for entry in item.iter() {
                    let mut h = DefaultHasher::new();
                    let _ = Self::from((entry, &mut h));
                    combined ^= h.finish();
                }
                (8u8, combined).hash(state);
            }
            ReflectRef::Opaque(item) => (9u8, format!("{item:?}")).hash(state),
        }
        Self
    }
}

impl TryFrom<(TypeId, &DynamicWorld)> for ValidatedRestore {
    type Error = RestoreValidationError;

    fn try_from((root_type_id, snapshot): (TypeId, &DynamicWorld)) -> Result<Self, Self::Error> {
        let mut entities = HashSet::new();
        let mut parents = HashMap::new();
        for entity in &snapshot.entities {
            if !entities.insert(entity.entity) {
                return Err(RestoreValidationError::DuplicateEntity(entity.entity));
            }
            for component in &entity.components {
                if component
                    .get_represented_type_info()
                    .is_none_or(|info| info.type_id() != TypeId::of::<ChildOf>())
                {
                    continue;
                }
                let parent =
                    ChildOf::from_reflect(component.as_partial_reflect()).ok_or_else(|| {
                        RestoreValidationError::InvalidComponent {
                            entity: entity.entity,
                            type_name: type_name::<ChildOf>(),
                        }
                    })?;
                parents.insert(entity.entity, parent.parent());
                break;
            }
        }
        for entity in &snapshot.entities {
            let Some(parent) = parents.get(&entity.entity) else {
                continue;
            };
            let is_root = entity.components.iter().any(|c| {
                c.get_represented_type_info()
                    .is_some_and(|info| info.type_id() == root_type_id)
            });
            if !entities.contains(parent) && !is_root {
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
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RejectedValidator(pub Option<&'static str>);

impl<'a, I> From<(I, &TypeRegistry, &str)> for RejectedValidator
where
    I: IntoIterator<Item = &'a StoreValidator>,
{
    fn from((validators, registry, body): (I, &TypeRegistry, &str)) -> Self {
        for validator in validators {
            let Some(registration) = registry.get(validator.rule) else {
                continue;
            };
            let Some(reflect) = registration.data::<ReflectStoreValidator>() else {
                continue;
            };
            if (reflect.rejects)(body) {
                return Self(Some(validator.name));
            }
        }
        Self(None)
    }
}
