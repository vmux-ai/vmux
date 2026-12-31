use std::collections::HashSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use uuid::Uuid;
use vmux_contract::ProfileId;
use vmux_ecs::record::CaptureSpec;
use vmux_ecs::{Operation, Order, Ready, Revision, Selected, Uuid as Id};
use vmux_profile::Profile as Directory;

use super::{
    Accepted, AwaitReload, Creation, ExpectedBinding, MutationCompleted, Prepared, Proposal,
    Target, Writing,
};
use crate::account::Set;
use crate::catalog::{Error, Root};
use crate::profile::{
    Account, Binding, Failure, FailureKind, Owner, Profile, ProfileBundle, SyncEnabled,
};
#[cfg(feature = "profile-sync")]
use crate::sync::{CheckpointChange, ExpectedScope};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StagePhase {
    Validate,
    Prepare,
}

pub(super) struct StagePlugin;

impl bevy_app::Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (StagePhase::Validate, StagePhase::Prepare)
                .chain()
                .in_set(Set::Prepare),
        )
        .add_systems(
            Update,
            (validate_scope, validate_name, select)
                .chain()
                .in_set(StagePhase::Validate),
        )
        .add_systems(
            Update,
            (prepare_binding, prepare)
                .chain()
                .in_set(StagePhase::Prepare),
        );
    }
}

#[derive(QueryData)]
struct PendingData {
    entity: Entity,
    parent: &'static ChildOf,
    id: &'static Id,
    name: Option<&'static Name>,
    order: &'static Order,
    target: Option<&'static Target>,
    creation: Has<Creation>,
    binding: Option<&'static Binding>,
    sync: Option<&'static SyncEnabled>,
    expected: Option<&'static ExpectedBinding>,
    #[cfg(feature = "profile-sync")]
    scope: Option<&'static ExpectedScope>,
    #[cfg(feature = "profile-sync")]
    checkpoint: Option<&'static CheckpointChange>,
    #[cfg(feature = "profile-sync")]
    outbound: Has<crate::sync_runtime::Outbound>,
    selected: Has<Selected<StagePlugin>>,
}

