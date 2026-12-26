use std::path::PathBuf;

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::schedule::ScheduleLabel;
use vmux_ecs::Revision;
pub use vmux_ecs::store::State;

use crate::snapshot::{ExtensionGrants, Index};

pub struct CatalogStore;

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionSchedule;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExtensionSet {
    Step,
    Resolve,
    Accept,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(State, Revision)]
pub struct Root(pub PathBuf);

#[derive(QueryData)]
pub(crate) struct RootScope {
    pub(crate) root: &'static Root,
    pub(crate) scope: &'static Scope,
}

#[derive(Component)]
pub struct Seed(pub Result<Index, String>);

#[derive(Component)]
pub struct Loaded;

#[derive(Component)]
#[require(Revision)]
pub struct Package;

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Id(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Version(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Popup(pub Option<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Icon(pub Option<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Permissions(pub Vec<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct OptionalPermissions(pub Vec<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct HostPermissions(pub Vec<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct OptionalHostPermissions(pub Vec<String>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SourceHash(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PublicKey(pub Option<String>);

#[derive(Component)]
#[require(Revision)]
pub struct Association;

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProfileId(pub String);

#[derive(Component)]
pub struct Enabled;

#[derive(Component)]
pub struct Pinned;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants(pub ExtensionGrants);

#[derive(Component)]
pub struct Installed;

#[derive(Component, Clone, Debug)]
pub struct PendingInstall {
    pub ticket: Ticket,
    pub profile: String,
    pub id: String,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct InstallOwner {
    pub package: Entity,
    pub association: Entity,
}

#[derive(Component)]
pub(crate) struct Installing(pub Entity);

#[derive(Component)]
pub struct WriteError(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub owner: Entity,
    pub directory: PathBuf,
    pub generation: u64,
}

#[derive(Component)]
pub(crate) struct Scope(pub Ticket);

#[derive(Message, Clone)]
pub struct LoadRequest(pub Ticket);

#[derive(Message)]
pub struct LoadCompleted {
    pub ticket: Ticket,
    pub result: Result<Index, String>,
}

#[derive(Message, Clone)]
pub struct WriteTaskRequest {
    pub ticket: Ticket,
    pub operation: Entity,
    pub revision: u64,
    pub snapshot: Index,
}

#[derive(Message)]
pub struct WriteCompleted {
    pub ticket: Ticket,
    pub operation: Entity,
    pub revision: u64,
    pub result: Result<(), String>,
}

#[derive(Message)]
pub struct Changed(pub Entity);

#[derive(Message)]
pub struct CleanupCompleted {
    pub ticket: Ticket,
    pub id: String,
    pub profile: String,
    pub result: Result<(), String>,
}

#[derive(Message, Clone)]
pub struct CleanupRequest {
    pub ticket: Ticket,
    pub id: String,
    pub profile: String,
    pub package: bool,
}

#[derive(Component, Debug)]
pub struct PreparedEvidence(pub Vec<Evidence>);

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Evidence {
    pub id: String,
    pub profile: String,
    pub source_hash: Option<String>,
    pub declared_permissions: Option<Vec<String>>,
    pub optional_permissions: Option<Vec<String>>,
    pub host_permissions: Option<Vec<String>>,
    pub optional_host_permissions: Option<Vec<String>>,
    pub grant_enabled_profiles: bool,
    pub error: Option<String>,
}
