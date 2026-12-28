use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use uuid::Uuid;
use vmux_contract::ProfileId;
use vmux_ecs::record::CaptureSpec;
use vmux_ecs::{Operation, Order, Ready, Revision, Selected, Uuid as Id};

use super::{
    Accepted, AwaitReload, Creation, ExpectedBinding, MutationCompleted, Prepared, Proposal,
    Target, Writing,
};
use crate::account::Set;
use crate::catalog::{Catalog, Error, Root};
use crate::profile::{Account, Binding, Failure, Profile, SyncEnabled};
#[cfg(feature = "profile-sync")]
use crate::sync::{CheckpointChange, ExpectedScope};

pub(super) struct StagePlugin;

impl bevy_app::Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                validate_scope,
                validate_name,
                select,
                prepare_binding,
                prepare,
            )
                .chain()
                .in_set(Set::Prepare),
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

type PendingFilter = (
    With<Operation>,
    Without<Prepared>,
    Without<Accepted>,
    Without<AwaitReload>,
    Or<(With<Creation>, With<Target>, With<Binding>)>,
);

type AvailableRootFilter = (With<Root>, With<Ready>, Without<Writing>, Without<Error>);

fn validate_scope(
    pending: Populated<PendingData, PendingFilter>,
    catalog: Catalog,
    #[cfg(feature = "profile-sync")] context: crate::sync_runtime::Context,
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
            let current_revision = input
                .target
                .and_then(|target| catalog.profile(root, target.0))
                .and_then(|entity| catalog.profiles.get(entity).ok())
                .map(|value| value.5.0);
            let result = if !context.accepts_scope(root, scope) {
                Err(Failure::account_mismatch())
            } else if !input.creation
                && input
                    .checkpoint
                    .is_some_and(|change| current_revision != Some(change.through_local_revision))
            {
                Err(Failure::conflict())
            } else {
                Ok(())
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
        let _ = (&input, &catalog, &mut replies, &mut commands);
    }
}

fn validate_name(
    pending: Populated<PendingData, PendingFilter>,
    catalog: Catalog,
    consent: Query<&SyncEnabled, With<Profile>>,
    mut replies: MessageWriter<MutationCompleted>,
    mut commands: Commands,
) {
    for input in &pending {
        #[cfg(feature = "profile-sync")]
        if input.outbound {
            continue;
        }
        let root = input.parent.parent();
        let Some(profile) = input
            .target
            .and_then(|target| catalog.profile(root, target.0))
        else {
            continue;
        };
        let enabled = input.sync.map_or_else(
            || consent.get(profile).is_ok_and(|value| value.0),
            |value| value.0,
        );
        if !enabled {
            continue;
        }
        let Ok((_, _, _, current_name, _, _, _)) = catalog.profiles.get(profile) else {
            continue;
        };
        let name = input.name.unwrap_or(current_name).as_str();
        if name.len() > 256 {
            replies.write(MutationCompleted::from((
                root,
                input.id,
                Failure::invalid_name(),
                false,
            )));
            commands.entity(input.entity).despawn();
        }
    }
}

fn select(
    pending: Populated<PendingData, PendingFilter>,
    reserved: Query<&ChildOf, With<Selected<StagePlugin>>>,
    catalog: Catalog,
    available: Query<(), AvailableRootFilter>,
    mut replies: MessageWriter<MutationCompleted>,
    account_state: Query<(&Revision, Option<&Binding>), With<Account>>,
    mut commands: Commands,
) {
    let mut ordered: Vec<_> = pending.iter().collect();
    ordered.sort_by_key(|input| input.order.0);
    let mut busy = std::collections::HashSet::new();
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
        let Some((account, _)) = catalog.account(root) else {
            continue;
        };
        let Ok((account_revision, current_binding)) = account_state.get(account) else {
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
                Failure::account_mismatch(),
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
                Failure::not_linked(),
                false,
            )));
            commands.entity(operation).despawn();
            continue;
        }
        commands
            .entity(operation)
            .insert(Selected::<StagePlugin>::new());
    }
}

fn prepare_binding(
    pending: Populated<PendingData, (PendingFilter, With<Selected<StagePlugin>>)>,
    catalog: Catalog,
    available: Query<(), AvailableRootFilter>,
    revisions: Query<&Revision, With<Account>>,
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
        let Some((account, scope)) = catalog.account(root) else {
            continue;
        };
        let Some(revision) = revisions
            .get(account)
            .ok()
            .and_then(|revision| revision.0.checked_add(1))
            .filter(|revision| *revision <= i64::MAX as u64)
        else {
            replies.write(MutationCompleted::from((
                root,
                input.id,
                Failure::not_ready(),
                false,
            )));
            commands.entity(operation).despawn();
            continue;
        };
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
                    entities: catalog.entities(root),
                },
            ));
    }
}

fn prepare(
    pending: Populated<PendingData, (PendingFilter, With<Selected<StagePlugin>>)>,
    catalog: Catalog,
    available: Query<(), AvailableRootFilter>,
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
        let operation = input.entity;
        let root = input.parent.parent();
        let (name, target) = (input.name, input.target);
        let (creation, binding) = (input.creation, input.binding);
        if !input.selected {
            continue;
        }
        if !available.contains(root) {
            commands.entity(operation).remove::<Selected<StagePlugin>>();
            continue;
        }
        let Some((account, scope)) = catalog.account(root) else {
            commands.entity(operation).remove::<Selected<StagePlugin>>();
            continue;
        };
        let id = input.id;
        if binding.is_some() {
            continue;
        }
        let resolved = if creation {
            name.ok_or_else(Failure::not_ready).map(|label| {
                (
                    target.map_or_else(Uuid::new_v4, |target| target.0),
                    catalog.available_directory(account, label.as_str()),
                    1,
                )
            })
        } else {
            target
                .map(|target| target.0)
                .and_then(|tid| catalog.profile(root, tid).map(|entity| (tid, entity)))
                .and_then(|(tid, entity)| catalog.profiles.get(entity).ok().map(|p| (tid, p)))
                .ok_or_else(Failure::unknown_profile)
                .and_then(|(tid, (_, _, dir, _, _, rev, _))| {
                    rev.0
                        .checked_add(1)
                        .filter(|r| *r <= i64::MAX as u64)
                        .ok_or_else(Failure::not_ready)
                        .map(|next| (tid, dir.0.clone(), next))
                })
        };
        let (target_id, directory, revision) = match resolved {
            Ok(parts) => parts,
            Err(failure) => {
                replies.write(MutationCompleted::from((root, id, failure, creation)));
                commands.entity(operation).despawn();
                continue;
            }
        };
        let mut entities = catalog.entities(root);
        if creation && let Some(label) = name.map(|name| name.as_str()) {
            let proposal = commands
                .spawn((
                    crate::profile::ProfileBundle::from((
                        scope,
                        target_id,
                        directory.as_str(),
                        label,
                        account,
                    )),
                    SyncEnabled(input.sync.is_some_and(|sync| sync.0)),
                    Proposal,
                    ChildOf(operation),
                ))
                .id();
            entities.push(proposal);
        }
        commands.entity(root).insert(Writing);
        commands
            .entity(operation)
            .remove::<Selected<StagePlugin>>()
            .insert((
                Prepared,
                Target(target_id),
                ProfileId(directory),
                Revision(revision),
                CaptureSpec {
                    scope_id: scope,
                    entities,
                },
            ));
    }
}
