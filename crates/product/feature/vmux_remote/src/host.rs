use std::time::{Duration, Instant};

use access::{
    AUTHORIZATION_POLL_POLICY, AuthorizationPollDeadline, AuthorizedSnapshot, RemoteAccessPlugin,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use lifecycle::RemoteLifecyclePlugin;
use observe::RemoteObservePlugin;
use vmux_api::remote::RemotePhase;
use vmux_contract::service::{
    PollRemoteAuthorizations, PrepareRemotePairing, QueryRemotePairing, RelayCredentialSynced,
    RemoteAuthorizationsPolled, RemoteDeviceRevoked, RemoteExposureSaved, RemoteHostBootstrap,
    RemotePairingPrepared, RemotePairingQueried, RevokeRemoteDevice, SetRemoteExposure,
    SyncAccountRelayCredential,
};
use vmux_ecs::time::{Clock, Throttle};
use vmux_transport::{ServiceInbound, ServiceMessageIngressSet, ServiceRequest};

mod access;
mod lifecycle;
mod observe;
#[cfg(test)]
mod tests;

pub struct RemotePlugin;

impl Plugin for RemotePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::RemoteDomainPlugin)
            .add_message::<EnableRequest>()
            .add_message::<DisableRequest>()
            .add_message::<ServiceInbound>()
            .add_message::<ServiceRequest>()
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
            .configure_sets(
                Update,
                (
                    RemoteUpdateSet::Observe,
                    RemoteUpdateSet::Lifecycle,
                    RemoteUpdateSet::Access,
                )
                    .chain()
                    .after(crate::RemoteDomainSet::Publish)
                    .after(ServiceMessageIngressSet),
            )
            .add_plugins((
                RemoteObservePlugin,
                RemoteLifecyclePlugin,
                RemoteAccessPlugin,
            ))
            .add_systems(Startup, spawn_runtime);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum RemoteUpdateSet {
    Observe,
    Lifecycle,
    Access,
}

#[derive(Component)]
#[require(observe::LiveAccountStatus)]
pub(super) struct RemoteState {
    pub(super) enabled: bool,
    pub(super) phase: RemotePhase,
    pub(super) error: String,
    pub(super) operation_generation: u64,
    pub(super) reconcile_on_startup: bool,
}

#[derive(Component, Clone, Debug)]
pub(super) struct RemotePairingInfo {
    pub(super) pairing_url: String,
    pub(super) pairing_deep_link: String,
    pub(super) relay_token: String,
    pub(super) pairing_token: String,
}

#[derive(Component)]
pub(super) struct RemotePairingRegistration {
    pub(super) relay_url: String,
    pub(super) relay_token: String,
    pub(super) pairing_token: String,
    pub(super) deadline: Instant,
    pub(super) query_in_flight: bool,
}

#[derive(Message, Clone, Copy)]
pub(super) struct EnableRequest {
    pub(super) target: Entity,
    pub(super) generation: u64,
}

#[derive(Message, Clone, Copy)]
pub(super) struct DisableRequest {
    pub(super) target: Entity,
    pub(super) generation: u64,
}

#[derive(Component, Default)]
pub(super) struct PairingVisibility(pub(super) Option<Instant>);

impl PairingVisibility {
    pub(super) const DURATION: Duration = Duration::from_secs(120);
}

#[derive(Component)]
pub(super) struct ObservedAvailability(pub(super) bool);

fn spawn_runtime(
    clock: Option<Res<Clock>>,
    bootstraps: Query<&RemoteHostBootstrap>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, |c| c.now());
    let bootstrap = bootstraps.iter().next();
    let persisted = bootstrap.and_then(|bootstrap| bootstrap.persisted_enabled);
    let devices = bootstrap
        .map(|bootstrap| bootstrap.devices.clone())
        .unwrap_or_default();
    let enabled = persisted == Some(true);
    let reconcile_on_startup = persisted.is_some();
    let mut poll = Throttle::<AuthorizationPollDeadline>::from(AUTHORIZATION_POLL_POLICY);
    poll.last_fired = Some(now);
    let entity = commands
        .spawn((
            Name::new("Remote runtime"),
            RemoteState {
                enabled,
                phase: if enabled {
                    RemotePhase::Starting
                } else {
                    RemotePhase::Disabled
                },
                error: String::new(),
                operation_generation: 0,
                reconcile_on_startup,
            },
            poll,
            observe::ServiceObservation::default(),
            PairingVisibility::default(),
            ObservedAvailability(false),
        ))
        .id();
    commands.trigger(AuthorizedSnapshot { entity, devices });
}
