use bevy_ecs::prelude::Component;
#[cfg(not(feature = "host"))]
use bevy_ecs::prelude::{Entity, EntityEvent, Message};
#[cfg(not(feature = "host"))]
use vmux_api::json::JsonValue;
#[cfg(feature = "host")]
pub use vmux_manifest::settings::{
    ApplyValueRequest, CheckForUpdatesRequest, EditDraftRequest, FilterQueryRequest,
    ResetValueRequest,
};

#[vmux_api::contract(Default, Eq)]
pub enum UpdateCheckStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading {
        version: String,
    },
    Installing {
        version: String,
    },
    Ready {
        version: String,
    },
    Failed,
    Unavailable,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct CurrentUpdateCheckStatus(pub UpdateCheckStatus);

#[cfg(not(feature = "host"))]
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct CheckForUpdatesRequest;

#[cfg(not(feature = "host"))]
#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct ApplyValueRequest {
    #[event_target]
    pub entity: Entity,
    pub path: String,
    pub value: JsonValue,
}

#[cfg(not(feature = "host"))]
#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct EditDraftRequest {
    #[event_target]
    pub entity: Entity,
    pub path: String,
    pub draft: String,
}

#[cfg(not(feature = "host"))]
#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct FilterQueryRequest {
    #[event_target]
    pub entity: Entity,
    pub query: String,
}

#[cfg(not(feature = "host"))]
#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct ResetValueRequest {
    #[event_target]
    pub entity: Entity,
    pub path: String,
}
