#[cfg(feature = "contracts")]
use std::fmt;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_reflect::{Reflect, std_traits::ReflectDefault};

#[derive(Component, Clone, Debug)]
pub struct PendingPrompt(pub String);

#[cfg(feature = "contracts")]
#[derive(Component, Clone, Debug, Default)]
pub struct PendingPromptAttachments(pub Vec<vmux_api::protocol::AgentAttachment>);

#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct KeyboardOwner;

#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct PagePresented;

#[derive(Component, Reflect)]
#[reflect(Component, Default)]
#[type_path = "vmux_ecs"]
#[cfg_attr(feature = "contracts", vmux_api::contract(Copy, Default, Eq))]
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

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TuiWindow;

#[vmux_ecs::system_set]
pub struct WindowFullscreenSet;

#[vmux_ecs::component(reflect = "vmux_ecs", default)]
pub struct Cwd(pub PathBuf);

#[vmux_ecs::component(reflect = "vmux_ecs", default)]
pub struct Description(pub String);

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct Terminal;

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct JsonArguments(pub serde_json::Value);

#[cfg(feature = "contracts")]
impl TryFrom<&vmux_api::json::JsonValue> for JsonArguments {
    type Error = String;

    fn try_from(input: &vmux_api::json::JsonValue) -> Result<Self, Self::Error> {
        let value = serde_json::Value::try_from(input)
            .map_err(|error| format!("invalid JSON arguments: {error}"))?;
        if !value.is_object() {
            return Err("command arguments must be a JSON object".to_string());
        }
        Ok(Self(value))
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
pub struct EntityTarget<T: Send + Sync + 'static> {
    entity: Entity,
    marker: std::marker::PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> EntityTarget<T> {
    pub fn new(entity: Entity) -> Self {
        Self {
            entity,
            marker: std::marker::PhantomData,
        }
    }
}

pub struct EntityTargetOps<T: Send + Sync + 'static>(pub EntityTarget<T>);

impl<T: Send + Sync + 'static> Clone for EntityTargetOps<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for EntityTargetOps<T> {}

impl<T: Send + Sync + 'static> EntityTargetOps<T> {
    pub const fn entity(self) -> Entity {
        self.0.entity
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
impl std::error::Error for ProcessAnchorError {}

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

#[vmux_ecs::component(reflect = "vmux_history", default, copy)]
#[require(TransitionType)]
pub struct Visit;

#[vmux_ecs::component(reflect = "vmux_history", default, copy)]
pub struct Url;

#[vmux_ecs::component(reflect = "vmux_history", default, copy)]
pub struct VisitCount(pub u32);

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
#[component(storage = "SparseSet")]
pub struct Active;

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct BookmarkOrder(pub u32);

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct Pin;

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct Bookmark;

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
pub struct Folder;

#[vmux_ecs::component(reflect = "vmux_ecs", default, copy)]
#[component(storage = "SparseSet")]
pub struct Collapsed;

#[vmux_ecs::component(reflect = "vmux_ecs", default)]
pub struct Uuid(pub String);

#[vmux_ecs::component(reflect = "vmux_history", copy)]
pub struct VisitedUrl(pub Entity);

impl Default for VisitedUrl {
    fn default() -> Self {
        Self(Entity::PLACEHOLDER)
    }
}

#[vmux_ecs::component(reflect = "vmux_history", default, copy)]
pub enum TransitionType {
    #[default]
    Link,
    Typed,
    Reload,
    BackForward,
    Redirect,
    Other,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectiveStartupUrl(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalStartupUrl(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalStartupDir(pub Option<String>);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandlesPaneFontZoom;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandlesPaneRestart;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneFontZoomChange {
    Increase,
    Decrease,
    Reset,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneFontZoomRequest {
    pub entity: Entity,
    pub change: PaneFontZoomChange,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneRestartRequest {
    pub entity: Entity,
}
