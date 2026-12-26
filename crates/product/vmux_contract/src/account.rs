use std::path::PathBuf;
use std::time::Instant;

use bevy_ecs::prelude::*;
use bevy_ecs::reflect::ReflectComponent;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use vmux_ecs::Uuid as EcsUuid;
use vmux_ecs::record::{Format, Receipt, Record, ReflectRelationship, ReflectStored};

#[derive(Component)]
pub struct Root;

#[derive(Component)]
#[component(immutable)]
pub struct Location(pub PathBuf);

#[derive(Component)]
#[component(immutable)]
pub struct Selection(pub String);

#[derive(Component, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize, Stored, @Format::new("account", 1))]
#[type_path = "vmux_ecs::account"]
pub struct Account;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize, Stored, @Format::new("account_binding", 1))]
#[type_path = "vmux_ecs::account"]
pub struct Binding {
    pub server: String,
    pub account_id: Option<String>,
    pub credential_generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingState {
    pub linked: bool,
    pub valid: bool,
}

impl From<&Binding> for BindingState {
    fn from(binding: &Binding) -> Self {
        let linked = binding.account_id.is_some();
        let valid = match &binding.account_id {
            Some(id) => {
                !binding.server.is_empty()
                    && binding.credential_generation > 0
                    && binding.server.len() <= 512
                    && !binding.server.chars().any(char::is_control)
                    && Uuid::parse_str(id).is_ok_and(|id| !id.is_nil())
            }
            None => binding.server.is_empty() && binding.credential_generation == 0,
        };
        Self { linked, valid }
    }
}

#[derive(
    Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
#[reflect(Component, Serialize, Deserialize, Stored, @Format::new("profile_sync", 1))]
#[type_path = "vmux_ecs::account"]
pub struct SyncEnabled(pub bool);

#[derive(Component, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize, Stored, @Format::new("profile", 1))]
#[type_path = "vmux_ecs::account"]
pub struct Profile;

#[derive(Component, Reflect)]
#[reflect(Component, Relationship, @Format::new("account", 1))]
#[type_path = "vmux_ecs::account"]
#[relationship(relationship_target = Profiles)]
pub struct Owner(pub Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = Owner, linked_spawn)]
pub struct Profiles(Vec<Entity>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    detail: Option<String>,
}

impl Failure {
    fn new(kind: FailureKind) -> Self {
        Self { kind, detail: None }
    }

    pub fn kind(&self) -> FailureKind {
        self.kind
    }

    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    pub fn storage(detail: String) -> Self {
        Self {
            kind: FailureKind::Storage,
            detail: Some(detail),
        }
    }

    pub fn invalid_name() -> Self {
        Self::new(FailureKind::InvalidName)
    }

    pub fn unknown_profile() -> Self {
        Self::new(FailureKind::UnknownProfile)
    }

    pub fn not_ready() -> Self {
        Self::new(FailureKind::NotReady)
    }

    pub fn conflict() -> Self {
        Self::new(FailureKind::Conflict)
    }

    pub fn invalid_store() -> Self {
        Self::new(FailureKind::InvalidStore)
    }

    pub fn account_mismatch() -> Self {
        Self::new(FailureKind::AccountMismatch)
    }

    pub fn not_linked() -> Self {
        Self::new(FailureKind::NotLinked)
    }

    pub fn not_authenticated() -> Self {
        Self::new(FailureKind::NotAuthenticated)
    }

    pub fn authorization_expired() -> Self {
        Self::new(FailureKind::AuthorizationExpired)
    }

