use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::service::{
    PollRemoteAuthorizations, PrepareRemotePairing, PreparedRemotePairing, QueryRemotePairing,
    RemoteAuthorizationsPolled, RemoteDeviceRevoked, RemoteExposureSaved, RemoteHostBootstrap,
    RemotePairingPrepared, RemotePairingQueried, RevokeRemoteDevice, SetRemoteExposure,
    SyncAccountRelayCredential, SyncAccountRelayCredentialResult,
};
use vmux_ecs::{IoTask, IoTaskPlugin, JobWake, TaskError};

use crate::pairing::{PreparedPairing, Relay};
use crate::storage::pairing::RelayStorage;
use crate::{
    AccountRelayCredentialIo, RemoteAuthorizationStore, RemoteAuthorizationStoreIo,
    RemoteExposureIo,
};

pub(super) struct RemoteStoragePlugin;

impl Plugin for RemoteStoragePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(IoTaskPlugin::<PreparedPairingOutput>::default())
            .add_message::<SyncAccountRelayCredential>()
            .add_message::<SyncAccountRelayCredentialResult>()
            .add_message::<SetRemoteExposure>()
            .add_message::<RemoteExposureSaved>()
            .add_message::<PrepareRemotePairing>()
            .add_message::<RemotePairingPrepared>()
            .add_message::<QueryRemotePairing>()
            .add_message::<RemotePairingQueried>()
            .add_message::<RevokeRemoteDevice>()
            .add_message::<RemoteDeviceRevoked>()
            .add_message::<PollRemoteAuthorizations>()
            .add_message::<RemoteAuthorizationsPolled>()
            .add_systems(PreStartup, bootstrap)
            .add_systems(
                Update,
                (
                    sync_account_credential,
                    set_exposure,
                    begin_prepare_pairing,
                    finish_prepare_pairing,
                    query_pairing,
                    revoke_device,
                    poll_authorizations,
                ),
            );
    }
}

#[derive(Component)]
struct PreparePairingTarget {
    target: Entity,
    generation: u64,
}

#[derive(Component)]
struct PreparedPairingOutput(PreparedRemotePairing);

fn bootstrap(mut commands: Commands) {
    let authorizations = RemoteAuthorizationStore::current();
    let devices = RemoteAuthorizationStoreIo(&authorizations)
        .devices()
        .unwrap_or_default();
    let persisted_enabled = RemoteExposureIo::persisted();
    commands.spawn((
        Name::new("Remote host bootstrap"),
        RemoteHostBootstrap {
            persisted_enabled,
            devices,
        },
    ));
}

