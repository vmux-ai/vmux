use std::time::{Duration, Instant};

use super::observe::AccountRelayAccess;
use super::{PairingVisibility, RemotePairingInfo, RemoteState, RemoteUpdateSet};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::remote::{
    Live, RemoteCopyEvent, RemoteDevice, RemotePairingDismissRequest, RemotePairingShowRequest,
    RemotePhase, RemoteProjectionSet, RemoteRevokeRequest, UiRemote,
};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_ecs::{CreatedAt, Order, UiEvent};
use vmux_feature::flag::Decision;
use vmux_service::{DeviceId, RemoteAuthorizationStore, RemoteAuthorizationStoreIo};

pub(super) struct PairingExpiryDeadline;

pub(super) struct AuthorizationPollDeadline;

pub(super) struct RemoteAccessPlugin;

impl Plugin for RemoteAccessPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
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
            (poll_authorizations, expire_pairing)
                .chain()
                .in_set(RemoteUpdateSet::Access),
        )
        .add_systems(PostUpdate, project.in_set(RemoteProjectionSet));
    }
}

#[derive(Component)]
struct Authorized;

#[derive(EntityEvent)]
pub(super) struct AuthorizedSnapshot {
    pub(super) entity: Entity,
    pub(super) devices: Vec<vmux_service::AuthorizedDevice>,
}

#[derive(SystemParam)]
pub(super) struct Devices<'w, 's> {
    devices: Query<'w, 's, (&'static Name, &'static ChildOf, &'static Order), With<Authorized>>,
}

impl Devices<'_, '_> {
    pub(super) fn paired(&self, runtime: Entity) -> bool {
        self.devices
            .iter()
            .any(|(_, owner, _)| owner.parent() == runtime)
    }

    fn rows(&self, runtime: Entity) -> Vec<RemoteDevice> {
        let mut devices = Vec::new();
        for (device, owner, order) in &self.devices {
            if owner.parent() == runtime {
                devices.push((order.0, device.as_str()));
            }
        }
        devices.sort_by_key(|(order, _)| *order);
        let mut rows = Vec::with_capacity(devices.len());
        for (_, id) in devices {
            rows.push(RemoteDevice { id: id.to_string() });
        }
        rows
    }
}

fn copy(_trigger: On<UiEvent<RemoteCopyEvent>>, state: Query<(&RemoteState, &RemotePairingInfo)>) {
    let Ok((state, pairing)) = state.single() else {
        return;
    };
    if state.phase == RemotePhase::Enabled {
        vmux_ecs::clipboard::Clipboard::write(pairing.pairing_url.clone());
    }
}

fn revoke(
    trigger: On<UiEvent<RemoteRevokeRequest>>,
    mut states: Query<(Entity, &mut RemoteState, &RemoteAuthorizationStore)>,
    devices: Query<(Entity, &Name, &ChildOf), With<Authorized>>,
    mut commands: Commands,
) {
    let Ok((runtime, mut state, authorizations)) = states.single_mut() else {
        return;
    };
    let client_id = DeviceId::new(&trigger.event().payload.client_id);
    match RemoteAuthorizationStoreIo(authorizations).revoke(&client_id) {
        Ok(true) => {
            for (entity, device, owner) in &devices {
                if owner.parent() == runtime && device.as_str() == client_id.as_str() {
                    commands.entity(entity).despawn();
                }
            }
            state.error.clear();
        }
        Ok(false) => {}
        Err(error) => {
            state.error = error.to_string();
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
            .any(|incoming| incoming.id.as_str() == device.as_str())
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
            if owner.parent() == snapshot.entity && device.as_str() == incoming.id.as_str() {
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
                Name::new(incoming.id.as_str().to_string()),
                Authorized,
                ChildOf(snapshot.entity),
                fields,
            ));
        }
    }
}

