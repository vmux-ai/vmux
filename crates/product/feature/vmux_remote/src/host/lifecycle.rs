use std::time::{Duration, Instant};

use super::access::{AuthorizationPollDeadline, Devices, PairingExpiryDeadline};
use super::observe::{AccountRelayAccess, ServiceObservation};
use super::{
    DisableRequest, EnableRequest, ObservedAvailability, PairingVisibility, RemotePairingInfo,
    RemotePairingRegistration, RemoteState, RemoteUpdateSet,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_api::remote::{Live, RemotePhase, RemoteRequest};
use vmux_ecs::time::{Clock, Deadline, DeadlineOps, DeadlinePlugin, TimePlugin};
use vmux_ecs::{JobWake, TaskPoll, UiEvent};
use vmux_feature::flag::Decision;
use vmux_service::pairing::PreparedPairing;
use vmux_service::{RemoteAuthorizationStore, RemoteExposureIo};

pub(super) struct RegistrationPollDeadline;

pub(super) struct RemoteLifecyclePlugin;

impl Plugin for RemoteLifecyclePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<RegistrationPollDeadline>::default())
            .add_observer(request)
            .add_systems(
                Update,
                (
                    reconcile,
                    begin_enable,
                    disable,
                    poll_enable,
                    poll_registration,
                )
                    .chain()
                    .in_set(RemoteUpdateSet::Lifecycle),
            );
    }
}

#[derive(Component)]
struct EnableOperation {
    target: Entity,
    generation: u64,
    task: Task<Result<RemotePairingRegistration, String>>,
}

fn reconcile(
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &mut ObservedAvailability,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
    )>,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
    mut enable: MessageWriter<EnableRequest>,
    mut disable: MessageWriter<DisableRequest>,
    mut commands: Commands,
) {
    let available = decision.single().is_ok_and(|decision| decision.value) && account.signed_in();
    for (entity, mut state, mut observed, mut visibility, service) in &mut states {
        if observed.0 == available {
            continue;
        }
        observed.0 = available;
        state.operation_generation = state.operation_generation.wrapping_add(1);
        commands.entity(entity).remove::<(
            RemotePairingInfo,
            RemotePairingRegistration,
            Deadline<RegistrationPollDeadline>,
        )>();
        if !available {
            visibility.0 = None;
            if !account.signed_in() && state.enabled {
                state.enabled = false;
                let _ = RemoteExposureIo::clear();
            }
            if !AccountRelayAccess::observation_known(service) {
                state.phase = if !account.signed_in() {
                    RemotePhase::Disabled
                } else {
                    RemotePhase::Stopping
                };
            }
            continue;
        }
        if !state.reconcile_on_startup && !state.enabled {
            continue;
        }
        state.reconcile_on_startup = false;
        if !AccountRelayAccess::observation_known(service) {
            state.phase = if state.enabled {
                RemotePhase::Starting
            } else {
                RemotePhase::Stopping
            };
        }
        if state.enabled {
            enable.write(EnableRequest {
                target: entity,
                generation: state.operation_generation,
            });
        } else {
            disable.write(DisableRequest {
                target: entity,
                generation: state.operation_generation,
            });
        }
    }
}

fn request(
    trigger: On<UiEvent<RemoteRequest>>,
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
    )>,
    mut enable: MessageWriter<EnableRequest>,
    mut disable: MessageWriter<DisableRequest>,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
) {
    let Ok((entity, mut state, mut visibility, service)) = states.single_mut() else {
        return;
    };
    let enabled = trigger.event().payload.enabled;
    if enabled && !decision.single().is_ok_and(|decision| decision.value) {
        state.error = "Live is unavailable for this installation".into();
        return;
    }
    if enabled && !account.signed_in() {
        state.error = "Sign in to your Vmux account to enable Live".into();
        return;
    }
    if enabled == state.enabled
        && !matches!(state.phase, RemotePhase::Error | RemotePhase::Unentitled)
    {
        return;
    }
    state.enabled = enabled;
    if !AccountRelayAccess::observation_known(service) {
        state.phase = if enabled {
            RemotePhase::Starting
        } else {
            RemotePhase::Stopping
        };
    }
    state.error.clear();
    if !enabled {
        visibility.0 = None;
    }
    if let Err(error) = RemoteExposureIo::set_enabled(enabled) {
        state.error = error.to_string();
        if enabled {
            state.phase = RemotePhase::Error;
            return;
        }
    }
    state.operation_generation = state.operation_generation.wrapping_add(1);
    if enabled {
        enable.write(EnableRequest {
            target: entity,
            generation: state.operation_generation,
        });
    } else {
        disable.write(DisableRequest {
            target: entity,
            generation: state.operation_generation,
        });
    }
}

fn begin_enable(
    mut requests: MessageReader<EnableRequest>,
    states: Query<(&RemoteState, &RemoteAuthorizationStore)>,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((state, authorizations)) = states.get(request.target) else {
            continue;
        };
        if !state.enabled
            || request.generation != state.operation_generation
            || !decision.single().is_ok_and(|decision| decision.value)
            || !account.signed_in()
        {
            continue;
        }
        let authorizations = authorizations.clone();
        let waker = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let task = IoTaskPool::get().spawn(async move {
            let result = PreparedPairing::prepare(&authorizations, Duration::from_secs(5))
                .map_err(|error| error.to_string())
                .map(|prepared| {
                    let now = Instant::now();
                    RemotePairingRegistration {
                        relay: prepared.relay,
                        relay_token: String::new(),
                        pairing_token: prepared.pairing_token,
                        deadline: now + Duration::from_secs(20),
                    }
                });
            if let Some(waker) = waker {
                waker.wake();
            }
            result
        });
        commands.spawn((
            Name::new("Enable remote"),
            EnableOperation {
                target: request.target,
                generation: request.generation,
                task,
            },
        ));
    }
}

