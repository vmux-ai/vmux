use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use uuid::Uuid;
use vmux_api::team::{
    ProfileRow, TeamAccountCancelRequest, TeamAccountConnectRequest, TeamAccountDisconnectRequest,
    TeamAccountError, TeamAccountState, TeamProfileImportRequest, TeamProfileKeepLocalRequest,
    TeamProfileSyncRequest, TeamProfileUseRemoteRequest,
};
use vmux_ecs::account::{
    Account, Authorization, Binding, CancelConnectRequest, CloudAvailable, ConnectRequest,
    Connection, ConnectionError, DisconnectRequest, Disconnecting, Failure, FailureKind,
    MutationCompleted, Owner, Phase, Profile, Root, SyncEnabled, SyncRequest,
};
#[cfg(feature = "profile-sync")]
use vmux_ecs::account::{
    ImportRequest, KeepLocalRequest, ProfileSyncActivity, ProfileSyncAvailable, RemoteDeleted,
    RemoteProfile, RemoteProfileVisible, RemoteRevision, UseRemoteRequest,
};
use vmux_ecs::{
    Active, DomainSet, PipelinePlugin, ProfileId, Ready, Revision, UiEvent, UiIpcEventPlugin,
    Uuid as Id,
};

use crate::host::Team;

pub(crate) struct AccountLinkPlugin;

impl bevy_app::Plugin for AccountLinkPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            UiIpcEventPlugin::<(
                TeamAccountConnectRequest,
                TeamAccountDisconnectRequest,
                TeamAccountCancelRequest,
                TeamProfileSyncRequest,
                TeamProfileImportRequest,
                TeamProfileKeepLocalRequest,
                TeamProfileUseRemoteRequest,
            )>::default(),
        ))
        .add_observer(connect)
        .add_observer(disconnect)
        .add_observer(cancel)
        .add_observer(select)
        .add_systems(
            Update,
            complete
                .pipe(apply_sync_outcomes)
                .in_set(DomainSet::Reconcile)
                .run_if(on_message::<MutationCompleted>)
                .run_if(any_with_component::<PendingSync>),
        );
        #[cfg(feature = "profile-sync")]
        app.add_observer(import_profile)
            .add_observer(keep_local)
            .add_observer(use_remote);
    }
}

#[derive(Component)]
#[relationship(relationship_target = PendingProfileSyncs)]
struct PendingSync {
    operation_id: Uuid,
    #[relationship]
    profile: Entity,
}

#[derive(Component)]
#[relationship_target(relationship = PendingSync)]
struct PendingProfileSyncs(Vec<Entity>);

#[derive(SystemParam)]
pub(crate) struct Projection<'w, 's> {
    #[cfg(feature = "profile-sync")]
    remote: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static Id,
            &'static Name,
            &'static Revision,
            Has<vmux_ecs::record::Deleted>,
            Has<RemoteProfileVisible>,
        ),
        With<RemoteProfile>,
    >,
    #[cfg(feature = "profile-sync")]
    checkpoints: Query<
        'w,
        's,
        (
            &'static Revision,
            Option<&'static RemoteRevision>,
            Has<RemoteDeleted>,
            Option<&'static ProfileSyncActivity>,
        ),
    >,
    #[cfg(feature = "profile-sync")]
    sync_available: Query<'w, 's, (), With<ProfileSyncAvailable>>,

    roots: Query<
        'w,
        's,
        (
            Entity,
            Option<&'static ConnectionError>,
            Has<Disconnecting>,
            Option<&'static PendingSync>,
            Has<CloudAvailable>,
        ),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Id,
            &'static Revision,
            Option<&'static Binding>,
        ),
        With<Account>,
    >,
    profiles: Query<
        'w,
        's,
        (
            Entity,
            &'static Id,
            &'static ProfileId,
            &'static Owner,
            Option<&'static SyncEnabled>,
        ),
        With<Profile>,
    >,
    connections: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static Id,
            &'static Phase,
            Option<&'static Authorization>,
        ),
        With<Connection>,
    >,
}

