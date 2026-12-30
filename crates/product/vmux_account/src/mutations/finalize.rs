use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_contract::{ProfileId, ProfileLabel};
use vmux_ecs::record::{Confirmed, Receipt};
use vmux_ecs::{Active, Loading, Operation, OperationCompleted, Ready, Revision, Uuid as Id};

use super::{
    Accepted, AwaitReload, Commit, Creation, Initializing, MutationCompleted, Proposal, Sent,
    Target, WriteCompleted, WriteFailure, Writing,
};
use crate::account::Set;
use crate::catalog::{Error, Root, Selection};
use crate::profile::{Account, Binding, Failure, FailureKind, Owner, Profile, SyncEnabled};

pub(super) struct FinalizePlugin;

impl bevy_app::Plugin for FinalizePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                collect.run_if(on_message::<WriteCompleted>),
                initialize,
                apply,
            )
                .chain()
                .in_set(Set::Apply),
        )
        .add_systems(
            Update,
            (replayed, reply.pipe(send_mutation_replies))
                .chain()
                .in_set(Set::Reply),
        );
    }
}

#[derive(Component)]
struct Committed(Commit);

fn collect(
    mut events: MessageMutator<WriteCompleted>,
    active: Populated<
        (
            &ChildOf,
            &Id,
            &Target,
            Option<&Name>,
            Has<Creation>,
            Has<Initializing>,
            Option<&Binding>,
            Option<&SyncEnabled>,
        ),
        With<Sent>,
    >,
    accounts: Query<(&Id, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    proposals: Query<(Entity, &ChildOf), With<Proposal>>,
    mut generations: Query<&mut Revision, (With<Root>, Without<Profile>, Without<Account>)>,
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
                    WriteFailure::Conflict => Failure::from(FailureKind::Conflict),
                    WriteFailure::Storage(error) => Failure::from((FailureKind::Storage, error)),
                };
                if !initializing {
                    replies.write(MutationCompleted::from((
                        root,
                        id,
                        failure.clone(),
                        creation,
                    )));
                }
                commands.entity(root).remove::<Writing>();
                if failure == Failure::from(FailureKind::Conflict) {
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
                let failure = Failure::from(FailureKind::InvalidStore);
                replies.write(MutationCompleted::from((root, id, failure, creation)));
            }
            commands
                .entity(root)
                .insert(Error(Failure::from(FailureKind::InvalidStore)))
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
        let has_account = accounts.iter().any(|(id, parent)| {
            parent.is_some_and(|p| p.parent() == root) && id.0.parse::<Uuid>().is_ok()
        });
        if !has_account {
            continue;
        }
        commands.entity(event.entity).insert(Committed(commit));
    }
}

fn initialize(
    pending: Populated<(Entity, &ChildOf, &Committed), (With<Sent>, With<Initializing>)>,
    selections: Query<&Selection, With<Root>>,
    accounts: Query<(Entity, &Id, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    profiles: Query<
        (Entity, &Id, &ProfileId, &Owner, &Revision),
        (With<Profile>, Without<Root>, Without<Proposal>),
    >,
    mut commands: Commands,
) {
    for (operation, parent, committed) in &pending {
        let root = parent.parent();
        let commit = &committed.0;
        let Ok(selection_component) = selections.get(root) else {
            continue;
        };
        let selection = &selection_component.0;
        let mut confirmations = Vec::new();
        if let Some((account, _, _)) = accounts.iter().find(|(_, id, owner)| {
            owner.is_some_and(|o| o.parent() == root) && id.0.parse::<Uuid>().is_ok()
        }) {
            confirmations.push((account, commit.receipt.clone()));
            for (entity, id, directory, owner, revision) in &profiles {
                if owner.0 != account {
                    continue;
                }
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

fn apply(
    pending: Populated<(Entity, &Committed), (With<Sent>, Without<Initializing>)>,
    active: Query<
        (
            &ChildOf,
            &Id,
            &Target,
            Option<&Name>,
            Has<Creation>,
            Has<Initializing>,
            Option<&Binding>,
            Option<&SyncEnabled>,
        ),
        With<Sent>,
    >,
    accounts: Query<(Entity, &Id, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    profiles: Query<
        (Entity, &Id, &Owner, &Revision),
        (With<Profile>, Without<Root>, Without<Proposal>),
    >,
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
        let account = accounts
            .iter()
            .find(|(_, id, owner)| {
                owner.is_some_and(|o| o.parent() == root) && id.0.parse::<Uuid>().is_ok()
            })
            .map(|(entity, _, _)| entity);
        let target = if let Some(binding) = binding {
            let Some(account) = account else {
                continue;
            };
            commands
                .entity(account)
                .insert((binding.clone(), Revision(commit.receipt.revision)));
            if !crate::BindingState::from(binding).linked {
                for (profile, id, owner, revision) in &profiles {
                    if owner.0 != account {
                        continue;
                    }
                    let Ok(profile_id) = id.0.parse() else {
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
            let Some(account) = account else {
                continue;
            };
            let target_id = commit.receipt.entity_id.to_string();
            let Some((entity, _, _, _)) = profiles
                .iter()
                .find(|(_, id, owner, _)| owner.0 == account && id.0 == target_id)
            else {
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
    pending: Populated<(Entity, &ChildOf, &AwaitReload), With<Operation>>,
    ready: Query<(), (With<Root>, With<Ready>)>,
    accounts: Query<(Entity, &Id, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    profiles: Query<(&Id, &ProfileId, &Owner), (With<Profile>, Without<Root>, Without<Proposal>)>,
    mut commands: Commands,
) {
    for (operation, parent, commit) in &pending {
        let root = parent.parent();
        if !ready.contains(root) {
            continue;
        }
        let Some((account, account_id)) = accounts
            .iter()
            .find(|(_, _, owner)| owner.is_some_and(|o| o.parent() == root))
            .and_then(|(entity, id, _)| Some((entity, id.0.parse::<Uuid>().ok()?)))
        else {
            continue;
        };
        if account_id == commit.0.receipt.entity_id {
            commands
                .entity(operation)
                .insert(Accepted(commit.0.clone()))
                .remove::<AwaitReload>();
        } else if let Some((_, directory, _)) = profiles.iter().find(|(id, _, owner)| {
            owner.0 == account && id.0 == commit.0.receipt.entity_id.to_string()
        }) {
            commands
                .entity(operation)
                .insert((directory.clone(), Accepted(commit.0.clone())))
                .remove::<AwaitReload>();
        }
    }
}

fn reply(
    pending: Populated<
        (
            Entity,
            &ChildOf,
            &Accepted,
            Option<&ProfileId>,
            Has<Creation>,
            Has<Initializing>,
        ),
        Without<Confirmed>,
    >,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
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
