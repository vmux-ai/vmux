use std::time::{Duration, Instant};

use super::access::{
    AUTHORIZATION_POLL_POLICY, AuthorizationPollDeadline, Authorized, PairingExpiryDeadline,
};
use super::observe::{LiveAccountStatus, ServiceObservation};
use super::{
    DisableRequest, EnableRequest, ObservedAvailability, PairingVisibility, RemotePairingInfo,
    RemotePairingRegistration, RemoteState, RemoteUpdateSet,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::remote::{RemotePhase, RemoteRequest};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, Throttle};
use vmux_ecs::{JobWake, Order, UiEvent};
use vmux_transport::service_contract::{
    PrepareRemotePairing, QueryRemotePairing, RemoteExposureSaved, RemotePairingPrepared,
    RemotePairingQueried, SetRemoteExposure,
};

pub(super) struct RegistrationPollDeadline;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum LifecyclePhase {
    Reconcile,
    Toggle,
    Pair,
}

pub(super) struct RemoteLifecyclePlugin;

impl Plugin for RemoteLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<RegistrationPollDeadline>::default())
            .add_observer(request)
            .configure_sets(
                Update,
                (
                    LifecyclePhase::Reconcile,
                    LifecyclePhase::Toggle,
                    LifecyclePhase::Pair,
                )
                    .chain()
                    .in_set(RemoteUpdateSet::Lifecycle),
            )
            .add_systems(
                Update,
                (reconcile, apply_exposure_saved)
                    .chain()
                    .in_set(LifecyclePhase::Reconcile),
            )
            .add_systems(
                Update,
                (begin_enable, disable)
                    .chain()
                    .in_set(LifecyclePhase::Toggle),
            )
            .add_systems(
                Update,
                (
                    apply_prepared_pairing,
                    poll_registration,
                    apply_queried_pairing,
                )
                    .chain()
                    .in_set(LifecyclePhase::Pair),
            );
    }
}

