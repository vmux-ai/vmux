use std::collections::HashSet;
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{PipelinePlugin, PresentSet, SequenceCounter};

use crate::protocol::{ApiEvent, BridgeServerMessage, ExtensionApiError};

use super::super::bridge::{BridgeSend, ExtensionBridgeServer, SessionSend};
use super::super::model::{ExtensionModel, ExtensionModelEvent, VirtualWindowModelEvent};
use super::super::project::ExtensionProjectionSet;
use super::{
    BridgeEvent, BridgeFatalReply, BridgeSubscription, CONFORMANCE_NAMESPACE, ConformanceWake,
    MAX_PENDING_EVENTS, MODEL_CHANGED_EVENT, PendingBridgeEvent, ResendPendingEvents,
};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum OutboundPhase {
    Forward,
    Wake,
}

pub(super) struct OutboundPlugin;

impl Plugin for OutboundPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_observer(queue_bridge_event)
            .configure_sets(
                PostUpdate,
                (OutboundPhase::Forward, OutboundPhase::Wake)
                    .chain()
                    .in_set(PresentSet::Present)
                    .after(ExtensionProjectionSet),
            )
            .add_systems(
                PostUpdate,
                (
                    send_fatal,
                    resend_pending,
                    forward_model_events.run_if(
                        on_message::<ExtensionModelEvent>
                            .or_else(on_message::<VirtualWindowModelEvent>),
                    ),
                    ApplyDeferred,
                )
                    .chain()
                    .in_set(OutboundPhase::Forward),
            )
            .add_systems(
                PostUpdate,
                fire_conformance_wake_timer
                    .run_if(any_with_component::<ConformanceWake>)
                    .in_set(OutboundPhase::Wake),
            );
    }
}

fn send_fatal(
    mut fatals: PopulatedMessageReader<BridgeFatalReply>,
    If(bridge): If<Single<&ExtensionBridgeServer>>,
) {
    for fatal in fatals.read() {
        if let Err(error) = <()>::try_from(SessionSend {
            sessions: &bridge.sessions,
            extension_id: &fatal.extension_id,
            session_id: fatal.session_id,
            message: BridgeServerMessage::Fatal(fatal.error.clone()),
        }) {
            bevy_log::warn!("failed to send extension bridge error: {error}");
        }
    }
}

fn resend_pending(
    mut requests: PopulatedMessageReader<ResendPendingEvents>,
    pending: Query<(&crate::Id, &PendingBridgeEvent)>,
    If(bridge): If<Single<&ExtensionBridgeServer>>,
) {
    for request in requests.read() {
        let mut events: Vec<_> = pending
            .iter()
            .filter_map(|(id, event)| (id.0 == request.extension_id).then_some(event))
            .collect();
        events.sort_unstable_by_key(|event| event.sequence);
        for event in events {
            if let Err(error) = <()>::try_from(BridgeSend {
                sessions: &bridge.sessions,
                extension_id: &request.extension_id,
                message: BridgeServerMessage::Event(ApiEvent::from(event)),
            }) {
                bevy_log::warn!("failed to resend extension bridge event: {error}");
                break;
            }
        }
    }
}

#[derive(Event)]
struct QueueBridgeEvent {
    extension_id: String,
    namespace: &'static str,
    event_name: &'static str,
    arguments: serde_json::Value,
}

