use std::any::TypeId;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::Hash;

use bevy_ecs::prelude::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_ecs::system::SystemParam;
use bevy_reflect::{FromReflect, PartialReflect};
use bevy_world_serialization::{DynamicEntity, DynamicWorld};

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

#[derive(Clone, Copy)]
pub struct RestoreValidatorOps(pub RestoreValidator);

impl RestoreValidatorOps {
    pub fn validate(self, snapshot: &DynamicWorld) -> Result<(), RestoreValidationError> {
        let snapshot = RestoreSnapshot(snapshot);
        match self.0.kind {
            RestoreValidatorKind::Unique => snapshot.check_unique(self.0.type_id, self.0.type_name),
            RestoreValidatorKind::Ownership => snapshot.check_ownership(self.0.type_id),
        }
    }
}

struct RestoreSnapshot<'a>(&'a DynamicWorld);

impl RestoreSnapshot<'_> {
    fn check_unique(
        &self,
        type_id: TypeId,
        type_name: &'static str,
    ) -> Result<(), RestoreValidationError> {
        let mut seen: Vec<Box<dyn PartialReflect>> = Vec::new();
        for entity in &self.0.entities {
            let Some(component) = RestoreEntity(entity).raw_component(type_id) else {
                continue;
            };
            let dynamic =
                component
                    .to_dynamic()
                    .map_err(|_| RestoreValidationError::InvalidComponent {
                        entity: entity.entity,
                        type_name,
                    })?;
            if seen
                .iter()
                .any(|existing| existing.reflect_partial_eq(dynamic.as_ref()) == Some(true))
            {
                return Err(RestoreValidationError::DuplicateComponent(type_name));
            }
            seen.push(dynamic);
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
