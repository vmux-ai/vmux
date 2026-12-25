use bevy_ecs::reflect::ReflectComponent;

pub use registration::{
    AliasCompleted, AliasRequest, ArchiveProjectRequest, Archived, Error, Hidden, LoadCompleted,
    LoadError, LoadRequest, Project, ProjectChanged, ProjectPlugin, ProjectSaved, Registered,
    Registrations, RemoveProjectRequest, Repository, Root, SaveProjectRequest, StoreSet, Ticket,
    WriteCompleted, WriteResult, WriteTaskRequest,
};
pub use route::ProjectRoute;
pub use snapshot::{Record, Snapshot};
pub use vmux_ecs::Revision;

#[cfg(feature = "contracts")]
pub mod contract;
#[cfg(feature = "filesystem")]
pub mod filesystem;
#[cfg(feature = "filesystem")]
mod platform;
mod registration;
mod route;
#[cfg(feature = "search")]
pub mod search;
mod snapshot;

#[derive(
    bevy_ecs::prelude::Component,
    bevy_reflect::Reflect,
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[cfg_attr(
    feature = "contracts",
    derive(rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)
)]
#[component(immutable)]
#[reflect(Component)]
pub struct ProjectId(pub String);
