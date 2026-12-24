use crate::mutations::Proposal;
use crate::profile::{Account, Binding, Failure, Owner, Profile, SyncEnabled};
use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use uuid::Uuid;
use vmux_ecs::record::{Record, Scope};
use vmux_ecs::{Order, ProfileId, Revision, Uuid as Id};
use vmux_profile::Profile as Directory;

mod adoption;
mod loading;

pub(crate) struct CatalogPlugin;

impl bevy_app::Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ReadRequest>()
            .add_message::<ReadCompleted>()
            .add_message::<RetryRequest>()
            .add_plugins((loading::LoadingPlugin, adoption::AdoptionPlugin));
    }
}

#[derive(Component)]
pub struct Root;

#[derive(Bundle)]
pub struct RootBundle {
    pub root: Root,
    pub name: Name,
    pub location: Location,
    pub selection: Selection,
    pub revision: Revision,
    pub order: Order,
}

impl RootBundle {
    pub fn at(data: impl Into<std::path::PathBuf>, active: &str) -> Self {
        Self {
            root: Root,
            name: Name::new("Account store"),
            location: Location(data.into()),
            selection: Selection(String::from(Directory::named(active))),
            revision: Revision(0),
            order: Order(0),
        }
    }
}

#[derive(Component)]
#[component(immutable)]
pub struct Location(pub std::path::PathBuf);

#[derive(Component)]
#[component(immutable)]
pub struct Selection(pub String);

#[derive(Component)]
pub struct Error(pub Failure);

#[derive(Message)]
pub struct RetryRequest(pub Entity);

#[derive(Message)]
pub struct ReadRequest {
    pub entity: Entity,
    pub root: Entity,
}

#[derive(Message)]
pub struct ReadCompleted {
    pub entity: Entity,
    pub result: Option<Result<Loaded, String>>,
}

pub struct Loaded {
    pub generation: u64,
    pub records: Vec<Record>,
    pub directories: Vec<DirectoryObservation>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct DirectoryObservation {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Component)]
pub(crate) struct Loading;

#[derive(Component)]
pub(super) struct Load;

#[derive(Component)]
pub(super) struct Fresh;

#[derive(Component)]
pub(super) struct Observed;

#[derive(Component)]
pub(super) struct ReadGeneration(pub(super) u64);

#[derive(SystemParam)]
pub(crate) struct Catalog<'w, 's> {
    accounts: Query<
        'w,
        's,
        (
            Entity,
            &'static Id,
            &'static Scope,
            Option<&'static ChildOf>,
        ),
        (With<Account>, Without<Root>),
    >,
    pub(crate) profiles: Query<
        'w,
        's,
        (
            Entity,
            &'static Id,
            &'static ProfileId,
            &'static Name,
            &'static Owner,
            &'static Revision,
            &'static Scope,
        ),
        (With<Profile>, Without<Root>, Without<Proposal>),
    >,
    pub(crate) selections: Query<'w, 's, &'static Selection, With<Root>>,
    bindings: Query<'w, 's, &'static Binding, With<Account>>,
    consent: Query<'w, 's, &'static SyncEnabled, With<Profile>>,
}

impl Catalog<'_, '_> {
    pub(crate) fn account(&self, root: Entity) -> Option<(Entity, Uuid)> {
        for (entity, id, _, parent) in &self.accounts {
            if parent.is_some_and(|parent| parent.parent() == root) {
                return Some((entity, id.0.parse().ok()?));
            }
        }
        None
    }

    pub(crate) fn entities(&self, root: Entity) -> Vec<Entity> {
        let Some((account, _)) = self.account(root) else {
            return Vec::new();
        };
        let mut entities = vec![account];
        for (entity, _, _, _, owner, _, _) in &self.profiles {
            if owner.0 == account {
                entities.push(entity);
            }
        }
        entities
    }

    pub(crate) fn profile(&self, root: Entity, id: Uuid) -> Option<Entity> {
        let (account, _) = self.account(root)?;
        for (entity, identity, _, _, owner, _, _) in &self.profiles {
            if owner.0 == account && identity.0 == id.to_string() {
                return Some(entity);
            }
        }
        None
    }

    pub(crate) fn directory(&self, account: Entity, id: &str) -> Option<Entity> {
        for (entity, _, directory, _, owner, _, _) in &self.profiles {
            if owner.0 == account && directory.0 == id {
                return Some(entity);
            }
        }
        None
    }

    pub(crate) fn available_directory(&self, account: Entity, name: &str) -> String {
        let base = String::from(Directory::named(name));
        let mut directory = base.clone();
        for suffix in 2usize.. {
            if self.directory(account, &directory).is_none() {
                break;
            }
            directory = format!("{base}-{suffix}");
        }
        directory
    }

    pub(crate) fn validate(&self, entities: &[Entity]) -> Result<(Entity, Uuid), Failure> {
        let mut account = None;
        for entity in entities {
            if let Ok((entity, id, scope, _)) = self.accounts.get(*entity) {
                let id: Uuid = id.0.parse().map_err(|_| Failure::invalid_store())?;
                if account.is_some() || scope.0 != id {
                    return Err(Failure::invalid_store());
                }
                account = Some((entity, id));
            }
        }
        let (account, scope) = account.ok_or(Failure::invalid_store())?;
        let binding = self.bindings.get(account).ok();
        if binding.is_some_and(|binding| !crate::BindingState::from(binding).valid) {
            return Err(Failure::invalid_store());
        }
        let mut directories = std::collections::HashSet::new();
        for entity in entities {
            if *entity == account {
                continue;
            }
            let Ok((_, _, directory, _, owner, _, stored_scope)) = self.profiles.get(*entity)
            else {
                return Err(Failure::invalid_store());
            };
            if owner.0 != account
                || (self.consent.get(*entity).is_ok_and(|consent| consent.0)
                    && !binding.is_some_and(|binding| crate::BindingState::from(binding).linked))
                || stored_scope.0 != scope
                || Directory::named(&directory.0).id() != directory.0
                || !directories.insert(&directory.0)
            {
                return Err(Failure::invalid_store());
            }
        }
        Ok((account, scope))
    }
}
