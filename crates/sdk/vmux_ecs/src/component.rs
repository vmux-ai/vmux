#[cfg(feature = "contracts")]
use std::error::Error;
#[cfg(feature = "contracts")]
use std::fmt;
use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_reflect::{Reflect, std_traits::ReflectDefault};

#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct KeyboardOwner;

#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BypassKeymap;

#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommandCaller;

#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct PagePresented;

#[derive(Component, Reflect)]
#[reflect(Component, Default)]
#[type_path = "vmux_ecs"]
#[cfg_attr(feature = "contracts", vmux_macro::contract(Copy, Default, Eq))]
#[cfg_attr(
    not(feature = "contracts"),
    derive(Clone, Copy, Debug, Default, PartialEq, Eq)
)]
pub enum CollectionView {
    #[default]
    List,
    Grid,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowFullscreen(pub bool);

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckUpdatesRequest {
    pub force: bool,
    pub channel: Option<String>,
}

#[vmux_ecs::system_set]
pub struct WindowFullscreenSet;

#[vmux_ecs::component(reflect = "vmux_ecs", default)]
pub struct Cwd(pub PathBuf);

#[vmux_ecs::component(reflect = "vmux_ecs", default)]
pub struct Description(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct JsonArguments(pub serde_json::Value);

impl TryFrom<serde_json::Value> for JsonArguments {
    type Error = String;

    fn try_from(value: serde_json::Value) -> Result<Self, Self::Error> {
        if !value.is_object() {
            return Err("command arguments must be a JSON object".to_string());
        }
        Ok(Self(value))
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct EntityTarget<T: Send + Sync + 'static> {
    entity: Entity,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> EntityTarget<T> {
    pub fn new(entity: Entity) -> Self {
        Self {
            entity,
            marker: PhantomData,
        }
    }
}

impl<T: Send + Sync + 'static> From<EntityTarget<T>> for Entity {
    fn from(target: EntityTarget<T>) -> Self {
        target.entity
    }
}

impl<T: Send + Sync + 'static> From<&EntityTarget<T>> for Entity {
    fn from(target: &EntityTarget<T>) -> Self {
        target.entity
    }
}

impl<T: Send + Sync + 'static> Clone for EntityTarget<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for EntityTarget<T> {}

#[cfg(feature = "contracts")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessAnchorError {
    Missing { command: String },
}

#[cfg(feature = "contracts")]
impl fmt::Display for ProcessAnchorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { command } => {
                write!(
                    formatter,
                    "{command} requires an agent anchor (not available to this client)"
                )
            }
        }
    }
}

#[cfg(feature = "contracts")]
impl Error for ProcessAnchorError {}

#[cfg(feature = "contracts")]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessAnchor(pub crate::ProcessId);

#[cfg(feature = "contracts")]
impl ProcessAnchor {
    pub fn required(
        value: Option<&Self>,
        name: &str,
    ) -> Result<crate::ProcessId, ProcessAnchorError> {
        value
            .map(|anchor| anchor.0)
            .ok_or_else(|| ProcessAnchorError::Missing {
                command: name.to_string(),
            })
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct HostShell(pub String);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegistrationOrder(pub u32);

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
#[component(storage = "SparseSet")]
pub struct Active;

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
#[component(storage = "SparseSet")]
pub struct Archived;

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct Pin;

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
#[component(storage = "SparseSet")]
pub struct Collapsed;

#[vmux_ecs::component(reflect = "vmux_ecs", default)]
pub struct Uuid(pub String);