fn disable(
    mut requests: MessageReader<DisableRequest>,
    mut states: Query<(
        &mut RemoteState,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
    )>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((mut state, mut visibility, service)) = states.get_mut(request.target) else {
            continue;
        };
        if state.enabled || request.generation != state.operation_generation {
            continue;
        }
        commands.entity(request.target).remove::<(
            RemotePairingInfo,
            RemotePairingRegistration,
            Deadline<RegistrationPollDeadline>,
        )>();
        visibility.0 = None;
        if let Err(error) = RemoteExposureIo::clear() {
            if !AccountRelayAccess::observation_known(service) {
                state.phase = RemotePhase::Error;
            }
            state.error = format!("Remote is off, but its state could not be saved: {error}");
        } else {
            if !AccountRelayAccess::observation_known(service) {
                state.phase = RemotePhase::Disabled;
            }
            state.error.clear();
        }
    }
}

fn poll_enable(
    mut operations: Query<(Entity, &mut EnableOperation)>,
    mut states: Query<(&mut RemoteState, Option<&ServiceObservation>)>,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (operation_entity, mut operation) in &mut operations {
        let Some(result) = TaskPoll(wake.as_deref()).poll(&mut operation.task) else {
            continue;
        };
        commands.entity(operation_entity).despawn();
        let Ok((mut state, service)) = states.get_mut(operation.target) else {
            continue;
        };
        if operation.generation != state.operation_generation
            || !state.enabled
            || !decision.single().is_ok_and(|decision| decision.value)
            || !account.signed_in()
        {
            continue;
        }
        match result {
            Ok(mut registration) => {
                let now = clock
                    .as_deref()
                    .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
                registration.deadline = now + Duration::from_secs(20);
                commands
                    .entity(operation.target)
                    .insert(registration)
                    .remove::<RemotePairingInfo>();
                vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
            }
            Err(error) => {
                commands.entity(operation.target).remove::<(
                    RemotePairingInfo,
                    RemotePairingRegistration,
                    Deadline<RegistrationPollDeadline>,
                )>();
                if !AccountRelayAccess::observation_known(service) {
                    state.phase = RemotePhase::Error;
                }
                state.error = error;
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn poll_registration(
    devices: Devices,
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &RemotePairingRegistration,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
        Option<&Deadline<RegistrationPollDeadline>>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for (entity, mut state, registration, mut visibility, service, poll_deadline) in &mut states {
        if let Some(clock) = clock.as_deref()
            && poll_deadline.is_some_and(|deadline| !DeadlineOps(deadline).is_due(clock))
        {
            continue;
        }
        match registration
            .relay
            .pairing(&registration.relay_token, &registration.pairing_token)
        {
            Ok(Some(pairing)) => {
                if !AccountRelayAccess::observation_known(service) {
                    state.phase = RemotePhase::Enabled;
                }
                state.error.clear();
                if !devices.paired(entity) {
                    visibility.0 = Some(now + PairingVisibility::DURATION);
                    if let Some(clock) = clock.as_deref() {
                        commands.entity(entity).insert((
                            Deadline::<PairingExpiryDeadline>::after(
                                clock,
                                PairingVisibility::DURATION,
                            ),
                            Deadline::<AuthorizationPollDeadline>::after(
                                clock,
                                Duration::from_secs(1),
                            ),
                        ));
                    }
                }
                commands
                    .entity(entity)
                    .insert(RemotePairingInfo {
                        pairing_url: pairing.url,
                        pairing_deep_link: pairing.deep_link,
                        relay_token: registration.relay_token.clone(),
                        pairing_token: registration.pairing_token.clone(),
                    })
                    .remove::<(
                        RemotePairingRegistration,
                        Deadline<RegistrationPollDeadline>,
                    )>();
            }
            Ok(None) if now >= registration.deadline => {
                if !AccountRelayAccess::observation_known(service) {
                    state.phase = RemotePhase::Error;
                }
                state.error = format!(
                    "{} has not allocated a port for this desktop yet",
                    registration.relay.url()
                );
                commands.entity(entity).remove::<(
                    RemotePairingRegistration,
                    Deadline<RegistrationPollDeadline>,
                )>();
            }
            Ok(None) => {
                if let Some(clock) = clock.as_deref() {
                    commands
                        .entity(entity)
                        .insert(Deadline::<RegistrationPollDeadline>::after(
                            clock,
                            Duration::from_millis(100),
                        ));
                }
            }
            Err(error) => {
                if !AccountRelayAccess::observation_known(service) {
                    state.phase = RemotePhase::Error;
                }
                state.error = error;
                commands.entity(entity).remove::<(
                    RemotePairingRegistration,
                    Deadline<RegistrationPollDeadline>,
                )>();
            }
        }
    }
}