fn reconcile(
    mut states: Populated<(
        Entity,
        &mut RemoteState,
        &mut ObservedAvailability,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
        &LiveAccountStatus,
    )>,
    mut exposure: MessageWriter<SetRemoteExposure>,
    mut enable: MessageWriter<EnableRequest>,
    mut disable: MessageWriter<DisableRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut wrote = false;
    for (entity, mut state, mut observed, mut visibility, service, account) in &mut states {
        let signed_in = account.signed_in;
        let available = account.flag_enabled && signed_in;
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
        let observation_known = service.is_some_and(|obs| !obs.epoch.is_nil());
        if !available {
            visibility.0 = None;
            if !signed_in && state.enabled {
                state.enabled = false;
                exposure.write(SetRemoteExposure {
                    target: entity,
                    generation: state.operation_generation,
                    enabled: None,
                });
                wrote = true;
            }
            if !observation_known {
                state.phase = if !signed_in {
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
        if !observation_known {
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
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn request(
    trigger: On<UiEvent<RemoteRequest>>,
    If(state): If<
        Single<(
            Entity,
            &mut RemoteState,
            &mut PairingVisibility,
            Option<&ServiceObservation>,
            &LiveAccountStatus,
        )>,
    >,
    mut exposure: MessageWriter<SetRemoteExposure>,
    mut enable: MessageWriter<EnableRequest>,
    mut disable: MessageWriter<DisableRequest>,
    wake: Option<Res<JobWake>>,
) {
    let (entity, mut state, mut visibility, service, account) = state.into_inner();
    let enabled = trigger.event().payload.enabled;
    if enabled && !account.flag_enabled {
        state.error = "Live is unavailable for this installation".into();
        return;
    }
    if enabled && !account.signed_in {
        state.error = "Sign in to your Vmux account to enable Live".into();
        return;
    }
    if enabled == state.enabled
        && !matches!(state.phase, RemotePhase::Error | RemotePhase::Unentitled)
    {
        return;
    }
    state.enabled = enabled;
    if !service.is_some_and(|obs| !obs.epoch.is_nil()) {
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
    state.operation_generation = state.operation_generation.wrapping_add(1);
    exposure.write(SetRemoteExposure {
        target: entity,
        generation: state.operation_generation,
        enabled: Some(enabled),
    });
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
    if let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn apply_exposure_saved(
    mut results: PopulatedMessageReader<RemoteExposureSaved>,
    mut states: Query<(&mut RemoteState, Option<&ServiceObservation>)>,
    mut commands: Commands,
) {
    for saved in results.read() {
        let Ok((mut state, service)) = states.get_mut(saved.target) else {
            continue;
        };
        if saved.generation != state.operation_generation {
            continue;
        }
        match (saved.enabled, &saved.error) {
            (Some(true), Some(error)) => {
                state.operation_generation = state.operation_generation.wrapping_add(1);
                state.error = error.clone();
                state.phase = RemotePhase::Error;
                commands.entity(saved.target).remove::<(
                    RemotePairingInfo,
                    RemotePairingRegistration,
                    Deadline<RegistrationPollDeadline>,
                )>();
            }
            (Some(false), Some(error)) => {
                state.error = error.clone();
            }
            (None, Some(error)) => {
                if !service.is_some_and(|obs| !obs.epoch.is_nil()) {
                    state.phase = RemotePhase::Error;
                }
                state.error = format!("Remote is off, but its state could not be saved: {error}");
            }
            (None, None) => {
                if !service.is_some_and(|obs| !obs.epoch.is_nil()) {
                    state.phase = RemotePhase::Disabled;
                }
                state.error.clear();
            }
            (Some(_), None) => {}
        }
    }
}

fn begin_enable(
    mut requests: PopulatedMessageReader<EnableRequest>,
    states: Query<(&RemoteState, &LiveAccountStatus)>,
    mut prepare: MessageWriter<PrepareRemotePairing>,
    wake: Option<Res<JobWake>>,
) {
    let mut wrote = false;
    for request in requests.read() {
        let Ok((state, account)) = states.get(request.target) else {
            continue;
        };
        if !state.enabled
            || request.generation != state.operation_generation
            || !(account.flag_enabled && account.signed_in)
        {
            continue;
        }
        prepare.write(PrepareRemotePairing {
            target: request.target,
            generation: request.generation,
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn disable(
    mut requests: PopulatedMessageReader<DisableRequest>,
    mut states: Query<(
        &mut RemoteState,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
    )>,
    mut exposure: MessageWriter<SetRemoteExposure>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut wrote = false;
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
        if !service.is_some_and(|obs| !obs.epoch.is_nil()) {
            state.phase = RemotePhase::Disabled;
        }
        state.error.clear();
        exposure.write(SetRemoteExposure {
            target: request.target,
            generation: request.generation,
            enabled: None,
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn apply_prepared_pairing(
    mut results: PopulatedMessageReader<RemotePairingPrepared>,
    mut states: Query<(
        &mut RemoteState,
        Option<&ServiceObservation>,
        &LiveAccountStatus,
    )>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for prepared in results.read() {
        let Ok((mut state, service, account)) = states.get_mut(prepared.target) else {
            continue;
        };
        if prepared.generation != state.operation_generation
            || !state.enabled
            || !(account.flag_enabled && account.signed_in)
        {
            continue;
        }
        match &prepared.result {
            Ok(data) => {
                let now = clock
                    .as_deref()
                    .map_or_else(Instant::now, |clock| clock.now());
                commands
                    .entity(prepared.target)
                    .insert(RemotePairingRegistration {
                        relay_url: data.relay_url.clone(),
                        relay_token: String::new(),
                        pairing_token: data.pairing_token.clone(),
                        deadline: now + Duration::from_secs(20),
                        query_in_flight: false,
                    })
                    .remove::<RemotePairingInfo>();
                if let Some(wake) = wake.as_deref() {
                    wake.0.wake_by_ref();
                }
            }
            Err(error) => {
                commands.entity(prepared.target).remove::<(
                    RemotePairingInfo,
                    RemotePairingRegistration,
                    Deadline<RegistrationPollDeadline>,
                )>();
                if !service.is_some_and(|obs| !obs.epoch.is_nil()) {
                    state.phase = RemotePhase::Error;
                }
                state.error = error.clone();
            }
        }
    }
}

fn poll_registration(
    mut states: Populated<(
        Entity,
        &mut RemotePairingRegistration,
        Option<&Deadline<RegistrationPollDeadline>>,
    )>,
    clock: Option<Res<Clock>>,
    mut queries: MessageWriter<QueryRemotePairing>,
    wake: Option<Res<JobWake>>,
) {
    let mut wrote = false;
    for (entity, mut registration, poll_deadline) in &mut states {
        if registration.query_in_flight {
            continue;
        }
        if let Some(clock) = clock.as_deref()
            && poll_deadline.is_some_and(|deadline| clock.now() < deadline.at)
        {
            continue;
        }
        registration.query_in_flight = true;
        queries.write(QueryRemotePairing {
            target: entity,
            relay_url: Some(registration.relay_url.clone()),
            relay_token: registration.relay_token.clone(),
            pairing_token: registration.pairing_token.clone(),
        });
        wrote = true;
    }
    if wrote && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn apply_queried_pairing(
    mut results: PopulatedMessageReader<RemotePairingQueried>,
    devices: Query<(&Name, &ChildOf, &Order), With<Authorized>>,
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &mut RemotePairingRegistration,
        &mut PairingVisibility,
        Option<&ServiceObservation>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for queried in results.read() {
        let Ok((entity, mut state, mut registration, mut visibility, service)) =
            states.get_mut(queried.target)
        else {
            continue;
        };
        if registration.pairing_token != queried.pairing_token {
            continue;
        }
        registration.query_in_flight = false;
        match &queried.result {
            Ok(Some(pairing)) => {
                if !service.is_some_and(|obs| !obs.epoch.is_nil()) {
                    state.phase = RemotePhase::Enabled;
                }
                state.error.clear();
                if !devices.iter().any(|(_, owner, _)| owner.parent() == entity) {
                    visibility.0 = Some(now + PairingVisibility::DURATION);
                    if let Some(clock) = clock.as_deref() {
                        let mut poll =
                            Throttle::<AuthorizationPollDeadline>::from(AUTHORIZATION_POLL_POLICY);
                        poll.last_fired = Some(now);
                        poll.trailing_due = Some(clock.deadline(Duration::from_secs(1)));
                        commands.entity(entity).insert((
                            Deadline::<PairingExpiryDeadline>::from((
                                clock,
                                PairingVisibility::DURATION,
                            )),
                            poll,
                        ));
                    }
                }
                commands
                    .entity(entity)
                    .insert(RemotePairingInfo {
                        pairing_url: pairing.url.clone(),
                        pairing_deep_link: pairing.deep_link.clone(),
                        relay_token: registration.relay_token.clone(),
                        pairing_token: registration.pairing_token.clone(),
                    })
                    .remove::<(
                        RemotePairingRegistration,
                        Deadline<RegistrationPollDeadline>,
                    )>();
            }
            Ok(None) if now >= registration.deadline => {
                if !service.is_some_and(|obs| !obs.epoch.is_nil()) {
                    state.phase = RemotePhase::Error;
                }
                state.error = format!(
                    "{} has not allocated a port for this desktop yet",
                    registration.relay_url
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
                        .insert(Deadline::<RegistrationPollDeadline>::from((
                            clock,
                            Duration::from_millis(100),
                        )));
                }
            }
            Err(error) => {
                if !service.is_some_and(|obs| !obs.epoch.is_nil()) {
                    state.phase = RemotePhase::Error;
                }
                state.error = error.clone();
                commands.entity(entity).remove::<(
                    RemotePairingRegistration,
                    Deadline<RegistrationPollDeadline>,
                )>();
            }
        }
    }
}
