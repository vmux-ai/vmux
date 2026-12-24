use std::collections::{HashMap, HashSet};
use std::time::Instant;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::{PipelinePlugin, PresentSet, SequenceCounter};

use crate::protocol::{ApiEvent, BridgeServerMessage, ExtensionApiError};

use super::super::bridge::ExtensionBridgeServer;
use super::super::model::{ExtensionModel, ExtensionModelEvent};
use super::super::project::ExtensionProjectionSet;
use super::{
    BridgeEvent, BridgeFatalReply, BridgeSubscription, CONFORMANCE_NAMESPACE, ConformanceWake,
    MAX_PENDING_EVENTS, MODEL_CHANGED_EVENT, PendingBridgeEvent, ResendPendingEvents,
};

pub(super) struct OutboundPlugin;

impl Plugin for OutboundPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin).add_systems(
            PostUpdate,
            (
                send_fatal.run_if(on_message::<BridgeFatalReply>),
                resend_pending.run_if(on_message::<ResendPendingEvents>),
                forward_model_events.run_if(
                    on_message::<ExtensionModelEvent>
                        .or_else(on_message::<super::super::model::VirtualWindowModelEvent>),
                ),
                ApplyDeferred,
                fire_conformance_wake_timer.run_if(any_with_component::<ConformanceWake>),
            )
                .chain()
                .in_set(PresentSet::Present)
                .after(ExtensionProjectionSet),
        );
    }
}

fn send_fatal(
    mut fatals: MessageReader<BridgeFatalReply>,
    bridge: Option<Single<&ExtensionBridgeServer>>,
) {
    let Some(bridge) = bridge.as_deref() else {
        return;
    };
    for fatal in fatals.read() {
        if let Err(error) = bridge.sessions.send_to_session(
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
    bridge: Option<Single<&ExtensionBridgeServer>>,
) {
    let Some(bridge) = bridge.as_deref() else {
        return;
    };
    for request in requests.read() {
        let mut events: Vec<_> = pending
            .iter()
            .filter_map(|(id, event)| (id.0 == request.extension_id).then_some(event))
            .collect();
        events.sort_unstable_by_key(|event| event.sequence);
        for event in events {
            if let Err(error) = bridge.sessions.send(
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
    bridge: Option<Single<'w, 's, &'static ExtensionBridgeServer>>,
    sequence: Single<'w, 's, &'static mut SequenceCounter<BridgeEvent>>,
    pending: Query<'w, 's, &'static crate::Id, With<PendingBridgeEvent>>,
    commands: Commands<'w, 's>,
}

impl PendingEventDispatch<'_, '_> {
    fn window_payload(event: &ExtensionModelEvent) -> Option<(&'static str, serde_json::Value)> {
        match event {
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

    fn queue(
        &mut self,
        extension_id: &str,
        namespace: &str,
        event_name: &str,
        arguments: serde_json::Value,
        queued: &mut HashMap<String, usize>,
    ) {
        let Some(bridge) = self.bridge.as_deref() else {
            return;
        };
        let count = self
            .pending
            .iter()
            .filter(|id| id.0 == extension_id)
            .count()
            + queued.get(extension_id).copied().unwrap_or(0);
        if count >= MAX_PENDING_EVENTS {
            bevy::log::error!("extension bridge event queue overflow for extension {extension_id}");
            if let Err(error) = bridge.sessions.send(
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
        let sequence = {
            let c = &mut self.sequence;
            let value = c.next;
            c.next = c.next.saturating_add(1);
            value
        };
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
        if let Err(error) = bridge
            .sessions
            .send(extension_id, BridgeServerMessage::Event(event))
        {
            bevy::log::warn!("failed to send extension bridge event: {error}");
        }
    }
}

fn forward_model_events(
    mut events: MessageReader<ExtensionModelEvent>,
    mut virtual_events: MessageReader<super::super::model::VirtualWindowModelEvent>,
    subscriptions: Query<(&crate::Id, &BridgeSubscription)>,
    mut pending: PendingEventDispatch,
) {
    if pending.bridge.is_none() {
        return;
    }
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
        let window_payload = PendingEventDispatch::window_payload(event);
        for (id, subscription) in &subscriptions {
            let extension_id = id.0.as_str();
            if owner.is_some_and(|allowed| allowed != extension_id) {
                continue;
            }
            if pending
                .bridge
                .as_deref()
                .and_then(|bridge| bridge.authorizations.get(extension_id))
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
    mut pending: PendingEventDispatch,
) {
    if pending.bridge.is_none() {
        return;
    }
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
            &id.0,
            CONFORMANCE_NAMESPACE,
            MODEL_CHANGED_EVENT,
            serde_json::json!([snapshot]),
            &mut queued,
        );
    }
}
