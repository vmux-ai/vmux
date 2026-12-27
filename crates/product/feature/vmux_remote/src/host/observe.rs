use super::{RemotePairingInfo, RemotePairingRegistration, RemoteState, RemoteUpdateSet};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::remote::{Live, RemotePhase};
use vmux_contract::service::{
    AccountRelayAssertion, RelayCredentialSynced, SyncAccountRelayCredential,
};
use vmux_ecs::{Active, JobWake, Ready};
use vmux_flag::flag::Decision;
use vmux_transport::{DeviceId, ServiceConnected, ServiceInbound, ServiceRequest};

pub(super) struct RemoteObservePlugin;

impl Plugin for RemoteObservePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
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

#[derive(Component, Default)]
struct PublishedAssertion {
    synced: Option<AccountRelayAssertion>,
    in_flight: bool,
}

#[derive(SystemParam)]
pub(super) struct LiveAccountAccess<'w, 's> {
    decision: Query<'w, 's, &'static Decision<bool>, With<Live>>,
    roots: Query<
        'w,
        's,
        Entity,
        (
            With<vmux_contract::account::Root>,
            With<Active>,
            With<Ready>,
        ),
    >,
    accounts: Query<
        'w,
        's,
        (
            &'static ChildOf,
            Option<&'static vmux_contract::account::Binding>,
        ),
        With<vmux_contract::account::Account>,
    >,
}

impl LiveAccountAccess<'_, '_> {
    pub(super) fn flag_enabled(&self) -> bool {
        self.decision.single().is_ok_and(|decision| decision.value)
    }

    pub(super) fn signed_in(&self) -> bool {
        let Ok(root) = self.roots.single() else {
            return false;
        };
        self.accounts.iter().any(|(owner, binding)| {
            owner.parent() == root
                && binding.is_some_and(|binding| {
                    let state = vmux_contract::account::BindingState::from(binding);
                    state.linked && state.valid
                })
        })
    }

    pub(super) fn available(&self) -> bool {
        self.flag_enabled() && self.signed_in()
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
    roots: Query<
        (Entity, Option<&vmux_contract::account::RelayAssertion>),
        (
            With<vmux_contract::account::Root>,
            With<Active>,
            With<Ready>,
        ),
    >,
    accounts: Query<
        (&ChildOf, Option<&vmux_contract::account::Binding>),
        With<vmux_contract::account::Account>,
    >,
    mut runtimes: Populated<(Entity, Option<&mut PublishedAssertion>), With<RemoteState>>,
    mut requests: MessageWriter<SyncAccountRelayCredential>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let root_entry = roots.single().ok();
    let root_ready = root_entry.is_some();
    let signed_in = root_entry.is_some_and(|(root, _)| {
        accounts.iter().any(|(owner, binding)| {
            owner.parent() == root
                && binding.is_some_and(|binding| {
                    let state = vmux_contract::account::BindingState::from(binding);
                    state.linked && state.valid
                })
        })
    });
    let desired = signed_in
        .then(|| root_entry.and_then(|(_, assertion)| assertion))
        .flatten()
        .map(|assertion| AccountRelayAssertion {
            device_id: DeviceId::new(assertion.device_id.to_string()),
            assertion: assertion.compact.clone(),
        });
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
    requests.write(ServiceRequest(
        vmux_api::protocol::ClientMessage::SubscribeRemoteObservations,
    ));
}

fn observe(
    mut incoming: PopulatedMessageReader<ServiceInbound>,
    mut runtimes: Query<(Entity, &mut RemoteState, Option<&mut ServiceObservation>)>,
    mut commands: Commands,
) {
    let mut deferred_history: Option<(uuid::Uuid, u64)> = None;
    for incoming in incoming.read() {
        let vmux_api::protocol::ServiceMessage::RemoteObserved(observed) = &incoming.0 else {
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
                vmux_ecs::time::Deadline<super::lifecycle::RegistrationPollDeadline>,
            )>();
        }
    }
}
