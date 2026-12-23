use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::record::{Confirmed, Receipt};
use vmux_ecs::{
    Active, Operation, OperationCompleted, ProfileId, ProfileLabel, Ready, Revision, Uuid as Id,
};

use super::{
    Accepted, AwaitReload, Commit, Creation, Initializing, MutationCompleted, Proposal, Sent,
    Target, WriteCompleted, WriteFailure, Writing,
};
use crate::account::Set;
use crate::catalog::{Catalog, Error, Loading, Root};
use crate::profile::{Account, Binding, Failure, Profile, SyncEnabled};

pub(super) struct FinalizePlugin;

impl bevy_app::Plugin for FinalizePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                collect
                    .run_if(on_message::<WriteCompleted>)
                    .run_if(any_with_component::<Sent>),
                initialize
                    .run_if(any_with_component::<Committed>)
                    .run_if(any_with_component::<Initializing>),
                apply.run_if(any_with_component::<Committed>),
            )
                .chain()
                .in_set(Set::Apply),
        )
        .add_systems(
            Update,
            (
                replayed.run_if(any_with_component::<AwaitReload>),
                reply
                    .pipe(send_mutation_replies)
                    .run_if(any_with_component::<Accepted>),
            )
                .chain()
                .in_set(Set::Reply),
        );
    }
}

#[derive(Component)]
struct Committed(Commit);

type Writes<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        &'static Id,
        &'static Target,
        Option<&'static Name>,
        Has<Creation>,
        Has<Initializing>,
        Option<&'static Binding>,
        Option<&'static SyncEnabled>,
    ),
    With<Sent>,
>;

fn collect(
    mut events: MessageMutator<WriteCompleted>,
    active: Writes,
    catalog: Catalog,
    proposals: Query<(Entity, &ChildOf), With<Proposal>>,
    mut generations: Generations,
    mut commands: Commands,
    mut replies: MessageWriter<MutationCompleted>,
) {
    for event in events.read() {
        let Some(result) = event.result.take() else {
            continue;
        };
        let Ok((parent, id, target, _, creation, initializing, _, _)) = active.get(event.entity)
        else {
            continue;
        };
        let root = parent.parent();
        let Ok(mut generation) = generations.get_mut(root) else {
            continue;
        };
        let commit = match result {
            Ok(commit) => commit,
            Err(error) => {
                let failure = match error {
                    WriteFailure::Conflict => Failure::conflict(),
                    WriteFailure::Storage(error) => Failure::storage(error),
                };
                if !initializing {
                    replies.write(MutationCompleted::failed(
                        root,
                        id,
                        failure.clone(),
                        creation,
                    ));
                }
                commands.entity(root).remove::<Writing>();
                if failure == Failure::conflict() {
                    commands.entity(root).remove::<Ready>().remove::<Loading>();
                } else if initializing {
                    commands
                        .entity(root)
                        .insert(Error(failure))
                        .remove::<Loading>();
                }
                commands.entity(event.entity).despawn();
                continue;
            }
        };
        if commit.receipt.operation_id.to_string() != id.0
            || commit.receipt.revision == 0
            || commit.receipt.revision > i64::MAX as u64
            || (!commit.replayed && commit.receipt.entity_id != target.0)
        {
            if !initializing {
                let failure = Failure::invalid_store();
                replies.write(MutationCompleted::failed(root, id, failure, creation));
            }
            commands
                .entity(root)
                .insert(Error(Failure::invalid_store()))
                .remove::<Writing>()
                .remove::<Loading>();
            commands.entity(event.entity).despawn();
            continue;
        }
        if commit.replayed {
            for (entity, parent) in &proposals {
                if parent.parent() == event.entity {
                    commands.entity(entity).despawn();
                }
            }
            commands
                .entity(event.entity)
                .insert(AwaitReload(commit))
                .remove::<Sent>();
            commands
                .entity(root)
                .remove::<Ready>()
                .remove::<Loading>()
                .remove::<Writing>();
            continue;
        }
        generation.0 = generation.0.max(commit.generation);
        let Some(_) = catalog.account(root) else {
            continue;
        };
        commands.entity(event.entity).insert(Committed(commit));
    }
}

type Initializations<'w, 's> =
    Query<'w, 's, (Entity, &'static ChildOf, &'static Committed), (With<Sent>, With<Initializing>)>;

fn initialize(pending: Initializations, catalog: Catalog, mut commands: Commands) {
    for (operation, parent, committed) in &pending {
        let root = parent.parent();
        let commit = &committed.0;
        let mut confirmations = Vec::new();
        let Ok(selection_component) = catalog.selections.get(root) else {
            continue;
        };
        let selection = &selection_component.0;
        for entity in catalog.entities(root) {
            if let Ok((_, id, directory, _, _, revision, _)) = catalog.profiles.get(entity) {
                let mut profile = commands.entity(entity);
                profile.insert(ProfileLabel);
                if directory.0 == *selection {
                    profile.insert(Active);
                }
                if let Ok(entity_id) = id.0.parse() {
                    confirmations.push((
                        entity,
                        Receipt {
                            operation_id: commit.receipt.operation_id,
                            entity_id,
                            revision: revision.0,
                        },
                    ));
                }
            } else {
                confirmations.push((entity, commit.receipt.clone()));
            }
        }
        commands
            .entity(root)
            .insert(Ready)
            .remove::<Loading>()
            .remove::<Error>()
            .remove::<Writing>();
        commands
            .entity(operation)
            .insert((Confirmed(confirmations), Accepted(commit.clone())))
            .remove::<Committed>()
            .remove::<Sent>();
    }
}

