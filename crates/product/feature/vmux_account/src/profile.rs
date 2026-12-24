use bevy_ecs::prelude::*;
use bevy_ecs::reflect::ReflectComponent;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use vmux_ecs::record::{Format, Persisted, ReflectRelationship, ReflectStored, Scope};
use vmux_ecs::{ProfileId, Revision, Uuid as Id};

#[derive(Component, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize, Stored, @Format::new("account", 1))]
pub struct Account;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize, Stored, @Format::new("account_binding", 1))]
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
pub struct SyncEnabled(pub bool);

#[derive(Bundle)]
pub(crate) struct AccountBundle {
    account: Account,
    id: Id,
    name: Name,
    scope: Scope,
    revision: Revision,
    persisted: Persisted,
}

impl From<Uuid> for AccountBundle {
    fn from(id: Uuid) -> Self {
        Self {
            account: Account,
            id: Id(id.to_string()),
            name: Name::new("Local account"),
            scope: Scope(id),
            revision: Revision(1),
            persisted: Persisted(0),
        }
    }
}

#[derive(Component, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize, Stored, @Format::new("profile", 1))]
pub struct Profile;

#[derive(Bundle)]
pub(crate) struct ProfileBundle {
    profile: Profile,
    id: Id,
    directory: ProfileId,
    name: Name,
    scope: Scope,
    revision: Revision,
    persisted: Persisted,
    owner: Owner,
}

impl From<(Uuid, Uuid, &str, &str, Entity)> for ProfileBundle {
    fn from((scope, id, directory, name, owner): (Uuid, Uuid, &str, &str, Entity)) -> Self {
        Self {
            profile: Profile,
            id: Id(id.to_string()),
            directory: ProfileId(directory.to_string()),
            name: Name::new(name.to_string()),
            scope: Scope(scope),
            revision: Revision(1),
            persisted: Persisted(0),
            owner: Owner(owner),
        }
    }
}

pub(crate) struct ProfileName<'a>(pub &'a str);

impl ProfileName<'_> {
    pub(crate) fn validate(&self) -> Result<String, Failure> {
        let name = self.0.trim();
        if name.is_empty() || name.chars().count() > 256 || name.chars().any(char::is_control) {
            return Err(Failure::invalid_name());
        }
        Ok(name.to_string())
    }

    pub(crate) fn label(&self) -> String {
        let mut characters = self.0.chars();
        match characters.next() {
            Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
            None => "Personal".into(),
        }
    }
}

#[derive(Component, Reflect)]
#[reflect(Component, Relationship, @Format::new("account", 1))]
#[relationship(relationship_target = Profiles)]
pub struct Owner(pub Entity);

#[derive(Component, Default)]
#[relationship_target(relationship = Owner, linked_spawn)]
pub struct Profiles(Vec<Entity>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub(crate) kind: FailureKind,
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
