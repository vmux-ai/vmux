use std::time::Instant;

use bevy::prelude::*;
use vmux_ecs::{JobWake, SequenceCounter};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

use crate::platform::{ExtensionPlatform, Host};
use crate::protocol::ApiEvent;

use super::bridge::ExtensionBridgeServer;
use super::capability::CapabilityMatrix;
use subscribe::ConformanceWakeScheduler;

mod caller;
mod ingress;
mod outbound;
mod permissions;
mod policy;
mod reply;
mod subscribe;
mod targets;
#[cfg(test)]
mod tests;

pub(crate) const CONFORMANCE_NAMESPACE: &str = "__vmux_conformance";
const MODEL_CHANGED_EVENT: &str = "modelChanged";
const MAX_PENDING_EVENTS: usize = 256;
const MAX_MESSAGES_PER_UPDATE: usize = 128;
const MAX_SEEN_REQUESTS: usize = 256;
const MAX_CACHED_RESPONSES: usize = 256;
const MAX_SUBSCRIPTIONS: usize = 64;

pub(crate) struct ExtensionBrokerPlugin;

impl Plugin for ExtensionBrokerPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        app.add_message::<BridgeFatalReply>()
            .add_message::<ResendPendingEvents>()
            .add_plugins((
                ingress::IngressPlugin,
                subscribe::SubscribePlugin,
                reply::ReplyPlugin,
                outbound::OutboundPlugin,
            ))
            .add_systems(Startup, spawn)
            .add_systems(
                Update,
                arm_bridge_wake
                    .run_if(resource_exists::<JobWake>)
                    .run_if(any_with_component::<ExtensionBridgeServer>),
            );
    }
}

#[derive(Component)]
struct BridgeWakeArmed;

#[derive(Clone, Copy)]
struct BridgeEvent;

#[derive(Clone, Copy)]
struct BridgeOrder;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct BridgeSubscription {
    pub context_id: String,
    pub subscription_id: String,
    pub namespace: String,
    pub event: String,
}

#[derive(Component, Clone, Debug, PartialEq)]
struct PendingBridgeEvent {
    sequence: u64,
    namespace: String,
    event: String,
    arguments: serde_json::Value,
}

impl From<&PendingBridgeEvent> for ApiEvent {
    fn from(event: &PendingBridgeEvent) -> Self {
        Self {
            sequence: event.sequence,
            namespace: event.namespace.clone(),
            event: event.event.clone(),
            arguments: event.arguments.clone(),
        }
    }
}

#[derive(Component, Clone, Debug)]
struct CachedBridgeResponse {
    request_id: String,
    frame_json: String,
    order: u64,
}

#[derive(Component, Clone, Debug)]
struct SeenBridgeRequest {
    session_id: u64,
    request_id: String,
    order: u64,
}

#[derive(Component, Clone, Copy, Debug)]
struct ConformanceWake {
    deadline: Option<Instant>,
}

#[derive(Message, Clone, Debug)]
pub(super) struct BridgeFatalReply {
    pub(super) extension_id: String,
    pub(super) session_id: u64,
    pub(super) error: crate::protocol::ExtensionApiError,
}

#[derive(Message, Clone, Debug)]
pub(super) struct ResendPendingEvents {
    pub(super) extension_id: String,
}

fn spawn(manifests: Query<&vmux_feature::manifest::FeatureManifest>, mut commands: Commands) {
    let mut matrix = None;
    for manifest in &manifests {
        let candidate = CapabilityMatrix::from_manifest(manifest)
            .expect("browser feature manifest contains a valid extension policy");
        if candidate.is_some() {
            matrix = candidate;
            break;
        }
    }
    let matrix = matrix.expect("browser feature manifest has an extension policy");
    let mut entity = commands.spawn((
        Name::new("Extension broker"),
        SequenceCounter::<BridgeEvent>::starting_at(1),
        SequenceCounter::<BridgeOrder>::starting_at(1),
        matrix,
    ));
    if ExtensionEnvironment::current().conformance {
        entity.insert(ConformanceWakeScheduler::default());
    }
}

fn arm_bridge_wake(
    servers: Query<(Entity, &ExtensionBridgeServer), Without<BridgeWakeArmed>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, server) in &servers {
        server.inbound_queue.arm_job_wake(&wake);
        commands.entity(entity).insert(BridgeWakeArmed);
    }
}

pub(crate) struct ExtensionEnvironment {
    pub(crate) conformance: bool,
}

impl ExtensionEnvironment {
    pub(crate) const PLATFORM: &'static str = Host::PLATFORM_NAME;

    pub(crate) fn current() -> Self {
        Self {
            conformance: cfg!(feature = "conformance")
                && std::env::var("VMUX_EXTENSION_CONFORMANCE").ok().as_deref() == Some("1"),
        }
    }
}
