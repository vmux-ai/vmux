use super::{RemotePairingInfo, RemotePairingRegistration, RemoteState, RemoteUpdateSet};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::remote::RemotePhase;
use vmux_ecs::service::{ServiceConnected, ServiceInbound, ServiceRequest};
use vmux_ecs::{Active, Ready};
use vmux_service::{AccountRelayCredentialIo, DeviceId};

pub(super) struct RemoteObservePlugin;

impl Plugin for RemoteObservePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (subscribe, observe, sync_account_credential)
                .chain()
                .in_set(RemoteUpdateSet::Observe),
        );
    }
}

#[derive(Component, Default)]
struct PublishedAssertion(Option<(uuid::Uuid, String)>);

type ActiveAccountRoots<'w, 's> = Query<
    'w,
    's,
    (Entity, Option<&'static vmux_account::RelayAssertion>),
    (With<vmux_account::Root>, With<Active>, With<Ready>),
>;

type AccountBindings<'w, 's> = Query<
    'w,
    's,
    (&'static ChildOf, Option<&'static vmux_account::Binding>),
    With<vmux_account::Account>,
>;

#[derive(SystemParam)]
pub(super) struct AccountRelayAccess<'w, 's> {
    roots: ActiveAccountRoots<'w, 's>,
    accounts: AccountBindings<'w, 's>,
}

impl AccountRelayAccess<'_, '_> {
    pub(super) fn signed_in(&self) -> bool {
        let Ok((root, _)) = self.roots.single() else {
            return false;
        };
        self.accounts.iter().any(|(owner, binding)| {
            owner.parent() == root
                && binding.is_some_and(|binding| {
                    let state = vmux_account::BindingState(binding);
                    state.is_linked() && state.is_valid()
                })
        })
    }

    fn assertion(&self) -> Option<&vmux_account::RelayAssertion> {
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

fn sync_account_credential(
    account: AccountRelayAccess,
    mut runtimes: Query<(Entity, Option<&mut PublishedAssertion>), With<RemoteState>>,
    mut commands: Commands,
) {
    let root_ready = account.roots.single().is_ok();
    let desired = account
        .assertion()
        .map(|assertion| (assertion.device_id, assertion.compact.clone()));
    for (entity, published) in &mut runtimes {
        let changed = match &published {
            Some(existing) => existing.0 != desired,
            None => desired.is_some() || root_ready,
        };
        if !changed {
            continue;
        }
        match &desired {
            Some((device_id, compact)) => {
                if let Err(error) = AccountRelayCredentialIo::write_current(
                    &DeviceId::new(device_id.to_string()),
                    compact,
                ) {
                    tracing::warn!(%error, "remote: failed to persist account relay assertion");
                    continue;
                }
            }
            None => {
                AccountRelayCredentialIo::clear_current();
            }
        }
        if let Some(mut existing) = published {
            existing.0 = desired.clone();
        } else {
            commands
                .entity(entity)
                .insert(PublishedAssertion(desired.clone()));
        }
    }
}

fn subscribe(
    connected: Query<(), Added<ServiceConnected>>,
    runtimes: Query<Entity, With<RemoteState>>,
    mut requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if connected.is_empty() {
        return;
    }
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
