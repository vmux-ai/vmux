use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::{CaptureRequest, Persisted, Restored, Scope, StoreOwner};
use vmux_ecs::{Active, EntityTarget, ProfileId, ProfileLabel, Ready, Revision};
use vmux_profile::Profile as Directory;

use super::{Catalog, Error, Fresh, Load, Loading, Observed, ReadGeneration, Root};
use crate::account::Set;
use crate::mutations::{EnsureDirectory, Initializing, Target, Writing};
use crate::profile::{Account, Failure, Profile};

pub(super) struct AdoptionPlugin;

impl bevy_app::Plugin for AdoptionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (validate, reconcile, adopt)
                .chain()
                .in_set(Set::Adopt)
                .run_if(any_with_component::<Load>)
                .run_if(any_with_component::<Restored>),
        );
    }
}

#[derive(Component)]
struct Validated;

#[derive(Component)]
struct CaptureRequired;

fn validate(
    pending: Restores,
    observations: Query<(&ChildOf, &ProfileId, Option<&Name>), With<Observed>>,
    catalog: Catalog,
    mut commands: Commands,
) {
    for (operation, parent, restored, _, _) in &pending {
        let root = parent.parent();
        let entities = match &restored.0 {
            Ok(entities) => entities,
            Err(_) => {
                commands
                    .entity(root)
                    .insert(Error(Failure::invalid_store()))
                    .remove::<Loading>();
                commands.entity(operation).despawn();
                continue;
            }
        };
        let (account, scope) = match catalog.validate(entities) {
            Ok(account) => account,
            Err(error) => {
                commands
                    .entity(root)
                    .insert(Error(error))
                    .remove::<Loading>();
                commands.entity(operation).despawn();
                continue;
            }
        };
        let mut valid = true;
        for (owner, directory, _) in &observations {
            if owner.parent() != operation {
                continue;
            }
            if Directory::named(&directory.0).id() != directory.0 {
                commands
                    .entity(root)
                    .insert(Error(Failure::invalid_store()))
                    .remove::<Loading>();
                commands.entity(operation).despawn();
                valid = false;
                break;
            }
        }
        if valid {
            commands.entity(operation).insert((
                EntityTarget::<Account>::new(account),
                Scope(scope),
                Validated,
            ));
        }
    }
}

fn reconcile(
    mut pending: Query<(Entity, &ChildOf, &mut Restored, Has<Fresh>), With<Load>>,
    validated: Query<(&EntityTarget<Account>, &Scope), With<Validated>>,
    observations: Query<(&ChildOf, &ProfileId, Option<&Name>), With<Observed>>,
    catalog: Catalog,
    mut commands: Commands,
) {
    for (operation, parent, mut restored, fresh) in &mut pending {
        let root = parent.parent();
        let Ok((target, scope)) = validated.get(operation) else {
            continue;
        };
        let account = vmux_ecs::EntityTargetOps(*target).entity();
        let scope = scope.0;
        let Ok(selection) = catalog.selections.get(root) else {
            continue;
        };
        let Ok(entities) = restored.0.as_ref() else {
            continue;
        };
        let mut captured = entities.clone();
        let mut changed = fresh;
        let mut selected = catalog.directory(account, &selection.0).is_some();
        for (owner, directory, name) in &observations {
            if owner.parent() != operation {
                continue;
            }
            if catalog.directory(account, &directory.0).is_some() {
                continue;
            }
            let label = name
                .and_then(|name| crate::profile::ProfileName(name.as_str()).validate().ok())
                .unwrap_or_else(|| crate::profile::ProfileName(&directory.0).label());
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
            let label = crate::profile::ProfileName(&selection.0).label();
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
    pending: Restores,
    validated: Query<(&EntityTarget<Account>, &Scope), With<Validated>>,
    required: Query<(), With<CaptureRequired>>,
    catalog: Catalog,
    mut generations: Generations,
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
        let Ok(selection) = catalog.selections.get(root) else {
            continue;
        };
        let old = catalog.account(root);
        let captured = entities;
        commands
            .entity(account)
            .remove::<StoreOwner>()
            .insert(ChildOf(root));
        if let Some((old, _)) = old
            && old != account
        {
            commands.entity(old).despawn();
        }
        if let Ok(mut revision) = generations.get_mut(root) {
            revision.0 = generation.0;
        }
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
                CaptureRequest {
                    scope_id: scope,
                    entities: captured.clone(),
                },
            ));
        } else {
            for entity in captured {
                if let Ok((_, _, directory, _, _, _, _)) = catalog.profiles.get(*entity) {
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

type Restores<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Restored,
        &'static ReadGeneration,
        Has<Fresh>,
    ),
    With<Load>,
>;

type Generations<'w, 's> =
    Query<'w, 's, &'static mut Revision, (With<Root>, Without<Profile>, Without<Account>)>;
