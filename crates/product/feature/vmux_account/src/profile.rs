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
