use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Mutex;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

use crate::protocol::{EventSubscribe, ExtensionApiError, ExtensionCallerContext};

use super::super::bridge::ExtensionBridgeServer;
use super::super::method::ExtensionApiSet;
use super::super::model::ExtensionModel;
use super::caller::ValidatedCaller;
use super::{
    BridgeFatalReply, BridgeSubscription, CONFORMANCE_NAMESPACE, ConformanceWake,
    MAX_SUBSCRIPTIONS, MODEL_CHANGED_EVENT, PendingBridgeEvent, ResendPendingEvents,
};

pub(super) struct SubscribePlugin;

impl Plugin for SubscribePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(schedule_conformance_wake).add_systems(
            Update,
            (
                subscribe.run_if(any_with_component::<PendingSubscribe>),
                unsubscribe.run_if(any_with_component::<PendingUnsubscribe>),
                acknowledge.run_if(any_with_component::<PendingAck>),
            )
                .in_set(ExtensionApiSet::Handle),
        );
    }
}

#[derive(Component)]
pub(super) struct PendingSubscribe {
    pub(super) extension_id: String,
    pub(super) session_id: u64,
    pub(super) subscription: EventSubscribe,
}

#[derive(Component)]
pub(super) struct PendingUnsubscribe {
    pub(super) extension_id: String,
    pub(super) subscription_id: String,
    pub(super) caller_context: ExtensionCallerContext,
}

#[derive(Component)]
pub(super) struct PendingAck {
    pub(super) extension_id: String,
    pub(super) sequence: u64,
}

#[derive(Component)]
pub(super) struct ConformanceWakeScheduler {
    pub(super) delay: Duration,
    pub(super) scheduler: Option<Mutex<Sender<Instant>>>,
    pub(super) worker: Option<JoinHandle<()>>,
}

impl Default for ConformanceWakeScheduler {
    fn default() -> Self {
        Self {
            delay: Duration::from_secs(35),
            scheduler: None,
            worker: None,
        }
    }
}

#[derive(Event)]
struct ScheduleConformanceWake {
    extension_id: String,
}

