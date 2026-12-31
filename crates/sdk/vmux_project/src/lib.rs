use bevy_ecs::reflect::ReflectComponent;

pub use registration::{
    AliasCompleted, AliasRequest, Archived, DirectoryLookup, Error, Hidden, LoadCompleted,
    LoadError, LoadRequest, PendingProjectArchive, PendingProjectRemoval, PendingProjectSave,
    Project, ProjectChanged, ProjectPlugin, ProjectSaved, RecordLookup, Registered,
    RegistrationData, RegistrationFilter, Repository, Root, RootReady, StoreSet, Ticket, UrlLookup,
    WriteCompleted, WriteResult, WriteTaskRequest,
};
#[cfg(feature = "filesystem")]
pub use route::{AttachedProjectRoute, ResolvedRoute};
pub use route::{FormattedRoute, ProjectRoute, RoutePath};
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
