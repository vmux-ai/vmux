use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use uuid::Uuid;
#[cfg(feature = "profile-sync")]
use vmux_api::team::TeamRemoteProfile;
use vmux_api::team::{TeamAccountError, TeamAccountState};
use vmux_contract::account::{
    Account, Authorization, Binding, CloudAvailable, Connection, ConnectionError, Disconnecting,
    Failure, FailureKind, MutationCompleted, Owner, Phase, Profile, Root, SyncEnabled,
};
#[cfg(feature = "profile-sync")]
use vmux_contract::account::{
    ProfileSyncActivity, ProfileSyncAvailable, RemoteDeleted, RemoteProfile, RemoteProfileVisible,
    RemoteRevision,
};
use vmux_contract::{ProfileId, ProfileLabel};
#[cfg(feature = "profile-sync")]
use vmux_ecs::record::Deleted;
use vmux_ecs::{Active, DomainSet, Ready, Revision, Uuid as Id};

use super::{AccountProjectionSet, PendingSync, ProjectedAccountState};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            complete.pipe(apply_outcomes).in_set(DomainSet::Reconcile),
        );
        #[cfg(feature = "profile-sync")]
        app.add_systems(
            Update,
            (account, profile_sync).chain().in_set(AccountProjectionSet),
        );
        #[cfg(not(feature = "profile-sync"))]
        app.add_systems(Update, account.in_set(AccountProjectionSet));
    }
}

fn complete(
    mut results: PopulatedMessageReader<MutationCompleted>,
    pending: Populated<(Entity, &PendingSync), With<Root>>,
    profiles: Query<&Id, With<Profile>>,
) -> Vec<(Entity, Option<Failure>)> {
    let mut outcomes = Vec::new();
    for result in results.read() {
        for (root, pending) in &pending {
            if root != result.root || pending.operation_id != result.operation_id {
                continue;
            }
            let expected_profile_id = profiles
                .get(pending.profile)
                .ok()
                .and_then(|id| Uuid::parse_str(&id.0).ok());
            let error = if result
                .result
                .as_ref()
                .is_ok_and(|receipt| Some(receipt.entity_id) != expected_profile_id)
            {
                Some(Failure::from(FailureKind::InvalidStore))
            } else {
                result.result.as_ref().err().cloned()
            };
            outcomes.push((root, error));
        }
    }
    outcomes
}

fn apply_outcomes(In(outcomes): In<Vec<(Entity, Option<Failure>)>>, mut commands: Commands) {
    for (root, error) in outcomes {
        let mut entity = commands.entity(root);
        entity.remove::<PendingSync>();
        if let Some(error) = error {
            entity.insert(ConnectionError(error));
        }
    }
}

fn account(
    roots: Query<
        (
            Entity,
            Has<Active>,
            Has<Ready>,
            Option<&ConnectionError>,
            Has<Disconnecting>,
            Option<&PendingSync>,
            Has<CloudAvailable>,
            Option<&ProjectedAccountState>,
        ),
        With<Root>,
    >,
    accounts: Query<(Entity, &ChildOf, &Id, &Revision, Option<&Binding>), With<Account>>,
    profiles: Query<(Entity, &Id, &ProfileId, &Owner, Option<&SyncEnabled>), With<Profile>>,
    connections: Query<(&ChildOf, &Id, &Phase, Option<&Authorization>), With<Connection>>,
    profile_labels: Query<(&ProfileId, &Name), (With<ProfileLabel>, With<Active>)>,
    mut commands: Commands,
) {
    let active_id = profile_labels
        .iter()
        .min_by(|(l_id, l_name), (r_id, r_name)| {
            l_name
                .as_str()
                .to_lowercase()
                .cmp(&r_name.as_str().to_lowercase())
                .then_with(|| l_id.0.cmp(&r_id.0))
        })
        .map(|(id, _)| id.0.as_str());
    let mut ready_roots = Vec::new();
    for (entity, active, ready, error, disconnecting, pending_sync, available, existing) in &roots {
        if active && ready {
            ready_roots.push((
                entity,
                error,
                disconnecting,
                pending_sync,
                available,
                existing,
            ));
        } else if existing.is_some() {
            commands.entity(entity).remove::<ProjectedAccountState>();
        }
    }
    if ready_roots.len() != 1 {
        for (entity, .., existing) in ready_roots {
            if existing.is_some() {
                commands.entity(entity).remove::<ProjectedAccountState>();
            }
        }
        return;
    }
    let (root, error, disconnecting, pending_sync, available, existing) = ready_roots[0];
    let account = available.then(|| {
        accounts
            .iter()
            .find(|(_, owner, _, _, _)| owner.parent() == root)
    });
    let Some(Some((account, _, id, revision, binding))) = account else {
        if existing.is_some() {
            commands.entity(root).remove::<ProjectedAccountState>();
        }
        return;
    };
    let mut state = TeamAccountState {
        account_id: id.0.clone(),
        cloud_available: available,
        binding_revision: revision.0,
        server_account_id: binding.and_then(|binding| binding.account_id.clone()),
        pending: disconnecting,
        sync_pending: pending_sync.is_some(),
        error: error.map(|error| match error.0.kind {
            FailureKind::AccountMismatch => TeamAccountError::AccountMismatch,
            FailureKind::AccessDenied | FailureKind::NotAuthenticated => {
                TeamAccountError::AccessDenied
            }
            FailureKind::AuthorizationExpired => TeamAccountError::Expired,
            FailureKind::NotLinked => TeamAccountError::NotLinked,
            FailureKind::Storage | FailureKind::InvalidStore => TeamAccountError::SaveFailed,
            _ => TeamAccountError::Unavailable,
        }),
        ..TeamAccountState::default()
    };
    for (owner, id, phase, authorization) in &connections {
        if owner.parent() == root {
            state.connected = *phase == Phase::Connected;
            state.pending |= *phase != Phase::Connected;
            state.connection_id = Some(id.0.clone());
            state.can_cancel = *phase != Phase::Saving && *phase != Phase::Connected;
            if let Some(authorization) = authorization {
                state.user_code = Some(authorization.user_code.clone());
                state.verification_uri = Some(authorization.verification_uri.clone());
            }
        }
    }
    for (_, id, directory, owner, enabled) in &profiles {
        if owner.0 == account && active_id == Some(directory.0.as_str()) {
            state.profile_id = Some(id.0.clone());
            state.sync_enabled = enabled.is_some_and(|enabled| enabled.0);
        }
    }
    commands.entity(root).insert(ProjectedAccountState(state));
}

