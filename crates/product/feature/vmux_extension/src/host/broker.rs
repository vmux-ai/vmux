use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{JobWake, SequenceCounter};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;

use crate::protocol::{ApiEvent, BridgeServerMessage, ExtensionApiError};

use super::bridge::{ExtensionBridge, ExtensionBridgeServer};
use super::capability::CapabilityMatrix;
use super::model::ExtensionModelEvent;
use subscribe::ConformanceWakeScheduler;

mod caller;
mod dispatch;
mod fallback;
mod ingress;
mod outbound;
mod permissions;
mod policy;
mod request;
mod subscribe;
mod targets;
#[cfg(test)]
mod tests;

pub(crate) struct ExtensionBrokerPlugin;

impl Plugin for ExtensionBrokerPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        app.add_plugins((ingress::IngressPlugin, outbound::OutboundPlugin))
            .add_systems(Startup, spawn)
            .add_systems(Update, arm_bridge_wake);
    }
}

#[derive(Component)]
struct BridgeWakeArmed;

#[derive(Clone, Copy)]
struct BridgeEvent;

impl BridgeEvent {
    const MAX_PENDING_EVENTS: usize = 256;
}

#[derive(Clone, Copy)]
struct BridgeOrder;

impl BridgeOrder {
    const MAX_MESSAGES_PER_UPDATE: usize = 128;
    const MAX_SEEN_REQUESTS: usize = 256;
    const MAX_CACHED_RESPONSES: usize = 256;
    const MAX_SUBSCRIPTIONS: usize = 64;
    const CONFORMANCE_NAMESPACE: &'static str = "__vmux_conformance";
    const MODEL_CHANGED_EVENT: &'static str = "modelChanged";
}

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

struct WindowEventPayload<'a>(&'a ExtensionModelEvent);

