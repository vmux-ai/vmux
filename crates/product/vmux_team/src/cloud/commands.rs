use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_api::team::{
    TeamAccountCancelRequest, TeamAccountConnectRequest, TeamAccountDisconnectRequest,
    TeamProfileSyncRequest,
};
#[cfg(feature = "profile-sync")]
use vmux_api::team::{
    TeamProfileImportRequest, TeamProfileKeepLocalRequest, TeamProfileUseRemoteRequest,
};
use vmux_contract::account::{
    Account, CancelConnectRequest, ConnectRequest, ConnectionError, DisconnectRequest,
    Disconnecting, Owner, Profile, Root, SyncRequest,
};
#[cfg(feature = "profile-sync")]
use vmux_contract::account::{ImportRequest, KeepLocalRequest, UseRemoteRequest};
use vmux_ecs::{Active, Ready, UiEvent, Uuid as Id};

use super::PendingSync;
use crate::host::Team;

pub(super) struct CommandsPlugin;

impl Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(connect)
            .add_observer(disconnect)
            .add_observer(cancel)
            .add_observer(select);
        #[cfg(feature = "profile-sync")]
        app.add_observer(import_profile)
            .add_observer(keep_local)
            .add_observer(use_remote);
    }
}

fn connect(
    input: On<UiEvent<TeamAccountConnectRequest>>,
    views: Query<(), With<Team>>,
    roots: Query<
        (Entity, Has<Disconnecting>, Option<&PendingSync>),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(&ChildOf, &Id), With<Account>>,
    mut requests: MessageWriter<ConnectRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let Ok((root, disconnecting, pending)) = roots.single() else {
        return;
    };
    if disconnecting || pending.is_some() {
        return;
    }
    let expected = &input.event().payload.account_id;
    let Some(account_id) = accounts.iter().find_map(|(owner, id)| {
        (owner.parent() == root && &id.0 == expected)
            .then(|| id.0.parse().ok())
            .flatten()
    }) else {
        return;
    };
    requests.write(ConnectRequest { root, account_id });
}

fn disconnect(
    input: On<UiEvent<TeamAccountDisconnectRequest>>,
    views: Query<(), With<Team>>,
    roots: Query<
        (Entity, Has<Disconnecting>, Option<&PendingSync>),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(&ChildOf, &Id), With<Account>>,
    mut requests: MessageWriter<DisconnectRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let Ok((root, disconnecting, pending)) = roots.single() else {
        return;
    };
    if disconnecting || pending.is_some() {
        return;
    }
    let expected = &input.event().payload.account_id;
    let Some(account_id) = accounts.iter().find_map(|(owner, id)| {
        (owner.parent() == root && &id.0 == expected)
            .then(|| id.0.parse().ok())
            .flatten()
    }) else {
        return;
    };
    requests.write(DisconnectRequest { root, account_id });
}

fn cancel(
    input: On<UiEvent<TeamAccountCancelRequest>>,
    views: Query<(), With<Team>>,
    roots: Query<
        (Entity, Has<Disconnecting>, Option<&PendingSync>),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(&ChildOf, &Id), With<Account>>,
    mut requests: MessageWriter<CancelConnectRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let Ok((root, disconnecting, pending)) = roots.single() else {
        return;
    };
    if disconnecting || pending.is_some() {
        return;
    }
    let payload = &input.event().payload;
    let Some(account_id) = accounts.iter().find_map(|(owner, id)| {
        (owner.parent() == root && id.0 == payload.account_id)
            .then(|| id.0.parse().ok())
            .flatten()
    }) else {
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
    roots: Query<
        (Entity, Has<Disconnecting>, Option<&PendingSync>),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(Entity, &ChildOf, &Id), With<Account>>,
    profiles: Query<(Entity, &Id, &Owner), With<Profile>>,
    mut requests: MessageWriter<SyncRequest>,
    mut commands: Commands,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let Ok((root, disconnecting, pending)) = roots.single() else {
        return;
    };
    if disconnecting || pending.is_some() {
        return;
    }
    let payload = &input.event().payload;
    let Some((account, account_id)) = accounts.iter().find_map(|(entity, owner, id)| {
        (owner.parent() == root && id.0 == payload.account_id)
            .then(|| id.0.parse().ok().map(|uuid| (entity, uuid)))
            .flatten()
    }) else {
        return;
    };
    let Some(profile) = profiles
        .iter()
        .find(|(_, id, owner)| owner.0 == account && id.0 == payload.profile_id)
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
    roots: Query<
        (Entity, Has<Disconnecting>, Option<&PendingSync>),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(&ChildOf, &Id), With<Account>>,
    mut requests: MessageWriter<ImportRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let Ok((root, disconnecting, pending)) = roots.single() else {
        return;
    };
    if disconnecting || pending.is_some() {
        return;
    }
    let payload = &input.event().payload;
    let valid_account = accounts.iter().any(|(owner, id)| {
        owner.parent() == root && id.0 == payload.account_id && id.0.parse::<Uuid>().is_ok()
    });
    if !valid_account {
        return;
    }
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
    roots: Query<
        (Entity, Has<Disconnecting>, Option<&PendingSync>),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(&ChildOf, &Id), With<Account>>,
    mut requests: MessageWriter<KeepLocalRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let Ok((root, disconnecting, pending)) = roots.single() else {
        return;
    };
    if disconnecting || pending.is_some() {
        return;
    }
    let payload = &input.event().payload;
    let valid_account = accounts.iter().any(|(owner, id)| {
        owner.parent() == root && id.0 == payload.account_id && id.0.parse::<Uuid>().is_ok()
    });
    if !valid_account {
        return;
    }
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
    roots: Query<
        (Entity, Has<Disconnecting>, Option<&PendingSync>),
        (With<Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<(&ChildOf, &Id), With<Account>>,
    mut requests: MessageWriter<UseRemoteRequest>,
) {
    if !views.contains(input.event_target()) {
        return;
    }
    let Ok((root, disconnecting, pending)) = roots.single() else {
        return;
    };
    if disconnecting || pending.is_some() {
        return;
    }
    let payload = &input.event().payload;
    let valid_account = accounts.iter().any(|(owner, id)| {
        owner.parent() == root && id.0 == payload.account_id && id.0.parse::<Uuid>().is_ok()
    });
    if !valid_account {
        return;
    }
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