fn sync_account_credential(
    mut requests: PopulatedMessageReader<SyncAccountRelayCredential>,
    mut results: MessageWriter<SyncAccountRelayCredentialResult>,
    wake: Option<Res<JobWake>>,
) {
    let mut wrote = false;
    for request in requests.read() {
        let ok = match &request.credential {
            Some(credential) => match AccountRelayCredentialIo::write_current(
                &credential.device_id,
                &credential.assertion,
            ) {
                Ok(()) => true,
                Err(error) => {
                    tracing::warn!(%error, "remote: failed to persist account relay assertion");
                    false
                }
            },
            None => {
                AccountRelayCredentialIo::clear_current();
                true
            }
        };
        results.write(SyncAccountRelayCredentialResult {
            target: request.target,
            credential: request.credential.clone(),
            ok,
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn set_exposure(
    mut requests: PopulatedMessageReader<SetRemoteExposure>,
    mut results: MessageWriter<RemoteExposureSaved>,
    wake: Option<Res<JobWake>>,
) {
    let mut wrote = false;
    for request in requests.read() {
        let outcome = match request.enabled {
            Some(enabled) => RemoteExposureIo::set_enabled(enabled),
            None => RemoteExposureIo::clear(),
        };
        results.write(RemoteExposureSaved {
            target: request.target,
            generation: request.generation,
            enabled: request.enabled,
            error: outcome.err().map(|error| error.to_string()),
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn begin_prepare_pairing(
    mut requests: PopulatedMessageReader<PrepareRemotePairing>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let authorizations = RemoteAuthorizationStore::current();
        let waker = wake.as_deref().map(|wake| wake.0.clone());
        let task = IoTask::<PreparedPairingOutput>::spawn(async move {
            let result = PreparedPairing::prepare(&authorizations, Duration::from_secs(5))
                .map_err(|error| error.to_string())
                .map(|prepared| {
                    PreparedPairingOutput(PreparedRemotePairing {
                        relay_url: prepared.relay.url().to_string(),
                        pairing_token: prepared.pairing_token,
                    })
                });
            if let Some(waker) = waker {
                waker.wake();
            }
            result
        });
        commands.spawn((
            Name::new("Prepare remote pairing"),
            PreparePairingTarget {
                target: request.target,
                generation: request.generation,
            },
            task,
        ));
    }
}

fn finish_prepare_pairing(
    completed: Populated<
        (
            Entity,
            &PreparePairingTarget,
            Option<&PreparedPairingOutput>,
            Option<&TaskError<PreparedPairingOutput>>,
        ),
        Or<(
            Added<PreparedPairingOutput>,
            Added<TaskError<PreparedPairingOutput>>,
        )>,
    >,
    mut results: MessageWriter<RemotePairingPrepared>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut wrote = false;
    for (entity, target, output, error) in &completed {
        let result = if let Some(output) = output {
            Ok(output.0.clone())
        } else {
            Err(error
                .map(ToString::to_string)
                .unwrap_or_else(|| "remote pairing task failed".into()))
        };
        commands.entity(entity).despawn();
        results.write(RemotePairingPrepared {
            target: target.target,
            generation: target.generation,
            result,
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn query_pairing(
    mut requests: PopulatedMessageReader<QueryRemotePairing>,
    mut results: MessageWriter<RemotePairingQueried>,
    wake: Option<Res<JobWake>>,
) {
    let mut wrote = false;
    for request in requests.read() {
        let relay = match &request.relay_url {
            Some(url) => Relay::new(url),
            None => RelayStorage::configured(),
        };
        let result = RelayStorage(relay).pairing(&request.relay_token, &request.pairing_token);
        results.write(RemotePairingQueried {
            target: request.target,
            pairing_token: request.pairing_token.clone(),
            result,
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn revoke_device(
    mut requests: PopulatedMessageReader<RevokeRemoteDevice>,
    mut results: MessageWriter<RemoteDeviceRevoked>,
    wake: Option<Res<JobWake>>,
) {
    let mut wrote = false;
    for request in requests.read() {
        let authorizations = RemoteAuthorizationStore::current();
        let result = RemoteAuthorizationStoreIo(&authorizations)
            .revoke(&request.client_id)
            .map_err(|error| error.to_string());
        results.write(RemoteDeviceRevoked {
            target: request.target,
            client_id: request.client_id.clone(),
            result,
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn poll_authorizations(
    mut requests: PopulatedMessageReader<PollRemoteAuthorizations>,
    mut results: MessageWriter<RemoteAuthorizationsPolled>,
    wake: Option<Res<JobWake>>,
) {
    let mut wrote = false;
    for request in requests.read() {
        let authorizations = RemoteAuthorizationStore::current();
        let Ok(devices) = RemoteAuthorizationStoreIo(&authorizations).devices() else {
            continue;
        };
        let Ok(pairing_token) = RemoteAuthorizationStoreIo(&authorizations).pairing_token() else {
            continue;
        };
        let updated_pairing = match (&request.relay_token, &request.current_pairing_token) {
            (Some(relay_token), Some(current)) if *current != pairing_token => {
                RelayStorage(RelayStorage::configured())
                    .pairing(relay_token, &pairing_token)
                    .ok()
                    .flatten()
            }
            _ => None,
        };
        results.write(RemoteAuthorizationsPolled {
            target: request.target,
            devices,
            pairing_token,
            updated_pairing,
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}