impl WindowEventPayload<'_> {
    fn encode(&self) -> Option<(&'static str, serde_json::Value)> {
        match self.0 {
            ExtensionModelEvent::WindowCreated(window) => Some((
                "onCreated",
                serde_json::json!([serde_json::to_value(window).expect("window serializes")]),
            )),
            ExtensionModelEvent::WindowRemoved { window_id } => {
                Some(("onRemoved", serde_json::json!([window_id])))
            }
            ExtensionModelEvent::WindowFocusChanged { window_id } => {
                Some(("onFocusChanged", serde_json::json!([window_id])))
            }
            ExtensionModelEvent::WindowBoundsChanged(window) => Some((
                "onBoundsChanged",
                serde_json::json!([serde_json::to_value(window).expect("window serializes")]),
            )),
            _ => None,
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

#[derive(SystemParam)]
struct BrokerRecords<'w, 's> {
    subscriptions: Query<'w, 's, (Entity, &'static crate::Id, &'static mut BridgeSubscription)>,
    pending: Query<'w, 's, (Entity, &'static crate::Id, &'static PendingBridgeEvent)>,
    cached: Query<'w, 's, (Entity, &'static crate::Id, &'static CachedBridgeResponse)>,
    seen: Query<'w, 's, (Entity, &'static crate::Id, &'static SeenBridgeRequest)>,
    wakes: Query<'w, 's, (Entity, &'static crate::Id), With<ConformanceWake>>,
    stack: MessageWriter<'w, vmux_layout::stack::OpenRequest>,
    commands: Commands<'w, 's>,
}

impl BrokerRecords<'_, '_> {
    fn prune_stale_sessions(&mut self, extension_id: &str, session_id: u64) {
        for (entity, id, seen) in &self.seen {
            if id.0 == extension_id && seen.session_id != session_id {
                self.commands.entity(entity).despawn();
            }
        }
    }

    fn cached_response(&self, extension_id: &str, request_id: &str) -> Option<BridgeServerMessage> {
        for (_, id, cached) in &self.cached {
            if id.0 == extension_id && cached.request_id == request_id {
                return serde_json::from_str(&cached.frame_json).ok();
            }
        }
        None
    }

    fn has_seen(&self, extension_id: &str, session_id: u64, request_id: &str) -> bool {
        self.seen.iter().any(|(_, id, seen)| {
            id.0 == extension_id && seen.session_id == session_id && seen.request_id == request_id
        })
    }

    fn record_seen(&mut self, extension_id: &str, session_id: u64, request_id: String, order: u64) {
        let mut count = 0;
        let mut oldest: Option<(u64, Entity)> = None;
        for (entity, id, seen) in &self.seen {
            if id.0 == extension_id && seen.session_id == session_id {
                count += 1;
                if oldest.is_none_or(|(best, _)| seen.order < best) {
                    oldest = Some((seen.order, entity));
                }
            }
        }
        if count >= BridgeOrder::MAX_SEEN_REQUESTS
            && let Some((_, entity)) = oldest
        {
            self.commands.entity(entity).despawn();
        }
        self.commands.spawn((
            Name::new("Extension bridge seen request"),
            crate::Id(extension_id.into()),
            SeenBridgeRequest {
                session_id,
                request_id,
                order,
            },
        ));
    }

    fn record_cached_response(
        &mut self,
        extension_id: &str,
        request_id: String,
        response: BridgeServerMessage,
        order: u64,
    ) {
        let mut count = 0;
        let mut oldest: Option<(u64, Entity)> = None;
        for (entity, id, cached) in &self.cached {
            if id.0 == extension_id {
                count += 1;
                if oldest.is_none_or(|(best, _)| cached.order < best) {
                    oldest = Some((cached.order, entity));
                }
            }
        }
        if count >= BridgeOrder::MAX_CACHED_RESPONSES
            && let Some((_, entity)) = oldest
        {
            self.commands.entity(entity).despawn();
        }
        let Ok(frame_json) = serde_json::to_string(&response) else {
            return;
        };
        self.commands.spawn((
            Name::new("Extension bridge cached response"),
            crate::Id(extension_id.into()),
            CachedBridgeResponse {
                request_id,
                frame_json,
                order,
            },
        ));
    }

    fn resend_pending(&self, server: &ExtensionBridgeServer, extension_id: &str) {
        let mut events: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(_, id, pending)| (id.0 == extension_id).then_some(pending))
            .collect();
        events.sort_unstable_by_key(|event| event.sequence);
        for event in events {
            if let Err(error) = ExtensionBridge(server).send(
                extension_id,
                BridgeServerMessage::Event(ApiEvent::from(event)),
            ) {
                tracing::warn!("failed to resend extension bridge event: {error}");
                break;
            }
        }
    }

    fn upsert_subscription(
        &mut self,
        extension_id: &str,
        stored: BridgeSubscription,
    ) -> Result<(), ExtensionApiError> {
        let mut count = 0;
        for (_, id, mut existing) in &mut self.subscriptions {
            if id.0 != extension_id {
                continue;
            }
            if existing.subscription_id == stored.subscription_id {
                *existing = stored;
                return Ok(());
            }
            count += 1;
        }
        if count >= BridgeOrder::MAX_SUBSCRIPTIONS {
            return Err(ExtensionApiError::new(
                "subscription_limit",
                "extension bridge subscription limit reached",
            ));
        }
        self.commands.spawn((
            Name::new("Extension bridge subscription"),
            crate::Id(extension_id.into()),
            stored,
        ));
        Ok(())
    }

    fn remove_subscription(&mut self, extension_id: &str, subscription_id: &str, context_id: &str) {
        for (entity, id, subscription) in &self.subscriptions {
            if id.0 == extension_id
                && subscription.subscription_id == subscription_id
                && subscription.context_id == context_id
            {
                self.commands.entity(entity).despawn();
            }
        }
    }

    fn acknowledge_event(&mut self, extension_id: &str, sequence: u64) {
        for (entity, id, pending) in &self.pending {
            if id.0 == extension_id && pending.sequence == sequence {
                self.commands.entity(entity).despawn();
            }
        }
    }

    fn has_wake(&self, extension_id: &str) -> bool {
        self.wakes.iter().any(|(_, id)| id.0 == extension_id)
    }

    fn spawn_wake(&mut self, extension_id: &str, deadline: Instant) {
        self.commands.spawn((
            Name::new("Extension conformance wake"),
            crate::Id(extension_id.into()),
            ConformanceWake {
                deadline: Some(deadline),
            },
        ));
    }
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
    if ExtensionEnvironment::conformance_enabled() {
        entity.insert(ConformanceWakeScheduler::default());
    }
}

fn arm_bridge_wake(
    servers: Query<(Entity, &ExtensionBridgeServer), Without<BridgeWakeArmed>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some(wake) = wake else {
        return;
    };
    for (entity, server) in &servers {
        ExtensionBridge(server).arm_wake(&wake);
        commands.entity(entity).insert(BridgeWakeArmed);
    }
}

pub(crate) struct ExtensionEnvironment;

impl ExtensionEnvironment {
    pub(crate) fn conformance_enabled() -> bool {
        cfg!(feature = "conformance")
            && std::env::var("VMUX_EXTENSION_CONFORMANCE").ok().as_deref() == Some("1")
    }

    pub(crate) const fn platform() -> &'static str {
        #[cfg(target_os = "macos")]
        {
            "macos"
        }
        #[cfg(target_os = "linux")]
        {
            "linux"
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            "unsupported"
        }
    }
}
