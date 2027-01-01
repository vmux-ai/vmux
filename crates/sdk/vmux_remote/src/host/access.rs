use std::time::{Duration, Instant};

use super::observe::LiveAccountStatus;
use super::{PairingVisibility, RemotePairingInfo, RemoteState, RemoteUpdateSet};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::remote::{
    RemoteCopyEvent, RemoteDevice, RemotePairingDismissRequest, RemotePairingShowRequest,
    RemotePhase, RemoteProjectionSet, RemoteRevokeRequest, UiRemote,
};
use vmux_ecs::clipboard::Clipboard;
use vmux_ecs::time::{
    Clock, Deadline, DeadlinePlugin, Throttle, ThrottleDecision, ThrottlePolicy, TrailingThrottle,
};
use vmux_ecs::{CreatedAt, JobWake, Order, UiEvent};
use vmux_transport::DeviceId;
use vmux_transport::service_contract::{
    AuthorizedDevice, PollRemoteAuthorizations, RemoteAuthorizationsPolled, RemoteDeviceRevoked,
    RevokeRemoteDevice,
};

pub(super) const AUTHORIZATION_POLL_POLICY: ThrottlePolicy = ThrottlePolicy {
    interval: Duration::from_secs(1),
    leading: true,
    trailing: true,
};
const IDLE_POLL_POLICY: ThrottlePolicy = ThrottlePolicy {
    interval: Duration::from_secs(1),
    leading: true,
    trailing: false,
};

pub(super) struct PairingExpiryDeadline;

pub(super) struct AuthorizationPollDeadline;

pub(super) struct RemoteAccessPlugin;

impl Plugin for RemoteAccessPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<PairingExpiryDeadline>::default(),
            DeadlinePlugin::<AuthorizationPollDeadline>::default(),
        ))
        .add_observer(reconcile_devices)
        .add_observer(show_pairing)
        .add_observer(dismiss_pairing)
        .add_observer(copy)
        .add_observer(revoke)
        .add_systems(
            Update,
            (
                apply_revoked,
                poll_authorizations,
                apply_polled_authorizations,
                expire_pairing,
            )
                .chain()
                .in_set(RemoteUpdateSet::Access),
        )
        .add_systems(PostUpdate, project.in_set(RemoteProjectionSet));
    }
}

#[derive(Component)]
pub(super) struct Authorized;

#[derive(EntityEvent)]
pub(super) struct AuthorizedSnapshot {
    pub(super) entity: Entity,
    pub(super) devices: Vec<AuthorizedDevice>,
}

fn copy(
    _trigger: On<UiEvent<RemoteCopyEvent>>,
    If(state): If<Single<(&RemoteState, &RemotePairingInfo)>>,
) {
    let (state, pairing) = state.into_inner();
    if state.phase == RemotePhase::Enabled {
        Clipboard::write(pairing.pairing_url.clone());
    }
}

