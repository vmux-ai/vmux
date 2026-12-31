use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_job::{AsyncTaskCompleted, AsyncTaskFailed, AsyncTaskPlugin, Lane, PendingAsyncTask};
use vmux_transport::service_contract::{
    PollRemoteAuthorizations, PrepareRemotePairing, PreparedRemotePairing, QueryRemotePairing,
    RelayCredentialSynced, RemoteAuthorizationsPolled, RemoteDeviceRevoked, RemoteExposureSaved,
    RemoteHostBootstrap, RemotePairingPrepared, RemotePairingQueried, RevokeRemoteDevice,
    SetRemoteExposure, SyncAccountRelayCredential,
};

use crate::remote::pairing::{PreparedPairing, Relay};
use crate::storage::authorization::{AuthorizedDevice, RevokeDeviceFn};
use crate::storage::credential::{
    CurrentAccountRelayCredentialCleared, CurrentAccountRelayCredentialWritten,
};
use crate::storage::file::{PersistedRemoteExposure, RemoteExposureUpdated};
use crate::storage::pairing::{RelayPairingFn, RelayStorage};
use crate::{RemoteAuthorizationStore, RemoteAuthorizationStoreIo};

pub(super) struct RemoteStoragePlugin;

impl Plugin for RemoteStoragePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(AsyncTaskPlugin::<
            PreparePairingInput,
            PreparedRemotePairing,
            String,
        >::new(|input, _cancel| {
            PreparedPairing::try_from((&input.authorizations, input.timeout))
                .map_err(|error| error.to_string())
                .map(|prepared| PreparedRemotePairing {
                    relay_url: prepared.relay.as_ref().to_string(),
                    pairing_token: prepared.pairing_token,
                })
        }))
        .add_message::<SyncAccountRelayCredential>()
        .add_message::<RelayCredentialSynced>()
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

#[derive(Clone)]
struct PreparePairingInput {
    authorizations: RemoteAuthorizationStore,
    timeout: Duration,
}

fn bootstrap(mut commands: Commands) {
    let authorizations = RemoteAuthorizationStore::default();
    let devices = Vec::<AuthorizedDevice>::try_from(&RemoteAuthorizationStoreIo(&authorizations))
        .unwrap_or_default();
    let persisted_enabled = PersistedRemoteExposure::from(()).0;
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
    mut results: MessageWriter<RelayCredentialSynced>,
    wake: Option<Res<JobWake>>,
) {
    let mut wrote = false;
    for request in requests.read() {
        let ok = match &request.credential {
            Some(credential) => match CurrentAccountRelayCredentialWritten::try_from((
                &credential.device_id,
                credential.assertion.as_str(),
            )) {
                Ok(_) => true,
                Err(error) => {
                    tracing::warn!(%error, "remote: failed to persist account relay assertion");
                    false
                }
            },
            None => {
                let _ = CurrentAccountRelayCredentialCleared::from(());
                true
            }
        };
        results.write(RelayCredentialSynced {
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
        let outcome = RemoteExposureUpdated::try_from(request.enabled).map(|_| ());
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
    mut commands: Commands,
) {
    for request in requests.read() {
        commands.spawn((
            Name::new("Prepare remote pairing"),
            PreparePairingTarget {
                target: request.target,
                generation: request.generation,
            },
            PendingAsyncTask {
                request: PreparePairingInput {
                    authorizations: RemoteAuthorizationStore::default(),
                    timeout: Duration::from_secs(5),
                },
                lane: Lane::Long,
            },
        ));
    }
}

fn finish_prepare_pairing(
    completed: Populated<
        (
            Entity,
            &PreparePairingTarget,
            Option<&AsyncTaskCompleted<PreparedRemotePairing>>,
            Option<&AsyncTaskFailed<String>>,
        ),
        Or<(
            Added<AsyncTaskCompleted<PreparedRemotePairing>>,
            Added<AsyncTaskFailed<String>>,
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
                .map(|failed| failed.error.to_string())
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
            Some(url) => Relay::from(url.clone()),
            None => RelayStorage::default().0,
        };
        let storage = RelayStorage(relay);
        let result = RelayPairingFn::from(&storage)(&request.relay_token, &request.pairing_token);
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
        let authorizations = RemoteAuthorizationStore::default();
        let io = RemoteAuthorizationStoreIo(&authorizations);
        let result =
            RevokeDeviceFn::from(&io)(&request.client_id).map_err(|error| error.to_string());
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
        let authorizations = RemoteAuthorizationStore::default();
        let io = RemoteAuthorizationStoreIo(&authorizations);
        let Ok(devices) = Vec::<AuthorizedDevice>::try_from(&io) else {
            continue;
        };
        let Ok(pairing_token) = String::try_from(&io) else {
            continue;
        };
        let updated_pairing = match (&request.relay_token, &request.current_pairing_token) {
            (Some(relay_token), Some(current)) if *current != pairing_token => {
                let storage = RelayStorage::default();
                RelayPairingFn::from(&storage)(relay_token, &pairing_token)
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