type Applications<'w, 's> =
    Query<'w, 's, (Entity, &'static Committed), (With<Sent>, Without<Initializing>)>;

fn apply(
    pending: Applications,
    active: Writes,
    catalog: Catalog,
    proposals: Query<(Entity, &ChildOf), With<Proposal>>,
    mut commands: Commands,
) {
    for (operation, committed) in &pending {
        let Ok((parent, _, _, name, creation, _, binding, sync)) = active.get(operation) else {
            continue;
        };
        let root = parent.parent();
        let commit = &committed.0;
        let mut confirmations = Vec::new();
        let target = if let Some(binding) = binding {
            let Some((account, _)) = catalog.account(root) else {
                continue;
            };
            commands
                .entity(account)
                .insert((binding.clone(), Revision(commit.receipt.revision)));
            if !crate::BindingState::from(binding).linked {
                for (_, id, _, _, owner, revision, _) in &catalog.profiles {
                    if owner.0 != account {
                        continue;
                    }
                    let Ok(profile_id) = id.0.parse() else {
                        continue;
                    };
                    let Some(profile) = catalog.profile(root, profile_id) else {
                        continue;
                    };
                    let revision = revision.0 + 1;
                    commands
                        .entity(profile)
                        .insert((SyncEnabled(false), Revision(revision)));
                    confirmations.push((
                        profile,
                        Receipt {
                            operation_id: commit.receipt.operation_id,
                            entity_id: profile_id,
                            revision,
                        },
                    ));
                }
            }
            account
        } else if creation {
            let Some((entity, _)) = proposals
                .iter()
                .find(|(_, parent)| parent.parent() == operation)
            else {
                continue;
            };
            commands
                .entity(entity)
                .remove::<Proposal>()
                .remove::<ChildOf>()
                .insert((ProfileLabel, Revision(commit.receipt.revision)));
            entity
        } else {
            let Some(entity) = catalog.profile(root, commit.receipt.entity_id) else {
                continue;
            };
            commands
                .entity(entity)
                .insert(Revision(commit.receipt.revision));
            if let Some(sync) = sync {
                commands.entity(entity).insert(*sync);
            } else if let Some(name) = name {
                commands
                    .entity(entity)
                    .insert(Name::new(name.as_str().to_string()));
            }
            entity
        };
        confirmations.push((target, commit.receipt.clone()));
        commands
            .entity(operation)
            .insert((Confirmed(confirmations), Accepted(commit.clone())))
            .remove::<Committed>()
            .remove::<Sent>();
        commands.entity(root).remove::<Writing>().remove::<Error>();
    }
}

fn replayed(
    pending: Query<(Entity, &ChildOf, &AwaitReload), With<Operation>>,
    ready: Query<(), (With<Root>, With<Ready>)>,
    catalog: Catalog,
    mut commands: Commands,
) {
    for (operation, parent, commit) in &pending {
        let root = parent.parent();
        if !ready.contains(root) {
            continue;
        }
        if catalog
            .account(root)
            .is_some_and(|(_, id)| id == commit.0.receipt.entity_id)
        {
            commands
                .entity(operation)
                .insert(Accepted(commit.0.clone()))
                .remove::<AwaitReload>();
        } else if let Some(entity) = catalog.profile(root, commit.0.receipt.entity_id)
            && let Ok(profile) = catalog.profiles.get(entity)
        {
            let directory = profile.2.clone();
            commands
                .entity(operation)
                .insert((directory, Accepted(commit.0.clone())))
                .remove::<AwaitReload>();
        }
    }
}

fn reply(pending: AcceptedWrites, mut commands: Commands) -> Vec<MutationCompleted> {
    let mut completed = Vec::new();
    for (operation, parent, accepted, directory, creation, initializing) in &pending {
        if !initializing {
            completed.push(MutationCompleted {
                root: parent.parent(),
                operation_id: accepted.0.receipt.operation_id,
                result: Ok(accepted.0.receipt.clone()),
                directory_id: directory.map(|directory| directory.0.clone()),
                created: creation,
            });
        }
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Ok(()),
        });
        commands.entity(operation).despawn();
    }
    completed
}

fn send_mutation_replies(
    In(completed): In<Vec<MutationCompleted>>,
    mut replies: MessageWriter<MutationCompleted>,
) {
    for reply in completed {
        replies.write(reply);
    }
}

type Generations<'w, 's> =
    Query<'w, 's, &'static mut Revision, (With<Root>, Without<Profile>, Without<Account>)>;

type AcceptedWrites<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Accepted,
        Option<&'static ProfileId>,
        Has<Creation>,
        Has<Initializing>,
    ),
    Without<Confirmed>,
>;