impl Projection<'_, '_> {
    pub(crate) fn state(&self, active: Option<&ProfileRow>) -> Option<TeamAccountState> {
        let (root, error, disconnecting, pending_sync, available) = self.roots.single().ok()?;
        available.then_some(())?;
        let (account, _, id, revision, binding) = self
            .accounts
            .iter()
            .find(|(_, owner, _, _, _)| owner.parent() == root)?;
        let mut state = TeamAccountState {
            account_id: id.0.clone(),
            cloud_available: available,
            binding_revision: revision.0,
            server_account_id: binding.and_then(|binding| binding.account_id.clone()),
            pending: disconnecting,
            sync_pending: pending_sync.is_some(),
            error: error.map(|error| match error.0.kind() {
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
        for (owner, id, phase, authorization) in &self.connections {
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
        for (entity, id, directory, owner, enabled) in &self.profiles {
            if owner.0 == account && active.is_some_and(|active| active.id == directory.0) {
                state.profile_id = Some(id.0.clone());
                state.sync_enabled = enabled.is_some_and(|enabled| enabled.0);
                #[cfg(feature = "profile-sync")]
                if let Ok((local, remote, deleted, activity)) = self.checkpoints.get(entity) {
                    state.local_revision = local.0;
                    state.remote_revision = remote.map_or(0, |revision| revision.0);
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
                #[cfg(not(feature = "profile-sync"))]
                let _ = entity;
            }
        }
        #[cfg(feature = "profile-sync")]
        {
            state.transfer_available = self.sync_available.contains(root);
            for (parent, id, name, revision, deleted, visible) in &self.remote {
                let local = self
                    .profiles
                    .iter()
                    .any(|(_, l, _, o, _)| o.0 == account && l.0 == id.0);
                if parent.parent() == root && visible && !local {
                    state
                        .remote_profiles
                        .push(vmux_api::team::TeamRemoteProfile {
                            id: id.0.clone(),
                            name: name.as_str().into(),
                            revision: revision.0,
                            deleted,
                        });
                }
            }
            state.remote_profiles.sort_by(|l, r| l.name.cmp(&r.name));
        }
        Some(state)
    }

    fn root(&self, expected: &str) -> Option<(Entity, Uuid)> {
        let (root, _, disconnecting, pending, _) = self.roots.single().ok()?;
        if disconnecting || pending.is_some() {
            return None;
        }
        for (_, owner, id, _, _) in &self.accounts {
            if owner.parent() == root && id.0 == expected {
                return Some((root, id.0.parse().ok()?));
            }
        }
        None
    }
}

fn connect(
    input: On<UiEvent<TeamAccountConnectRequest>>,
    views: Query<(), With<Team>>,
    projection: Projection,
    mut requests: MessageWriter<ConnectRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    if let Some((root, account_id)) = projection.root(&input.event().payload.account_id) {
        requests.write(ConnectRequest { root, account_id });
    }
}

fn disconnect(
    input: On<UiEvent<TeamAccountDisconnectRequest>>,
    views: Query<(), With<Team>>,
    projection: Projection,
    mut requests: MessageWriter<DisconnectRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    if let Some((root, account_id)) = projection.root(&input.event().payload.account_id) {
        requests.write(DisconnectRequest { root, account_id });
    }
}

fn cancel(
    input: On<UiEvent<TeamAccountCancelRequest>>,
    views: Query<(), With<Team>>,
    projection: Projection,
    mut requests: MessageWriter<CancelConnectRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let payload = &input.event().payload;
    let Some((root, account_id)) = projection.root(&payload.account_id) else {
        return;
    };
    let Ok(connection_id) = Uuid::parse_str(&payload.connection_id) else {
        return;
    };
    requests.write(CancelConnectRequest {
        root,
        account_id,
        connection_id,
    });
}

fn select(
    input: On<UiEvent<TeamProfileSyncRequest>>,
    views: Query<(), With<Team>>,
    projection: Projection,
    mut requests: MessageWriter<SyncRequest>,
    mut commands: Commands,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let payload = &input.event().payload;
    let Some((root, account_id)) = projection.root(&payload.account_id) else {
        return;
    };
    let Some(account) = projection
        .accounts
        .iter()
        .find(|(_, owner, id, _, _)| owner.parent() == root && id.0 == payload.account_id)
        .map(|(entity, ..)| entity)
    else {
        return;
    };
    let Some(profile) = projection
        .profiles
        .iter()
        .find(|(_, id, _, owner, _)| owner.0 == account && id.0 == payload.profile_id)
        .map(|(entity, ..)| entity)
    else {
        return;
    };
    let Ok(profile_id) = Uuid::parse_str(&payload.profile_id) else {
        return;
    };
    let operation_id = Uuid::new_v4();
    commands
        .entity(root)
        .insert(PendingSync {
            operation_id,
            profile,
        })
        .remove::<ConnectionError>();
    requests.write(SyncRequest {
        root,
        operation_id,
        account_id,
        binding_revision: payload.binding_revision,
        profile_id,
        enabled: payload.enabled,
    });
}

#[cfg(feature = "profile-sync")]
fn import_profile(
    input: On<UiEvent<TeamProfileImportRequest>>,
    views: Query<(), With<Team>>,
    projection: Projection,
    mut requests: MessageWriter<ImportRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let payload = &input.event().payload;
    let Some((root, _)) = projection.root(&payload.account_id) else {
        return;
    };
    let Ok(profile_id) = payload.profile_id.parse() else {
        return;
    };
    requests.write(ImportRequest {
        root,
        profile_id,
        binding_revision: payload.binding_revision,
        remote_revision: payload.remote_revision,
    });
}

#[cfg(feature = "profile-sync")]
fn keep_local(
    input: On<UiEvent<TeamProfileKeepLocalRequest>>,
    views: Query<(), With<Team>>,
    projection: Projection,
    mut requests: MessageWriter<KeepLocalRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let payload = &input.event().payload;
    let Some((root, _)) = projection.root(&payload.account_id) else {
        return;
    };
    let Ok(profile_id) = payload.profile_id.parse() else {
        return;
    };
    let Ok(conflict_id) = payload.conflict_id.parse() else {
        return;
    };
    requests.write(KeepLocalRequest {
        root,
        profile_id,
        binding_revision: payload.binding_revision,
        remote_revision: payload.remote_revision,
        local_revision: payload.local_revision,
        conflict_id,
    });
}

#[cfg(feature = "profile-sync")]
fn use_remote(
    input: On<UiEvent<TeamProfileUseRemoteRequest>>,
    views: Query<(), With<Team>>,
    projection: Projection,
    mut requests: MessageWriter<UseRemoteRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let payload = &input.event().payload;
    let Some((root, _)) = projection.root(&payload.account_id) else {
        return;
    };
    let Ok(profile_id) = payload.profile_id.parse() else {
        return;
    };
    let Ok(conflict_id) = payload.conflict_id.parse() else {
        return;
    };
    requests.write(UseRemoteRequest {
        root,
        profile_id,
        binding_revision: payload.binding_revision,
        remote_revision: payload.remote_revision,
        local_revision: payload.local_revision,
        conflict_id,
    });
}

fn complete(
    mut results: MessageReader<MutationCompleted>,
    pending: Query<(Entity, &PendingSync), With<Root>>,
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
                Some(Failure::invalid_store())
            } else {
                result.result.as_ref().err().cloned()
            };
            outcomes.push((root, error));
        }
    }
    outcomes
}

fn apply_sync_outcomes(In(outcomes): In<Vec<(Entity, Option<Failure>)>>, mut commands: Commands) {
    for (root, error) in outcomes {
        let mut entity = commands.entity(root);
        entity.remove::<PendingSync>();
        if let Some(error) = error {
            entity.insert(ConnectionError(error));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_sync_links_to_profile_and_clears_on_profile_despawn() {
        let mut app = App::new();
        app.add_message::<ConnectRequest>()
            .add_message::<DisconnectRequest>()
            .add_message::<CancelConnectRequest>()
            .add_message::<SyncRequest>()
            .add_message::<MutationCompleted>()
            .add_plugins(AccountLinkPlugin);
        #[cfg(feature = "profile-sync")]
        app.add_message::<ImportRequest>()
            .add_message::<KeepLocalRequest>()
            .add_message::<UseRemoteRequest>();
        let root = app.world_mut().spawn((Root, Active, Ready)).id();
        let account_uuid = Uuid::new_v4();
        let account = app
            .world_mut()
            .spawn((
                Account,
                Id(account_uuid.to_string()),
                Revision(1),
                ChildOf(root),
            ))
            .id();
        let profile_uuid = Uuid::new_v4();
        let profile = app
            .world_mut()
            .spawn((
                Profile,
                Id(profile_uuid.to_string()),
                ProfileId("default".into()),
                Owner(account),
            ))
            .id();
        let view = app.world_mut().spawn(Team).id();
        app.update();

        app.world_mut().trigger(UiEvent {
            page: view,
            payload: TeamProfileSyncRequest {
                account_id: account_uuid.to_string(),
                binding_revision: 1,
                profile_id: profile_uuid.to_string(),
                enabled: true,
            },
        });
        app.update();

        let pending = app.world().get::<PendingSync>(root).unwrap();
        assert_eq!(pending.profile, profile);
        assert_eq!(
            app.world().get::<PendingProfileSyncs>(profile).unwrap().0,
            vec![root]
        );

        app.world_mut().despawn(profile);
        assert!(app.world().get::<PendingSync>(root).is_none());
    }
}