fn show_pairing(
    _trigger: On<UiEvent<RemotePairingShowRequest>>,
    mut states: Query<(
        Entity,
        &RemoteState,
        Option<&RemotePairingInfo>,
        &mut PairingVisibility,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let Ok((entity, state, pairing, mut visibility)) = states.single_mut() else {
        return;
    };
    if state.phase == RemotePhase::Enabled && pairing.is_some() {
        let now = clock
            .as_deref()
            .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
        visibility.0 = Some(now + PairingVisibility::DURATION);
        if let Some(clock) = clock.as_deref() {
            commands.entity(entity).insert((
                Deadline::<PairingExpiryDeadline>::after(clock, PairingVisibility::DURATION),
                Deadline::<AuthorizationPollDeadline>::after(clock, Duration::from_secs(1)),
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

#[allow(clippy::type_complexity)]
fn poll_authorizations(
    mut states: Query<(
        Entity,
        &mut RemoteState,
        &RemoteAuthorizationStore,
        Option<&RemotePairingInfo>,
        &mut PairingVisibility,
        Has<Deadline<AuthorizationPollDeadline>>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
    devices_before: Devices,
) {
    let Ok((entity, mut state, authorizations, pairing, mut visibility, has_poll_deadline)) =
        states.single_mut()
    else {
        return;
    };
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    let elapsed = now.saturating_duration_since(state.authorization_checked_at);
    if elapsed < Duration::from_secs(1) {
        if state.phase == RemotePhase::Enabled
            && visibility.0.is_some()
            && !has_poll_deadline
            && let Some(clock) = clock.as_deref()
        {
            commands
                .entity(entity)
                .insert(Deadline::<AuthorizationPollDeadline>::after(
                    clock,
                    Duration::from_secs(1).saturating_sub(elapsed),
                ));
        }
        return;
    }
    state.authorization_checked_at = now;
    if state.phase == RemotePhase::Enabled
        && visibility.0.is_some()
        && let Some(clock) = clock.as_deref()
    {
        commands
            .entity(entity)
            .insert(Deadline::<AuthorizationPollDeadline>::after(
                clock,
                Duration::from_secs(1),
            ));
    }
    let Ok(devices) = RemoteAuthorizationStoreIo(authorizations).devices() else {
        return;
    };
    let paired = !devices.is_empty();
    let was_paired = devices_before.paired(entity);
    let Ok(pairing_token) = RemoteAuthorizationStoreIo(authorizations).pairing_token() else {
        return;
    };
    let became_paired = !was_paired && paired;
    commands.trigger(AuthorizedSnapshot { entity, devices });
    if became_paired {
        visibility.0 = None;
        commands
            .entity(entity)
            .remove::<Deadline<PairingExpiryDeadline>>();
    }
    let Some(pairing) = pairing else {
        return;
    };
    if state.phase != RemotePhase::Enabled || pairing.pairing_token == pairing_token {
        return;
    }
    let relay = vmux_service::pairing::Relay::configured();
    let Ok(Some(updated)) = relay.pairing(&pairing.relay_token, &pairing_token) else {
        return;
    };
    commands.entity(entity).insert(RemotePairingInfo {
        pairing_url: updated.url,
        pairing_deep_link: updated.deep_link,
        relay_token: pairing.relay_token.clone(),
        pairing_token,
    });
    if !paired {
        visibility.0 = Some(now + PairingVisibility::DURATION);
        if let Some(clock) = clock.as_deref() {
            commands.entity(entity).insert((
                Deadline::<PairingExpiryDeadline>::after(clock, PairingVisibility::DURATION),
                Deadline::<AuthorizationPollDeadline>::after(clock, Duration::from_secs(1)),
            ));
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
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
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
            .insert(Deadline::<PairingExpiryDeadline>::after(
                clock,
                deadline.saturating_duration_since(now),
            ));
    }
}

type HostSnapshots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static RemoteState,
        Option<&'static RemotePairingInfo>,
        &'static PairingVisibility,
        Option<&'static UiRemote>,
    ),
>;

fn project(
    mut commands: Commands,
    states: HostSnapshots,
    devices: Devices,
    decision: Query<&Decision<bool>, With<Live>>,
    account: AccountRelayAccess,
    clock: Option<Res<Clock>>,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    let flag_enabled = decision.single().is_ok_and(|decision| decision.value);
    let signed_in = account.signed_in();
    let available = flag_enabled && signed_in;
    for (entity, state, pairing, visibility, previous) in &states {
        let (pairing_url, pairing_deep_link) = pairing
            .map(|p| (p.pairing_url.clone(), p.pairing_deep_link.clone()))
            .unwrap_or_default();
        let payload = UiRemote {
            available,
            requested: state.enabled,
            phase: state.phase,
            pairing_url,
            pairing_deep_link,
            paired: devices.paired(entity),
            pairing_visible: visibility.0.is_some_and(|deadline| deadline > now),
            account_required: !signed_in,
            devices: devices.rows(entity),
            error: state.error.clone(),
        };
        if previous != Some(&payload) {
            commands.entity(entity).insert(payload);
        }
    }
}
