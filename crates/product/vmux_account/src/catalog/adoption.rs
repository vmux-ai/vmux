use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::collections::HashSet;
use uuid::Uuid;
use vmux_contract::{ProfileId, ProfileLabel};
use vmux_ecs::record::{CaptureSpec, Persisted, Restored, Scope, StoreOwner};
use vmux_ecs::{Active, EntityTarget, Loading, Ready, Revision, Uuid as Id};
use vmux_profile::Profile as Directory;

use super::{Error, Fresh, Load, Observed, ReadGeneration, Root, Selection};
use crate::account::Set;
use crate::mutations::{EnsureDirectory, Initializing, Proposal, Target, Writing};
use crate::profile::{Account, Binding, Failure, FailureKind, Owner, Profile, SyncEnabled};

pub(super) struct AdoptionPlugin;

impl bevy_app::Plugin for AdoptionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (validate, reconcile, adopt).chain().in_set(Set::Adopt),
        );
    }
}

#[derive(Component)]
struct Validated;

#[derive(Component)]
struct CaptureRequired;

fn validate(
    pending: Populated<(Entity, &ChildOf, &Restored, &ReadGeneration, Has<Fresh>), With<Load>>,
    observations: Query<(&ChildOf, &ProfileId, Option<&Name>), With<Observed>>,
    accounts: Query<(Entity, &Id, &Scope, Option<&Binding>), (With<Account>, Without<Root>)>,
    profiles: Query<
        (&ProfileId, &Owner, &Scope, Option<&SyncEnabled>),
        (With<Profile>, Without<Root>, Without<Proposal>),
    >,
    mut commands: Commands,
) {
    for (operation, parent, restored, _, _) in &pending {
        let root = parent.parent();
        let Ok(entities) = restored.0.as_ref() else {
            commands
                .entity(root)
                .insert(Error(Failure::from(FailureKind::InvalidStore)))
                .remove::<Loading>();
            commands.entity(operation).despawn();
            continue;
        };
        let validated = (|| -> Result<(Entity, Uuid), Failure> {
            let mut found = None;
            for &entity in entities {
                if let Ok((entity, id, scope, binding)) = accounts.get(entity) {
                    let id: Uuid =
                        id.0.parse()
                            .map_err(|_| Failure::from(FailureKind::InvalidStore))?;
                    if found.is_some() || scope.0 != id {
                        return Err(Failure::from(FailureKind::InvalidStore));
                    }
                    found = Some((entity, id, binding));
                }
            }
            let (account, scope, binding) =
                found.ok_or(Failure::from(FailureKind::InvalidStore))?;
            if binding.is_some_and(|binding| !crate::BindingState::from(binding).valid) {
                return Err(Failure::from(FailureKind::InvalidStore));
            }
            let linked = binding.is_some_and(|binding| crate::BindingState::from(binding).linked);
            let mut directories = HashSet::new();
            for &entity in entities {
                if entity == account {
                    continue;
                }
                let Ok((directory, owner, stored_scope, consent)) = profiles.get(entity) else {
                    return Err(Failure::from(FailureKind::InvalidStore));
                };
                if owner.0 != account
                    || (consent.is_some_and(|c| c.0) && !linked)
                    || stored_scope.0 != scope
                    || Directory::named(&directory.0).id() != directory.0
                    || !directories.insert(&directory.0)
                {
                    return Err(Failure::from(FailureKind::InvalidStore));
                }
            }
            for (owner, directory, _) in &observations {
                if owner.parent() == operation && Directory::named(&directory.0).id() != directory.0
                {
                    return Err(Failure::from(FailureKind::InvalidStore));
                }
            }
            Ok((account, scope))
        })();
        match validated {
            Ok((account, scope)) => {
                commands.entity(operation).insert((
                    EntityTarget::<Account>::new(account),
                    Scope(scope),
                    Validated,
                ));
            }
            Err(error) => {
                commands
                    .entity(root)
                    .insert(Error(error))
                    .remove::<Loading>();
                commands.entity(operation).despawn();
            }
        }
    }
}