struct WindowEventPayload(Option<(&'static str, serde_json::Value)>);

impl From<&ExtensionModelEvent> for WindowEventPayload {
    fn from(event: &ExtensionModelEvent) -> Self {
        Self(match event {
            ExtensionModelEvent::WindowCreated(window) => match serde_json::to_value(window) {
                Ok(value) => Some(("onCreated", serde_json::json!([value]))),
                Err(error) => {
                    bevy_log::error!(%error, "failed to serialize extension window event");
                    None
                }
            },
            ExtensionModelEvent::WindowRemoved { window_id } => {
                Some(("onRemoved", serde_json::json!([window_id])))
            }
            ExtensionModelEvent::WindowFocusChanged { window_id } => {
                Some(("onFocusChanged", serde_json::json!([window_id])))
            }
            ExtensionModelEvent::WindowBoundsChanged(window) => {
                match serde_json::to_value(window) {
                    Ok(value) => Some(("onBoundsChanged", serde_json::json!([value]))),
                    Err(error) => {
                        bevy_log::error!(%error, "failed to serialize extension window event");
                        None
                    }
                }
            }
            _ => None,
        })
    }
}

fn queue_bridge_event(
    trigger: On<QueueBridgeEvent>,
    bridge: Option<Single<&ExtensionBridgeServer>>,
    mut sequence: Single<&mut SequenceCounter<BridgeEvent>>,
    pending: Query<&crate::Id, With<PendingBridgeEvent>>,
    mut commands: Commands,
) {
    let Some(bridge) = bridge.as_deref() else {
        return;
    };
    let queued = trigger.event();
    let extension_id = queued.extension_id.as_str();
    let count = pending.iter().filter(|id| id.0 == extension_id).count();
    if count >= MAX_PENDING_EVENTS {
        bevy_log::error!("extension bridge event queue overflow for extension {extension_id}");
        if let Err(error) = <()>::try_from(BridgeSend {
            sessions: &bridge.sessions,
            extension_id,
            message: BridgeServerMessage::Fatal(ExtensionApiError::from((
                "event_queue_overflow",
                "extension bridge event queue exceeded 256 entries",
            ))),
        }) {
            bevy_log::warn!("failed to send extension bridge error: {error}");
        }
        return;
    }
    let next_seq = sequence.next;
    sequence.next = sequence.next.saturating_add(1);
    let event = ApiEvent {
        sequence: next_seq,
        namespace: queued.namespace.into(),
        event: queued.event_name.into(),
        arguments: queued.arguments.clone(),
    };
    commands.spawn((
        Name::new("Extension bridge pending event"),
        crate::Id(extension_id.into()),
        PendingBridgeEvent {
            sequence: next_seq,
            namespace: queued.namespace.into(),
            event: queued.event_name.into(),
            arguments: queued.arguments.clone(),
        },
    ));
    if let Err(error) = <()>::try_from(BridgeSend {
        sessions: &bridge.sessions,
        extension_id,
        message: BridgeServerMessage::Event(event),
    }) {
        bevy_log::warn!("failed to send extension bridge event: {error}");
    }
}

fn forward_model_events(
    mut events: MessageReader<ExtensionModelEvent>,
    mut virtual_events: MessageReader<VirtualWindowModelEvent>,
    subscriptions: Query<(&crate::Id, &BridgeSubscription)>,
    bridge: Option<Single<&ExtensionBridgeServer>>,
    mut commands: Commands,
) {
    let Some(bridge) = bridge.as_deref() else {
        return;
    };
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
        let window_payload = WindowEventPayload::from(event).0;
        for (id, subscription) in &subscriptions {
            let extension_id = id.0.as_str();
            if owner.is_some_and(|allowed| allowed != extension_id) {
                continue;
            }
            if !bridge.authorizations.contains_key(extension_id) {
                continue;
            }
            if subscription.namespace == CONFORMANCE_NAMESPACE
                && subscription.event == MODEL_CHANGED_EVENT
                && conformance_sent.insert(extension_id)
            {
                let Ok(value) = serde_json::to_value(event) else {
                    bevy_log::error!("failed to serialize extension model event");
                    continue;
                };
                commands.trigger(QueueBridgeEvent {
                    extension_id: extension_id.to_owned(),
                    namespace: CONFORMANCE_NAMESPACE,
                    event_name: MODEL_CHANGED_EVENT,
                    arguments: serde_json::json!([value]),
                });
            }
            if let Some((event_name, arguments)) = &window_payload
                && subscription.namespace == "windows"
                && subscription.event == *event_name
                && window_sent.insert(extension_id)
            {
                commands.trigger(QueueBridgeEvent {
                    extension_id: extension_id.to_owned(),
                    namespace: "windows",
                    event_name,
                    arguments: arguments.clone(),
                });
            }
        }
    }
}

fn fire_conformance_wake_timer(
    mut wakes: Query<(&crate::Id, &mut ConformanceWake)>,
    model: Single<&ExtensionModel>,
    bridge: Option<Single<&ExtensionBridgeServer>>,
    mut commands: Commands,
) {
    if bridge.is_none() {
        return;
    }
    let now = Instant::now();
    for (id, mut wake) in &mut wakes {
        let Some(deadline) = wake.deadline else {
            continue;
        };
        if deadline > now {
            continue;
        }
        wake.deadline = None;
        let Ok(snapshot) = serde_json::to_value(*model) else {
            bevy_log::error!("failed to serialize extension model snapshot");
            continue;
        };
        commands.trigger(QueueBridgeEvent {
            extension_id: id.0.clone(),
            namespace: CONFORMANCE_NAMESPACE,
            event_name: MODEL_CHANGED_EVENT,
            arguments: serde_json::json!([snapshot]),
        });
    }
}