#[cfg(feature = "profile-sync")]
fn profile_sync(
    mut roots: Query<
        (
            Entity,
            &mut ProjectedAccountState,
            Has<ProfileSyncAvailable>,
        ),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(Entity, &ChildOf), With<Account>>,
    profiles: Query<
        (
            &Id,
            &ProfileId,
            &Owner,
            Option<&Revision>,
            Option<&RemoteRevision>,
            Has<RemoteDeleted>,
            Option<&ProfileSyncActivity>,
        ),
        With<Profile>,
    >,
    remote: Query<
        (
            &ChildOf,
            &Id,
            &Name,
            &Revision,
            Has<Deleted>,
            Has<RemoteProfileVisible>,
        ),
        With<RemoteProfile>,
    >,
    profile_labels: Query<(&ProfileId, &Name), (With<ProfileLabel>, With<Active>)>,
) {
    let Ok((root, mut projected, transfer_available)) = roots.single_mut() else {
        return;
    };
    let Some((account, _)) = accounts.iter().find(|(_, owner)| owner.parent() == root) else {
        return;
    };
    let active_id = profile_labels
        .iter()
        .min_by(|(l_id, l_name), (r_id, r_name)| {
            l_name
                .as_str()
                .to_lowercase()
                .cmp(&r_name.as_str().to_lowercase())
                .then_with(|| l_id.0.cmp(&r_id.0))
        })
        .map(|(id, _)| id.0.as_str());
    let state = &mut projected.0;
    state.transfer_available = transfer_available;
    for (_, directory, owner, local, remote_rev, deleted, activity) in &profiles {
        if owner.0 != account || active_id != Some(directory.0.as_str()) {
            continue;
        }
        if let Some(local) = local {
            state.local_revision = local.0;
            state.remote_revision = remote_rev.map_or(0, |revision| revision.0);
            state.remote_deleted = deleted;
            if let Some(activity) = activity {
                state.transfer_pending = activity.pending;
                state.transfer_active = activity.active;
                state.transfer_conflicted = activity.conflict.is_some();
                if let Some(conflict) = &activity.conflict {
                    state.conflict_id = Some(conflict.id.to_string());
                    state.remote_revision = conflict.remote_revision;
                    state.remote_deleted = conflict.remote_deleted;
                    state.remote_name = conflict.remote_name.clone();
                }
            }
        }
    }
    for (parent, id, name, revision, deleted, visible) in &remote {
        let local = profiles
            .iter()
            .any(|(l, _, o, ..)| o.0 == account && l.0 == id.0);
        if parent.parent() == root && visible && !local {
            state.remote_profiles.push(TeamRemoteProfile {
                id: id.0.clone(),
                name: name.as_str().into(),
                revision: revision.0,
                deleted,
            });
        }
    }
    state.remote_profiles.sort_by(|l, r| l.name.cmp(&r.name));
}