fn reconcile(
    mut pending: Populated<(Entity, &ChildOf, &mut Restored, Has<Fresh>), With<Load>>,
    validated: Query<(&EntityTarget<Account>, &Scope), With<Validated>>,
    observations: Query<(&ChildOf, &ProfileId, Option<&Name>), With<Observed>>,
    selections: Query<&Selection, With<Root>>,
    profiles: Query<(&ProfileId, &Owner), (With<Profile>, Without<Root>, Without<Proposal>)>,
    mut commands: Commands,
) {
    for (operation, parent, mut restored, fresh) in &mut pending {
        let root = parent.parent();
        let Ok((target, scope)) = validated.get(operation) else {
            continue;
        };
        let account = vmux_ecs::EntityTargetOps(*target).entity();
        let scope = scope.0;
        let Ok(selection) = selections.get(root) else {
            continue;
        };
        let Ok(entities) = restored.0.as_ref() else {
            continue;
        };
        let mut captured = entities.clone();
        let mut changed = fresh;
        let mut selected = profiles
            .iter()
            .any(|(directory, owner)| owner.0 == account && directory.0 == selection.0);
        for (owner, directory, name) in &observations {
            if owner.parent() != operation {
                continue;
            }
            if profiles
                .iter()
                .any(|(existing, owner)| owner.0 == account && existing.0 == directory.0)
            {
                continue;
            }
            let label = name
                .and_then(|name| String::try_from(crate::profile::ProfileName(name.as_str())).ok())
                .unwrap_or_else(|| {
                    Name::from(crate::profile::ProfileName(&directory.0))
                        .as_str()
                        .to_string()
                });
            let entity = commands
                .spawn(crate::profile::ProfileBundle::from((
                    scope,
                    Uuid::new_v4(),
                    directory.0.as_str(),
                    label.as_str(),
                    account,
                )))
                .id();
            captured.push(entity);
            selected |= directory.0 == selection.0;
            changed = true;
        }
        if captured.is_empty() {
            continue;
        }
        if !selected {
            let label = Name::from(crate::profile::ProfileName(&selection.0));
            let entity = commands
                .spawn(crate::profile::ProfileBundle::from((
                    scope,
                    Uuid::new_v4(),
                    selection.0.as_str(),
                    label.as_str(),
                    account,
                )))
                .id();
            captured.push(entity);
            commands
                .entity(operation)
                .insert(EnsureDirectory(selection.0.clone()));
            changed = true;
        }
        restored.0 = Ok(captured);
        if changed {
            commands.entity(operation).insert(CaptureRequired);
        }
    }
}

fn adopt(
    pending: Populated<(Entity, &ChildOf, &Restored, &ReadGeneration, Has<Fresh>), With<Load>>,
    validated: Query<(&EntityTarget<Account>, &Scope), With<Validated>>,
    required: Query<(), With<CaptureRequired>>,
    mut roots: Query<(&Selection, &mut Revision), (With<Root>, Without<Profile>, Without<Account>)>,
    accounts: Query<(Entity, &Id, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    profiles: Query<&ProfileId, (With<Profile>, Without<Root>, Without<Proposal>)>,
    mut commands: Commands,
) {
    for (operation, parent, restored, generation, fresh) in &pending {
        let root = parent.parent();
        let Ok((target, scope)) = validated.get(operation) else {
            continue;
        };
        let Ok(entities) = restored.0.as_ref() else {
            continue;
        };
        let account = vmux_ecs::EntityTargetOps(*target).entity();
        let scope = scope.0;
        let Ok((selection, mut revision)) = roots.get_mut(root) else {
            continue;
        };
        let old = accounts
            .iter()
            .find(|(_, id, owner)| {
                owner.is_some_and(|owner| owner.parent() == root) && id.0.parse::<Uuid>().is_ok()
            })
            .map(|(entity, _, _)| entity);
        let captured = entities;
        commands
            .entity(account)
            .remove::<StoreOwner>()
            .insert(ChildOf(root));
        if let Some(old) = old
            && old != account
        {
            commands.entity(old).despawn();
        }
        revision.0 = generation.0;
        commands
            .entity(operation)
            .remove::<Validated>()
            .remove::<EntityTarget<Account>>()
            .remove::<Scope>()
            .remove::<Restored>()
            .remove::<Load>();
        if required.contains(operation) {
            if fresh {
                for entity in captured {
                    commands.entity(*entity).insert(Persisted(0));
                }
            }
            commands.entity(root).insert(Writing);
            commands.entity(operation).insert((
                Initializing,
                Target(scope),
                CaptureSpec {
                    scope_id: scope,
                    entities: captured.clone(),
                },
            ));
        } else {
            for entity in captured {
                if let Ok(directory) = profiles.get(*entity) {
                    let mut profile = commands.entity(*entity);
                    profile.insert(ProfileLabel);
                    if directory.0 == selection.0 {
                        profile.insert(Active);
                    }
                }
            }
            commands
                .entity(root)
                .insert(Ready)
                .remove::<Loading>()
                .remove::<Error>();
            commands.entity(operation).despawn();
        }
    }
}