fn schedule_conformance_wake(
    trigger: On<ScheduleConformanceWake>,
    mut timer: Option<Single<&mut ConformanceWakeScheduler>>,
    wake: Option<Res<JobWake>>,
    wakes: Query<&crate::Id, With<ConformanceWake>>,
    mut commands: Commands,
) {
    let extension_id = trigger.event().extension_id.as_str();
    if wakes.iter().any(|id| id.0 == extension_id) {
        return;
    }
    let Some(timer) = timer.as_deref_mut() else {
        return;
    };
    let deadline = Instant::now() + timer.delay;
    if timer.scheduler.is_none() {
        let Some(wake) = wake.as_deref() else {
            bevy_log::warn!("extension conformance wake has no job wake");
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let wake = wake.0.clone();
        match thread::Builder::new()
            .name("extension-conformance-wake".into())
            .spawn(move || {
                let mut deadlines = BinaryHeap::<Reverse<Instant>>::new();
                loop {
                    let result = deadlines.peek().map_or_else(
                        || receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
                        |deadline| {
                            receiver
                                .recv_timeout(deadline.0.saturating_duration_since(Instant::now()))
                        },
                    );
                    match result {
                        Ok(deadline) => deadlines.push(Reverse(deadline)),
                        Err(RecvTimeoutError::Timeout) => {
                            let now = Instant::now();
                            while deadlines.peek().is_some_and(|d| d.0 <= now) {
                                deadlines.pop();
                            }
                            wake.wake_by_ref();
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            }) {
            Ok(worker) => {
                timer.scheduler = Some(Mutex::new(sender));
                timer.worker = Some(worker);
            }
            Err(error) => {
                bevy_log::warn!("failed to start extension conformance wake scheduler: {error}");
                return;
            }
        }
    }
    let Some(sender) = timer.scheduler.as_ref() else {
        return;
    };
    let send_result = sender
        .lock()
        .map_err(|error| error.to_string())
        .and_then(|sender| sender.send(deadline).map_err(|error| error.to_string()));
    if let Err(error) = send_result {
        timer.scheduler = None;
        if let Some(worker) = timer.worker.take() {
            let _ = worker.join();
        }
        bevy_log::warn!("failed to schedule extension conformance wake: {error}");
        return;
    }
    commands.spawn((
        Name::new("Extension conformance wake"),
        crate::Id(extension_id.into()),
        ConformanceWake {
            deadline: Some(deadline),
        },
    ));
}

impl Drop for ConformanceWakeScheduler {
    fn drop(&mut self) {
        self.scheduler = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn subscribe(
    requests: Populated<(Entity, &PendingSubscribe), Added<PendingSubscribe>>,
    If(bridge): If<Single<&ExtensionBridgeServer>>,
    model: Single<&ExtensionModel>,
    timers: Query<(), With<ConformanceWakeScheduler>>,
    mut subscriptions: Query<(&crate::Id, &mut BridgeSubscription)>,
    mut fatals: MessageWriter<BridgeFatalReply>,
    mut resends: MessageWriter<ResendPendingEvents>,
    mut commands: Commands,
) {
    let timer_enabled = !timers.is_empty();
    for (entity, item) in &requests {
        commands.entity(entity).despawn();
        let extension_id = item.extension_id.as_str();
        let session_id = item.session_id;
        let subscription = &item.subscription;
        let caller =
            match ValidatedCaller::try_from((*model, extension_id, &subscription.caller_context)) {
                Ok(caller) => caller.0,
                Err(error) => {
                    fatals.write(BridgeFatalReply {
                        extension_id: extension_id.to_string(),
                        session_id,
                        error,
                    });
                    continue;
                }
            };
        let conformance_subscription = subscription.namespace == CONFORMANCE_NAMESPACE
            && subscription.event == MODEL_CHANGED_EVENT
            && timer_enabled
            && bridge
                .authorizations
                .get(extension_id)
                .is_some_and(|authorization| authorization.conformance);
        let windows_subscription = subscription.namespace == "windows"
            && matches!(
                subscription.event.as_str(),
                "onCreated" | "onRemoved" | "onFocusChanged" | "onBoundsChanged"
            );
        if !conformance_subscription && !windows_subscription {
            fatals.write(BridgeFatalReply {
                extension_id: extension_id.to_string(),
                session_id,
                error: ExtensionApiError::from((
                    "unsupported_event",
                    "bridge event is not supported",
                )),
            });
            continue;
        }
        let context_id = match caller {
            ExtensionCallerContext::ServiceWorker { context_id, .. }
            | ExtensionCallerContext::ExtensionPage { context_id, .. }
            | ExtensionCallerContext::ContentScript { context_id, .. } => context_id,
        };
        let stored = BridgeSubscription {
            context_id: context_id.clone(),
            subscription_id: subscription.subscription_id.clone(),
            namespace: subscription.namespace.clone(),
            event: subscription.event.clone(),
        };
        let mut updated = false;
        let mut count = 0;
        for (id, mut existing) in &mut subscriptions {
            if id.0 != extension_id {
                continue;
            }
            if existing.subscription_id == stored.subscription_id {
                *existing = stored.clone();
                updated = true;
                break;
            }
            count += 1;
        }
        if !updated {
            if count >= MAX_SUBSCRIPTIONS {
                fatals.write(BridgeFatalReply {
                    extension_id: extension_id.to_string(),
                    session_id,
                    error: ExtensionApiError::from((
                        "subscription_limit",
                        "extension bridge subscription limit reached",
                    )),
                });
                continue;
            }
            commands.spawn((
                Name::new("Extension bridge subscription"),
                crate::Id(extension_id.into()),
                stored,
            ));
        }
        resends.write(ResendPendingEvents {
            extension_id: extension_id.to_string(),
        });
        if !conformance_subscription {
            continue;
        }
        commands.trigger(ScheduleConformanceWake {
            extension_id: extension_id.to_string(),
        });
    }
}

fn unsubscribe(
    requests: Query<(Entity, &PendingUnsubscribe), Added<PendingUnsubscribe>>,
    model: Single<&ExtensionModel>,
    subscriptions: Query<(Entity, &crate::Id, &BridgeSubscription)>,
    mut commands: Commands,
) {
    for (entity, item) in &requests {
        commands.entity(entity).despawn();
        let Ok(caller) =
            ValidatedCaller::try_from((*model, item.extension_id.as_str(), &item.caller_context))
        else {
            continue;
        };
        let caller_context_id = match caller.0 {
            ExtensionCallerContext::ServiceWorker { context_id, .. }
            | ExtensionCallerContext::ExtensionPage { context_id, .. }
            | ExtensionCallerContext::ContentScript { context_id, .. } => context_id.as_str(),
        };
        for (sub_entity, id, subscription) in &subscriptions {
            if id.0 == item.extension_id
                && subscription.subscription_id == item.subscription_id
                && subscription.context_id == caller_context_id
            {
                commands.entity(sub_entity).despawn();
            }
        }
    }
}

fn acknowledge(
    requests: Query<(Entity, &PendingAck), Added<PendingAck>>,
    pending: Query<(Entity, &crate::Id, &PendingBridgeEvent)>,
    mut commands: Commands,
) {
    for (entity, item) in &requests {
        commands.entity(entity).despawn();
        for (pending_entity, id, event) in &pending {
            if id.0 == item.extension_id && event.sequence == item.sequence {
                commands.entity(pending_entity).despawn();
            }
        }
    }
}