    pub fn access_denied() -> Self {
        Self::new(FailureKind::AccessDenied)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    InvalidName,
    UnknownProfile,
    NotReady,
    Conflict,
    Storage,
    InvalidStore,
    AccountMismatch,
    NotLinked,
    NotAuthenticated,
    AuthorizationExpired,
    AccessDenied,
}

#[derive(Component)]
pub struct Error(pub Failure);

#[derive(Message)]
pub struct RetryRequest(pub Entity);

#[derive(Message)]
pub struct ConnectRequest {
    pub root: Entity,
    pub account_id: Uuid,
}

#[derive(Message)]
pub struct DisconnectRequest {
    pub root: Entity,
    pub account_id: Uuid,
}

#[derive(Message)]
pub struct CancelConnectRequest {
    pub root: Entity,
    pub account_id: Uuid,
    pub connection_id: Uuid,
}

#[derive(Component)]
#[require(Phase)]
pub struct Connection;

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Connecting,
    Authorizing,
    AwaitingApproval,
    Registering,
    Challenging,
    Verifying,
    LookingUp,
    Saving,
    Connected,
}

#[derive(Component)]
pub struct Authorization {
    pub user_code: String,
    pub verification_uri: String,
}

#[derive(Component)]
pub struct ConnectionError(pub Failure);

#[derive(Component)]
pub struct Disconnecting;

#[derive(Component)]
pub struct CloudAvailable;

#[derive(Message)]
pub struct CreateRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub name: String,
}

#[derive(Message)]
pub struct RenameRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub profile_id: Uuid,
    pub name: String,
}

#[derive(Message)]
pub struct LinkRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub account_id: Uuid,
    pub binding: Binding,
}

#[derive(Message)]
pub struct SyncRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub account_id: Uuid,
    pub binding_revision: u64,
    pub profile_id: Uuid,
    pub enabled: bool,
}

#[derive(Message)]
pub struct MutationCompleted {
    pub root: Entity,
    pub operation_id: Uuid,
    pub result: Result<Receipt, Failure>,
    pub directory_id: Option<String>,
    pub created: bool,
}

impl From<(Entity, &EcsUuid, Failure, bool)> for MutationCompleted {
    fn from((root, id, failure, created): (Entity, &EcsUuid, Failure, bool)) -> Self {
        Self {
            root,
            operation_id: id.0.parse().unwrap_or_else(|_| Uuid::nil()),
            result: Err(failure),
            directory_id: None,
            created,
        }
    }
}

#[derive(Component, Clone, PartialEq, Eq)]
#[relationship(relationship_target = RelayAssertions)]
pub struct RelayAssertion {
    #[relationship]
    pub account: Entity,
    pub device_id: Uuid,
    pub compact: String,
    pub refresh_at: Option<Instant>,
}

#[derive(Component)]
#[relationship_target(relationship = RelayAssertion)]
pub struct RelayAssertions(Vec<Entity>);

#[derive(Component, Clone, PartialEq, Eq)]
pub struct RelayAssertionUnavailable(pub Failure);

#[derive(Component, Clone, Copy, Default)]
pub struct RemoteRevision(pub u64);

#[derive(Component, Clone, Copy, Default)]
pub struct SyncedRevision(pub u64);

#[derive(Component)]
pub struct RemoteDeleted;

#[derive(Component)]
pub struct RemoteProfile;

#[derive(Component)]
pub struct Conflict(pub Option<Record>);

#[derive(Message)]
pub struct ImportRequest {
    pub root: Entity,
    pub profile_id: Uuid,
    pub binding_revision: u64,
    pub remote_revision: u64,
}

#[derive(Message)]
pub struct KeepLocalRequest {
    pub root: Entity,
    pub profile_id: Uuid,
    pub binding_revision: u64,
    pub local_revision: u64,
    pub remote_revision: u64,
    pub conflict_id: Uuid,
}

#[derive(Message)]
pub struct UseRemoteRequest {
    pub root: Entity,
    pub profile_id: Uuid,
    pub binding_revision: u64,
    pub local_revision: u64,
    pub remote_revision: u64,
    pub conflict_id: Uuid,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfileSyncAvailable;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RemoteProfileVisible;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileSyncConflict {
    pub id: Uuid,
    pub remote_revision: u64,
    pub remote_deleted: bool,
    pub remote_name: Option<String>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileSyncActivity {
    pub pending: bool,
    pub active: bool,
    pub conflict: Option<ProfileSyncConflict>,
}