fn revoke(
    trigger: On<UiEvent<RemoteRevokeRequest>>,
    If(runtime): If<Single<Entity, With<RemoteState>>>,
    mut requests: MessageWriter<RevokeRemoteDevice>,
    wake: Option<Res<JobWake>>,
) {
    requests.write(RevokeRemoteDevice {
        target: *runtime,
        client_id: DeviceId::from(trigger.event().payload.client_id.as_str()),
    });
    if let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn apply_revoked(
    mut results: PopulatedMessageReader<RemoteDeviceRevoked>,
    mut states: Query<&mut RemoteState>,
    devices: Query<(Entity, &Name, &ChildOf), With<Authorized>>,
    mut commands: Commands,
) {
    for revoked in results.read() {
        let Ok(mut state) = states.get_mut(revoked.target) else {
            continue;
        };
        match &revoked.result {
            Ok(true) => {
                for (entity, device, owner) in &devices {
                    if owner.parent() == revoked.target
                        && device.as_str() == revoked.client_id.as_ref()
                    {
                        commands.entity(entity).despawn();
                    }
                }
                state.error.clear();
            }
            Ok(false) => {}
            Err(error) => {
                state.error = error.clone();
            }
        }
    }
}

fn reconcile_devices(
    trigger: On<AuthorizedSnapshot>,
    runtimes: Query<(), With<RemoteState>>,
    devices: Query<(Entity, &Name, &ChildOf), With<Authorized>>,
    mut commands: Commands,
) {
    let snapshot = trigger.event();
    if !runtimes.contains(snapshot.entity) {
        return;
    }
    for (entity, device, owner) in &devices {
        if owner.parent() != snapshot.entity {
            continue;
        }
        if !snapshot
            .devices
            .iter()
            .any(|incoming| incoming.id.as_ref() == device.as_str())
        {
            commands.entity(entity).despawn();
        }
    }
    for (index, incoming) in snapshot.devices.iter().enumerate() {
        if snapshot.devices[..index]
            .iter()
            .any(|device| device.id == incoming.id)
        {
            continue;
        }
        let mut existing = None;
        for (entity, device, owner) in &devices {
            if owner.parent() == snapshot.entity && device.as_str() == incoming.id.as_ref() {
                existing = Some(entity);
                break;
            }
        }
        let fields = (
            Order(index as u32),
            CreatedAt(incoming.authorized_at_unix.saturating_mul(1000)),
        );
        if let Some(entity) = existing {
            commands.entity(entity).insert(fields);
        } else {
            commands.spawn((
                Name::new(incoming.id.as_ref().to_string()),
                Authorized,
                ChildOf(snapshot.entity),
                fields,
            ));
        }
    }
}

fn show_pairing(
    _trigger: On<UiEvent<RemotePairingShowRequest>>,
    If(state): If<Single<(Entity, &RemoteState, &mut PairingVisibility), With<RemotePairingInfo>>>,
    clock: Option<Res<Clock>>,
    mut throttles: Query<&mut Throttle<AuthorizationPollDeadline>>,
    mut commands: Commands,
) {
    let (entity, state, mut visibility) = state.into_inner();
    if state.phase == RemotePhase::Enabled {
        let now = clock.as_deref().map_or_else(Instant::now, |c| c.now());
        visibility.0 = Some(now + PairingVisibility::DURATION);
        if let Some(clock) = clock.as_deref() {
            commands
                .entity(entity)
                .insert(Deadline::<PairingExpiryDeadline>::from((
                    clock,
                    PairingVisibility::DURATION,
                )));
            let _ = TrailingThrottle::from((
                &mut throttles,
                &mut commands,
                entity,
                AUTHORIZATION_POLL_POLICY,
                now,
            ));
        }
    }
}

fn dismiss_pairing(
    _trigger: On<UiEvent<RemotePairingDismissRequest>>,
    mut visibility: Single<(Entity, &mut PairingVisibility)>,
    mut commands: Commands,
) {
    visibility.1.0 = None;
    commands
        .entity(visibility.0)
        .remove::<Deadline<PairingExpiryDeadline>>();
}

fn poll_authorizations(
    If(state): If<
        Single<(
            Entity,
            &RemoteState,
            Option<&RemotePairingInfo>,
            &PairingVisibility,
        )>,
    >,
    clock: Option<Res<Clock>>,
    mut throttles: Query<&mut Throttle<AuthorizationPollDeadline>>,
    mut commands: Commands,
    mut polls: MessageWriter<PollRemoteAuthorizations>,
    wake: Option<Res<JobWake>>,
) {
    let (entity, state, pairing, visibility) = state.into_inner();
    let active_pairing = state.phase == RemotePhase::Enabled && visibility.0.is_some();
    let policy = if active_pairing {
        AUTHORIZATION_POLL_POLICY
    } else {
        IDLE_POLL_POLICY
    };
    let now = clock.as_deref().map_or_else(Instant::now, |c| c.now());
    if !ThrottleDecision::from((&mut throttles, &mut commands, entity, policy, now)).fire_now {
        return;
    }
    if active_pairing {
        let _ = TrailingThrottle::from((
            &mut throttles,
            &mut commands,
            entity,
            AUTHORIZATION_POLL_POLICY,
            now,
        ));
    }
    let (relay_token, current_pairing_token) = if state.phase == RemotePhase::Enabled {
        pairing.map_or((None, None), |pairing| {
            (
                Some(pairing.relay_token.clone()),
                Some(pairing.pairing_token.clone()),
            )
        })
    } else {
        (None, None)
    };
    polls.write(PollRemoteAuthorizations {
        target: entity,
        relay_token,
        current_pairing_token,
    });
    if let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn apply_polled_authorizations(
    mut results: PopulatedMessageReader<RemoteAuthorizationsPolled>,
    mut states: Query<(
        Entity,
        &RemoteState,
        Option<&RemotePairingInfo>,
        &mut PairingVisibility,
    )>,
    clock: Option<Res<Clock>>,
    mut throttles: Query<&mut Throttle<AuthorizationPollDeadline>>,
    mut commands: Commands,
    devices_before: Query<(&Name, &ChildOf, &Order), With<Authorized>>,
) {
    let now = clock.as_deref().map_or_else(Instant::now, |c| c.now());
    for polled in results.read() {
        let Ok((entity, state, pairing, mut visibility)) = states.get_mut(polled.target) else {
            continue;
        };
        let paired = !polled.devices.is_empty();
        let was_paired = devices_before
            .iter()
            .any(|(_, owner, _)| owner.parent() == entity);
        let became_paired = !was_paired && paired;
        commands.trigger(AuthorizedSnapshot {
            entity,
            devices: polled.devices.clone(),
        });
        if became_paired {
            visibility.0 = None;
            commands
                .entity(entity)
                .remove::<Deadline<PairingExpiryDeadline>>();
        }
        let Some(pairing) = pairing else {
            continue;
        };
        let Some(updated) = &polled.updated_pairing else {
            continue;
        };
        if state.phase != RemotePhase::Enabled || pairing.pairing_token == polled.pairing_token {
            continue;
        }
        commands.entity(entity).insert(RemotePairingInfo {
            pairing_url: updated.url.clone(),
            pairing_deep_link: updated.deep_link.clone(),
            relay_token: pairing.relay_token.clone(),
            pairing_token: polled.pairing_token.clone(),
        });
        if !paired {
            visibility.0 = Some(now + PairingVisibility::DURATION);
            if let Some(clock) = clock.as_deref() {
                commands
                    .entity(entity)
                    .insert(Deadline::<PairingExpiryDeadline>::from((
                        clock,
                        PairingVisibility::DURATION,
                    )));
                let _ = TrailingThrottle::from((
                    &mut throttles,
                    &mut commands,
                    entity,
                    AUTHORIZATION_POLL_POLICY,
                    now,
                ));
            }
        }
    }
}

fn expire_pairing(
    mut visibility: Single<(
        Entity,
        &mut PairingVisibility,
        Has<Deadline<PairingExpiryDeadline>>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let Some(deadline) = visibility.1.0 else {
        return;
    };
    if deadline <= now {
        visibility.1.0 = None;
        commands
            .entity(visibility.0)
            .remove::<Deadline<PairingExpiryDeadline>>();
    } else if !visibility.2
        && let Some(clock) = clock.as_deref()
    {
        commands
            .entity(visibility.0)
            .insert(Deadline::<PairingExpiryDeadline>::from((
                clock,
                deadline.saturating_duration_since(now),
            )));
    }
}

fn project(
    mut commands: Commands,
    states: Populated<(
        Entity,
        &RemoteState,
        Option<&RemotePairingInfo>,
        &PairingVisibility,
        Option<&UiRemote>,
        &LiveAccountStatus,
    )>,
    devices: Query<(&Name, &ChildOf, &Order), With<Authorized>>,
    clock: Option<Res<Clock>>,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, state, pairing, visibility, previous, account) in &states {
        let signed_in = account.signed_in;
        let available = account.flag_enabled && signed_in;
        let (pairing_url, pairing_deep_link) = pairing
            .map(|p| (p.pairing_url.clone(), p.pairing_deep_link.clone()))
            .unwrap_or_default();
        let mut ordered = Vec::new();
        for (device, owner, order) in &devices {
            if owner.parent() == entity {
                ordered.push((order.0, device.as_str()));
            }
        }
        ordered.sort_by_key(|(order, _)| *order);
        let paired = !ordered.is_empty();
        let rows = ordered
            .into_iter()
            .map(|(_, id)| RemoteDevice { id: id.to_string() })
            .collect();
        let payload = UiRemote {
            available,
            requested: state.enabled,
            phase: state.phase,
            pairing_url,
            pairing_deep_link,
            paired,
            pairing_visible: visibility.0.is_some_and(|deadline| deadline > now),
            account_required: !signed_in,
            devices: rows,
            error: state.error.clone(),
        };
        if previous != Some(&payload) {
            commands.entity(entity).insert(payload);
        }
    }
}
