use super::{RemotePairingInfo, RemotePairingRegistration, RemoteState, RemoteUpdateSet};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::remote::RemotePhase;
use vmux_ecs::service::{
    AccountRelayAssertion, DeviceId, ServiceConnected, ServiceInbound, ServiceRequest,
    SyncAccountRelayCredential, SyncAccountRelayCredentialResult,
};
use vmux_ecs::{Active, JobWake, Ready};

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
pub(super) struct AccountRelayAccess<'w, 's> {
    roots: Query<
        'w,
        's,
        (Entity, Option<&'static vmux_ecs::account::RelayAssertion>),
        (With<vmux_ecs::account::Root>, With<Active>, With<Ready>),
    >,
    accounts: Query<
        'w,
        's,
        (
            &'static ChildOf,
            Option<&'static vmux_ecs::account::Binding>,
        ),
        With<vmux_ecs::account::Account>,
    >,
}

impl AccountRelayAccess<'_, '_> {
    pub(super) fn signed_in(&self) -> bool {
        let Ok((root, _)) = self.roots.single() else {
            return false;
        };
        self.accounts.iter().any(|(owner, binding)| {
            owner.parent() == root
                && binding.is_some_and(|binding| {
                    let state = vmux_ecs::account::BindingState::from(binding);
                    state.linked && state.valid
                })
        })
    }

    fn assertion(&self) -> Option<&vmux_ecs::account::RelayAssertion> {
        if !self.signed_in() {
            return None;
        }
        let (_, assertion) = self.roots.single().ok()?;
        assertion
    }

    pub(super) fn observation_known(observation: Option<&ServiceObservation>) -> bool {
        observation.is_some_and(|observation| !observation.epoch.is_nil())
    }
}

#[derive(Component, Default)]
pub(super) struct ServiceObservation {
    epoch: uuid::Uuid,
    revision: u64,
}

fn apply_credential_sync(
    mut results: MessageReader<SyncAccountRelayCredentialResult>,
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
    account: AccountRelayAccess,
    mut runtimes: Query<(Entity, Option<&mut PublishedAssertion>), With<RemoteState>>,
    mut requests: MessageWriter<SyncAccountRelayCredential>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let root_ready = account.roots.single().is_ok();
    let desired = account.assertion().map(|assertion| AccountRelayAssertion {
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
    mut incoming: MessageReader<ServiceInbound>,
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
