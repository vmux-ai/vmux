use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_contract::ProfileId;
use vmux_ecs::record::{Persisted, Scope};
use vmux_ecs::{Revision, Uuid as Id};

pub use vmux_contract::account::{
    Account, Binding, BindingState, Failure, FailureKind, Owner, Profile, SyncEnabled,
};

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

impl TryFrom<ProfileName<'_>> for String {
    type Error = Failure;

    fn try_from(profile_name: ProfileName<'_>) -> Result<Self, Self::Error> {
        let name = profile_name.0.trim();
        if name.is_empty() || name.chars().count() > 256 || name.chars().any(char::is_control) {
            return Err(Failure::from(FailureKind::InvalidName));
        }
        Ok(name.to_string())
    }
}

impl From<ProfileName<'_>> for Name {
    fn from(profile_name: ProfileName<'_>) -> Self {
        let mut characters = profile_name.0.chars();
        match characters.next() {
            Some(first) => {
                Self::new(first.to_uppercase().collect::<String>() + characters.as_str())
            }
            None => Self::new("Personal"),
        }
    }
}
