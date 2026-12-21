use std::collections::{HashMap, HashSet};
use std::time::Instant;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::{PipelinePlugin, PresentSet, SequenceCounter};

use crate::protocol::{ApiEvent, BridgeServerMessage, ExtensionApiError};

use super::super::bridge::{ExtensionBridge, ExtensionBridgeServer};
use super::super::model::{ExtensionModel, ExtensionModelEvent};
use super::super::project::ExtensionProjectionSet;
use super::{
    BridgeEvent, BridgeFatalReply, BridgeSubscription, CONFORMANCE_NAMESPACE, ConformanceWake,
    MAX_PENDING_EVENTS, MODEL_CHANGED_EVENT, PendingBridgeEvent, ResendPendingEvents,
    WindowEventPayload,
};

pub(super) struct OutboundPlugin;

impl Plugin for OutboundPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin).add_systems(
            PostUpdate,
            (
                send_fatal,
                resend_pending,
                forward_model_events,
                ApplyDeferred,
                fire_conformance_wake_timer,
            )
                .chain()
                .in_set(PresentSet::Present)
                .after(ExtensionProjectionSet),
        );
    }
}

fn send_fatal(
    mut fatals: MessageReader<BridgeFatalReply>,
    server: Option<Single<&ExtensionBridgeServer>>,
) {
    let Some(server) = server else {
        return;
    };
    let bridge = ExtensionBridge(&server);
    for fatal in fatals.read() {
        if let Err(error) = bridge.send_to_session(
            &fatal.extension_id,
            fatal.session_id,
            BridgeServerMessage::Fatal(fatal.error.clone()),
        ) {
            bevy::log::warn!("failed to send extension bridge error: {error}");
        }
    }
}

fn resend_pending(
    mut requests: MessageReader<ResendPendingEvents>,
    pending: Query<(&crate::Id, &PendingBridgeEvent)>,
    server: Option<Single<&ExtensionBridgeServer>>,
) {
    let Some(server) = server else {
        return;
    };
    let bridge = ExtensionBridge(&server);
    for request in requests.read() {
        let mut events: Vec<_> = pending
            .iter()
            .filter_map(|(id, event)| (id.0 == request.extension_id).then_some(event))
            .collect();
        events.sort_unstable_by_key(|event| event.sequence);
        for event in events {
            if let Err(error) = bridge.send(
                &request.extension_id,
                BridgeServerMessage::Event(ApiEvent::from(event)),
            ) {
                bevy::log::warn!("failed to resend extension bridge event: {error}");
                break;
            }
        }
    }
}

#[derive(SystemParam)]
struct PendingEventDispatch<'w, 's> {
    sequence: Single<'w, 's, &'static mut SequenceCounter<BridgeEvent>>,
    pending: Query<'w, 's, &'static crate::Id, With<PendingBridgeEvent>>,
    commands: Commands<'w, 's>,
}

impl PendingEventDispatch<'_, '_> {
    fn queue(
        &mut self,
        server: &ExtensionBridgeServer,
        extension_id: &str,
        namespace: &str,
        event_name: &str,
        arguments: serde_json::Value,
        queued: &mut HashMap<String, usize>,
    ) {
        let count = self
            .pending
            .iter()
            .filter(|id| id.0 == extension_id)
            .count()
            + queued.get(extension_id).copied().unwrap_or(0);
        if count >= MAX_PENDING_EVENTS {
            bevy::log::error!("extension bridge event queue overflow for extension {extension_id}");
            if let Err(error) = ExtensionBridge(server).send(
                extension_id,
                BridgeServerMessage::Fatal(ExtensionApiError::new(
                    "event_queue_overflow",
                    "extension bridge event queue exceeded 256 entries",
                )),
            ) {
                bevy::log::warn!("failed to send extension bridge error: {error}");
            }
            return;
        }
        let sequence = vmux_ecs::SequenceCounterMut(&mut self.sequence).next();
        let event = ApiEvent {
            sequence,
            namespace: namespace.into(),
            event: event_name.into(),
            arguments: arguments.clone(),
        };
        self.commands.spawn((
            Name::new("Extension bridge pending event"),
            crate::Id(extension_id.into()),
            PendingBridgeEvent {
                sequence,
                namespace: namespace.into(),
                event: event_name.into(),
                arguments,
            },
        ));
        *queued.entry(extension_id.to_owned()).or_insert(0) += 1;
        if let Err(error) =
            ExtensionBridge(server).send(extension_id, BridgeServerMessage::Event(event))
        {
            bevy::log::warn!("failed to send extension bridge event: {error}");
        }
    }
}

fn forward_model_events(
    mut events: MessageReader<ExtensionModelEvent>,
    mut virtual_events: MessageReader<super::super::model::VirtualWindowModelEvent>,
    subscriptions: Query<(&crate::Id, &BridgeSubscription)>,
    server: Option<Single<&ExtensionBridgeServer>>,
    mut pending: PendingEventDispatch,
) {
    let Some(server) = server else {
        return;
    };
    let mut queued = HashMap::new();
    let scoped: Vec<(Option<&str>, &ExtensionModelEvent)> = events
        .read()
        .map(|event| (None, event))
        .chain(
            virtual_events
                .read()
                .map(|event| (Some(event.owner.as_str()), &event.event)),
        )
        .collect();
    for (owner, event) in scoped {
        let mut conformance_sent = HashSet::new();
        let mut window_sent = HashSet::new();
        let window_payload =
            Option::<(&'static str, serde_json::Value)>::from(WindowEventPayload(event));
        for (id, subscription) in &subscriptions {
            let extension_id = id.0.as_str();
            if owner.is_some_and(|allowed| allowed != extension_id) {
                continue;
            }
            if ExtensionBridge(&server)
                .authorization(extension_id)
                .is_none()
            {
                continue;
            }
            if subscription.namespace == CONFORMANCE_NAMESPACE
                && subscription.event == MODEL_CHANGED_EVENT
                && conformance_sent.insert(extension_id)
            {
                let Ok(value) = serde_json::to_value(event) else {
                    bevy::log::error!("failed to serialize extension model event");
                    continue;
                };
                pending.queue(
                    &server,
                    extension_id,
                    CONFORMANCE_NAMESPACE,
                    MODEL_CHANGED_EVENT,
                    serde_json::json!([value]),
                    &mut queued,
                );
            }
            if let Some((event_name, arguments)) = &window_payload
                && subscription.namespace == "windows"
                && subscription.event == *event_name
                && window_sent.insert(extension_id)
            {
                pending.queue(
                    &server,
                    extension_id,
                    "windows",
                    event_name,
                    arguments.clone(),
                    &mut queued,
                );
            }
        }
    }
}

fn fire_conformance_wake_timer(
    mut wakes: Query<(&crate::Id, &mut ConformanceWake)>,
    model: Single<&ExtensionModel>,
    server: Option<Single<&ExtensionBridgeServer>>,
    mut pending: PendingEventDispatch,
) {
    let Some(server) = server else {
        return;
    };
    let now = Instant::now();
    let mut queued = HashMap::new();
    for (id, mut wake) in &mut wakes {
        let Some(deadline) = wake.deadline else {
            continue;
        };
        if deadline > now {
            continue;
        }
        wake.deadline = None;
        let Ok(snapshot) = serde_json::to_value(*model) else {
            bevy::log::error!("failed to serialize extension model snapshot");
            continue;
        };
        pending.queue(
            &server,
            &id.0,
            CONFORMANCE_NAMESPACE,
            MODEL_CHANGED_EVENT,
            serde_json::json!([snapshot]),
            &mut queued,
        );
    }
}
