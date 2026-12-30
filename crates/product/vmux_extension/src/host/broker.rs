use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, SequenceCounter};
use vmux_manifest::manifest::FeatureManifest;
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

use crate::platform::PLATFORM_NAME;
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
        if !app.world().contains_resource::<super::ExtensionEnvConfig>() {
            app.insert_resource(super::ExtensionEnvConfig::from(super::ProcessExtensionEnv));
        }
        #[cfg(test)]
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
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
struct SeenBridgeCall {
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

fn spawn(
    manifests: Query<&FeatureManifest>,
    env_config: Res<super::ExtensionEnvConfig>,
    mut commands: Commands,
) {
    let mut matrix = None;
    for manifest in &manifests {
        match CapabilityMatrix::try_from(manifest) {
            Ok(candidate) => {
                matrix = Some(candidate);
                break;
            }
            Err(None) => {}
            Err(Some(error)) => {
                bevy_log::error!("invalid extension policy in feature manifest: {error}");
                return;
            }
        }
    }
    let Some(matrix) = matrix else {
        bevy_log::error!("browser feature manifest is missing an extension policy");
        return;
    };
    let mut entity = commands.spawn((
        Name::new("Extension broker"),
        SequenceCounter::<BridgeEvent>::starting_at(1),
        SequenceCounter::<BridgeOrder>::starting_at(1),
        matrix,
    ));
    if env_config.conformance {
        entity.insert(ConformanceWakeScheduler::default());
    }
}

fn arm_bridge_wake(
    servers: Populated<(Entity, &ExtensionBridgeServer), Without<BridgeWakeArmed>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, server) in &servers {
        server.inbound_queue.sender.bind_waker(wake.0.clone());
        commands.entity(entity).insert(BridgeWakeArmed);
    }
}

pub(crate) struct ExtensionEnvironment;

impl ExtensionEnvironment {
    pub(crate) const PLATFORM: &'static str = PLATFORM_NAME;
}
