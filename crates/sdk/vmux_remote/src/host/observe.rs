use super::{RemotePairingInfo, RemotePairingRegistration, RemoteState, RemoteUpdateSet};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_api::remote::{Live, RemotePhase};
use vmux_ecs::JobWake;
use vmux_ecs::time::Deadline;
use vmux_flag::flag::Decision;
use vmux_transport::service_contract::{
    AccountRelayAssertion, RelayCredentialSynced, SyncAccountRelayCredential,
};
use vmux_transport::{ServiceConnected, ServiceInbound, ServiceRequest};

pub(super) struct RemoteObservePlugin;

impl Plugin for RemoteObservePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            sync_live_account_status.in_set(RemoteUpdateSet::Observe),
        )
        .add_systems(
            Update,
            (
                subscribe,
                observe,
                apply_credential_sync,
                sync_account_credential,
            )
                .chain()
                .in_set(RemoteUpdateSet::Observe),
        );
    }
}

#[derive(Component, Clone, Debug, Default, Eq, PartialEq)]
pub struct AccountStatus {
    pub ready: bool,
    pub signed_in: bool,
    pub relay_assertion: Option<AccountRelayAssertion>,
}

#[derive(Component, Default)]
pub(super) struct LiveAccountStatus {
    pub(super) flag_enabled: bool,
    pub(super) signed_in: bool,
}

#[derive(Component, Default)]
struct PublishedAssertion {
    synced: Option<AccountRelayAssertion>,
    in_flight: bool,
}

fn sync_live_account_status(
    decision: Query<&Decision<bool>, With<Live>>,
    account: Query<&AccountStatus>,
    mut statuses: Query<&mut LiveAccountStatus>,
) {
    let flag_enabled = decision.single().is_ok_and(|decision| decision.value);
    let signed_in = account.single().is_ok_and(|status| status.signed_in);
    for mut status in &mut statuses {
        status.flag_enabled = flag_enabled;
        status.signed_in = signed_in;
    }
}

#[derive(Component, Default)]
pub(super) struct ServiceObservation {
    pub(super) epoch: uuid::Uuid,
    revision: u64,
}

fn apply_credential_sync(
    mut results: PopulatedMessageReader<RelayCredentialSynced>,
    mut runtimes: Query<&mut PublishedAssertion, With<RemoteState>>,
) {
    for result in results.read() {
        let Ok(mut published) = runtimes.get_mut(result.target) else {
            continue;
        };
        published.in_flight = false;
        if result.ok {
            published.synced = result.credential.clone();
        }
    }
}

fn sync_account_credential(
    account: Query<&AccountStatus>,
    mut runtimes: Populated<(Entity, Option<&mut PublishedAssertion>), With<RemoteState>>,
    mut requests: MessageWriter<SyncAccountRelayCredential>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let status = account.single().ok();
    let root_ready = status.is_some_and(|status| status.ready);
    let desired = status
        .filter(|status| status.signed_in)
        .and_then(|status| status.relay_assertion.clone());
    let mut wrote = false;
    for (entity, published) in &mut runtimes {
        let changed = match &published {
            Some(existing) if existing.in_flight => false,
            Some(existing) => existing.synced != desired,
            None => desired.is_some() || root_ready,
        };
        if !changed {
            continue;
        }
        requests.write(SyncAccountRelayCredential {
            target: entity,
            credential: desired.clone(),
        });
        wrote = true;
        if let Some(mut existing) = published {
            existing.in_flight = true;
        } else {
            commands.entity(entity).insert(PublishedAssertion {
                synced: None,
                in_flight: true,
            });
        }
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn subscribe(
    _connected: Populated<(), Added<ServiceConnected>>,
    runtimes: Query<Entity, With<RemoteState>>,
    mut requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for runtime in &runtimes {
        commands
            .entity(runtime)
            .insert(ServiceObservation::default());
    }
    requests.write(ServiceRequest(ClientMessage::SubscribeRemoteObservations));
}

fn observe(
    mut incoming: PopulatedMessageReader<ServiceInbound>,
    mut runtimes: Query<(Entity, &mut RemoteState, Option<&mut ServiceObservation>)>,
    mut commands: Commands,
) {
    let mut deferred_history: Option<(uuid::Uuid, u64)> = None;
    for incoming in incoming.read() {
        let ServiceMessage::RemoteObserved(observed) = &incoming.0 else {
            continue;
        };
        if observed.epoch.is_nil() {
            continue;
        }
        let Ok((entity, mut state, history)) = runtimes.single_mut() else {
            continue;
        };
        if let Some(mut history) = history {
            if !history.epoch.is_nil() && history.epoch != observed.epoch
                || !history.epoch.is_nil() && history.revision >= observed.revision
            {
                continue;
            }
            history.epoch = observed.epoch;
            history.revision = observed.revision;
        } else {
            if let Some((epoch, revision)) = deferred_history
                && (epoch != observed.epoch || revision >= observed.revision)
            {
                continue;
            }
            deferred_history = Some((observed.epoch, observed.revision));
            commands.entity(entity).insert(ServiceObservation {
                epoch: observed.epoch,
                revision: observed.revision,
            });
        }
        state.phase = observed.phase;
        if observed.phase == RemotePhase::Unentitled {
            state.error.clear();
            commands.entity(entity).remove::<(
                RemotePairingRegistration,
                RemotePairingInfo,
                Deadline<super::lifecycle::RegistrationPollDeadline>,
            )>();
        }
    }
}