fn validate_scope(
    pending: Populated<
        PendingData,
        (
            With<Operation>,
            Without<Prepared>,
            Without<Accepted>,
            Without<AwaitReload>,
            Or<(With<Creation>, With<Target>, With<Binding>)>,
        ),
    >,
    #[cfg(feature = "profile-sync")] sessions: Query<&crate::sync_runtime::SyncSession, With<Root>>,
    #[cfg(feature = "profile-sync")] profiles: Query<
        (&Id, &Owner, &Revision),
        (With<Profile>, Without<Root>, Without<Proposal>),
    >,
    mut replies: MessageWriter<MutationCompleted>,
    mut commands: Commands,
) {
    for input in &pending {
        #[cfg(feature = "profile-sync")]
        {
            let Some(scope) = input.scope else {
                continue;
            };
            if input.outbound {
                continue;
            }
            let root = input.parent.parent();
            let session = sessions
                .get(root)
                .ok()
                .filter(|s| s.connection.is_some() && s.scope.as_ref() == Some(scope));
            let result = match session {
                None => Err(Failure::from(FailureKind::AccountMismatch)),
                Some(session) => {
                    let current_revision = input.target.and_then(|target| {
                        profiles
                            .iter()
                            .find(|(id, owner, _)| {
                                owner.0 == session.account && id.0 == target.0.to_string()
                            })
                            .map(|(_, _, rev)| rev.0)
                    });
                    if !input.creation
                        && input.checkpoint.is_some_and(|change| {
                            current_revision != Some(change.through_local_revision)
                        })
                    {
                        Err(Failure::from(FailureKind::Conflict))
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(error) = result {
                replies.write(MutationCompleted::from((
                    root,
                    input.id,
                    error,
                    input.creation,
                )));
                commands.entity(input.entity).despawn();
            }
        }
        #[cfg(not(feature = "profile-sync"))]
        let _ = (&input, &mut replies, &mut commands);
    }
}

fn validate_name(
    pending: Populated<
        PendingData,
        (
            With<Operation>,
            Without<Prepared>,
            Without<Accepted>,
            Without<AwaitReload>,
            Or<(With<Creation>, With<Target>, With<Binding>)>,
        ),
    >,
    accounts: Query<(Entity, &Id, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    profiles: Query<
        (&Id, &Name, &Owner, Option<&SyncEnabled>),
        (With<Profile>, Without<Root>, Without<Proposal>),
    >,
    mut replies: MessageWriter<MutationCompleted>,
    mut commands: Commands,
) {
    for input in &pending {
        #[cfg(feature = "profile-sync")]
        if input.outbound {
            continue;
        }
        let root = input.parent.parent();
        let Some(target) = input.target else {
            continue;
        };
        let Some((account, _, _)) = accounts.iter().find(|(_, id, parent)| {
            parent.is_some_and(|p| p.parent() == root) && id.0.parse::<Uuid>().is_ok()
        }) else {
            continue;
        };
        let Some((_, current_name, _, consent)) = profiles
            .iter()
            .find(|(id, _, owner, _)| owner.0 == account && id.0 == target.0.to_string())
        else {
            continue;
        };
        let enabled = input
            .sync
            .map_or_else(|| consent.is_some_and(|value| value.0), |value| value.0);
        if !enabled {
            continue;
        }
        let name = input.name.unwrap_or(current_name).as_str();
        if name.len() > 256 {
            replies.write(MutationCompleted::from((
                root,
                input.id,
                Failure::from(FailureKind::InvalidName),
                false,
            )));
            commands.entity(input.entity).despawn();
        }
    }
}

fn select(
    pending: Populated<
        PendingData,
        (
            With<Operation>,
            Without<Prepared>,
            Without<Accepted>,
            Without<AwaitReload>,
            Or<(With<Creation>, With<Target>, With<Binding>)>,
        ),
    >,
    reserved: Query<&ChildOf, With<Selected<StagePlugin>>>,
    accounts: Query<
        (&Id, &Revision, Option<&Binding>, Option<&ChildOf>),
        (With<Account>, Without<Root>),
    >,
    available: Query<(), (With<Root>, With<Ready>, Without<Writing>, Without<Error>)>,
    mut replies: MessageWriter<MutationCompleted>,
    mut commands: Commands,
) {
    let mut ordered: Vec<_> = pending.iter().collect();
    ordered.sort_by_key(|input| input.order.0);
    let mut busy = HashSet::new();
    for parent in &reserved {
        busy.insert(parent.parent());
    }
    for input in ordered {
        #[cfg(feature = "profile-sync")]
        if input.outbound {
            continue;
        }
        let operation = input.entity;
        let root = input.parent.parent();
        let (binding, sync, expected) = (input.binding, input.sync, input.expected);
        if !available.contains(root) || !busy.insert(root) {
            continue;
        }
        let Some((_, account_revision, current_binding, _)) =
            accounts.iter().find(|(id, _, _, parent)| {
                parent.is_some_and(|p| p.parent() == root) && id.0.parse::<Uuid>().is_ok()
            })
        else {
            continue;
        };
        let id = input.id;
        if expected.is_some_and(|expected| expected.0 != account_revision.0)
            || binding.is_some_and(|binding| {
                crate::BindingState::from(binding).linked
                    && current_binding.is_some_and(|current| {
                        crate::BindingState::from(current).linked && current != binding
                    })
            })
        {
            replies.write(MutationCompleted::from((
                root,
                id,
                Failure::from(FailureKind::AccountMismatch),
                false,
            )));
            commands.entity(operation).despawn();
            continue;
        }
        if binding.is_none()
            && sync.is_some_and(|sync| sync.0)
            && !current_binding.is_some_and(|current| crate::BindingState::from(current).linked)
        {
            replies.write(MutationCompleted::from((
                root,
                id,
                Failure::from(FailureKind::NotLinked),
                false,
            )));
            commands.entity(operation).despawn();
            continue;
        }
        commands
            .entity(operation)
            .insert(Selected::<StagePlugin>::default());
    }
}

fn prepare_binding(
    pending: Populated<
        PendingData,
        (
            With<Operation>,
            Without<Prepared>,
            Without<Accepted>,
            Without<AwaitReload>,
            Or<(With<Creation>, With<Target>, With<Binding>)>,
            With<Selected<StagePlugin>>,
        ),
    >,
    accounts: Query<(Entity, &Id, &Revision, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    profiles: Query<(Entity, &Owner), (With<Profile>, Without<Root>, Without<Proposal>)>,
    available: Query<(), (With<Root>, With<Ready>, Without<Writing>, Without<Error>)>,
    mut replies: MessageWriter<MutationCompleted>,
    mut commands: Commands,
) {
    for input in &pending {
        if !input.selected || input.binding.is_none() {
            continue;
        }
        let root = input.parent.parent();
        let operation = input.entity;
        if !available.contains(root) {
            commands.entity(operation).remove::<Selected<StagePlugin>>();
            continue;
        }
        let Some((account, scope, current_rev)) = accounts
            .iter()
            .find(|(_, _, _, parent)| parent.is_some_and(|p| p.parent() == root))
            .and_then(|(entity, id, rev, _)| Some((entity, id.0.parse::<Uuid>().ok()?, rev.0)))
        else {
            continue;
        };
        let Some(revision) = current_rev
            .checked_add(1)
            .filter(|revision| *revision <= i64::MAX as u64)
        else {
            replies.write(MutationCompleted::from((
                root,
                input.id,
                Failure::from(FailureKind::NotReady),
                false,
            )));
            commands.entity(operation).despawn();
            continue;
        };
        let mut entities = vec![account];
        for (entity, owner) in &profiles {
            if owner.0 == account {
                entities.push(entity);
            }
        }
        commands.entity(root).insert(Writing);
        commands
            .entity(operation)
            .remove::<Selected<StagePlugin>>()
            .insert((
                Prepared,
                Target(scope),
                Revision(revision),
                CaptureSpec {
                    scope_id: scope,
                    entities,
                },
            ));
    }
}

fn prepare(
    pending: Populated<
        PendingData,
        (
            With<Operation>,
            Without<Prepared>,
            Without<Accepted>,
            Without<AwaitReload>,
            Or<(With<Creation>, With<Target>, With<Binding>)>,
            With<Selected<StagePlugin>>,
        ),
    >,
    accounts: Query<(Entity, &Id, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    profiles: Query<
        (Entity, &Id, &ProfileId, &Owner, &Revision),
        (With<Profile>, Without<Root>, Without<Proposal>),
    >,
    available: Query<(), (With<Root>, With<Ready>, Without<Writing>, Without<Error>)>,
    mut replies: MessageWriter<MutationCompleted>,
    mut commands: Commands,
) {
    let mut ordered: Vec<_> = pending.iter().collect();
    ordered.sort_by_key(|input| input.order.0);
    for input in ordered {
        #[cfg(feature = "profile-sync")]
        if input.outbound {
            continue;
        }
        let (operation, root) = (input.entity, input.parent.parent());
        if !input.selected || input.binding.is_some() {
            continue;
        }
        let Some((account, scope)) = available
            .contains(root)
            .then(|| {
                accounts
                    .iter()
                    .find(|(_, _, p)| p.is_some_and(|p| p.parent() == root))
                    .and_then(|(e, id, _)| Some((e, id.0.parse::<Uuid>().ok()?)))
            })
            .flatten()
        else {
            commands.entity(operation).remove::<Selected<StagePlugin>>();
            continue;
        };
        let resolved = if input.creation {
            match input.name {
                None => Err(Failure::from(FailureKind::NotReady)),
                Some(label) => {
                    let base = String::from(Directory::named(label.as_str()));
                    let mut dir = base.clone();
                    for suffix in 2usize.. {
                        if !profiles
                            .iter()
                            .any(|(_, _, d, o, _)| o.0 == account && d.0 == dir)
                        {
                            break;
                        }
                        dir = format!("{base}-{suffix}");
                    }
                    Ok((input.target.map_or_else(Uuid::new_v4, |t| t.0), dir, 1))
                }
            }
        } else if let Some((tid, dir, rev)) = input.target.and_then(|t| {
            profiles
                .iter()
                .find(|(_, id, _, o, _)| o.0 == account && id.0 == t.0.to_string())
                .map(|(_, _, dir, _, rev)| (t.0, dir, rev))
        }) {
            match rev.0.checked_add(1).filter(|r| *r <= i64::MAX as u64) {
                Some(next) => Ok((tid, dir.0.clone(), next)),
                None => Err(Failure::from(FailureKind::NotReady)),
            }
        } else {
            Err(Failure::from(FailureKind::UnknownProfile))
        };
        let (target_id, dir, rev) = match resolved {
            Ok(parts) => parts,
            Err(err) => {
                replies.write(MutationCompleted::from((
                    root,
                    input.id,
                    err,
                    input.creation,
                )));
                commands.entity(operation).despawn();
                continue;
            }
        };
        let mut entities = vec![account];
        entities.extend(profiles.iter().filter(|p| p.3.0 == account).map(|p| p.0));
        if input.creation
            && let Some(label) = input.name.map(Name::as_str)
        {
            let bundle = ProfileBundle::from((scope, target_id, dir.as_str(), label, account));
            let sync = SyncEnabled(input.sync.is_some_and(|s| s.0));
            entities.push(
                commands
                    .spawn((bundle, sync, Proposal, ChildOf(operation)))
                    .id(),
            );
        }
        commands.entity(root).insert(Writing);
        let spec = CaptureSpec {
            scope_id: scope,
            entities,
        };
        commands
            .entity(operation)
            .remove::<Selected<StagePlugin>>()
            .insert((
                Prepared,
                Target(target_id),
                ProfileId(dir),
                Revision(rev),
                spec,
            ));
    }
}
