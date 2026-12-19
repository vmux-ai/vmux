use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use crossbeam_channel::RecvTimeoutError;
use vmux_ecs::JobWake;

use crate::protocol::{ApiEvent, BridgeServerMessage, EventSubscribe, ExtensionCallerContext};

use super::super::bridge::{ExtensionBridge, ExtensionBridgeServer};
use super::super::method::ExtensionApiSet;
use super::super::model::ExtensionModel;
use super::caller::CallerContextCheck;
use super::ingress::BridgeSessionReply;
use super::{
    BridgeSubscription, CONFORMANCE_NAMESPACE, ConformanceWake, MAX_SUBSCRIPTIONS,
    MODEL_CHANGED_EVENT, PendingBridgeEvent,
};

pub(super) struct SubscribePlugin;

impl Plugin for SubscribePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (subscribe, unsubscribe, acknowledge).in_set(ExtensionApiSet::Handle),
        );
    }
}

#[derive(Component)]
pub(super) struct SubscribeRequest {
    pub(super) extension_id: String,
    pub(super) session_id: u64,
    pub(super) subscription: EventSubscribe,
}

#[derive(Component)]
pub(super) struct UnsubscribeRequest {
    pub(super) extension_id: String,
    pub(super) subscription_id: String,
    pub(super) caller_context: ExtensionCallerContext,
}

#[derive(Component)]
pub(super) struct AckRequest {
    pub(super) extension_id: String,
    pub(super) sequence: u64,
}

#[derive(Component)]
pub(super) struct ConformanceWakeScheduler {
    pub(super) delay: Duration,
    pub(super) scheduler: Option<crossbeam_channel::Sender<Instant>>,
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

pub(super) struct WakeSchedulerMut<'a>(pub(super) &'a mut ConformanceWakeScheduler);

impl WakeSchedulerMut<'_> {
    pub(super) fn schedule(&mut self, wake: Option<&JobWake>) -> Option<Instant> {
        let deadline = Instant::now() + self.0.delay;
        if self.0.scheduler.is_none() {
            let Some(wake) = wake else {
                bevy::log::warn!("extension conformance wake has no job wake");
                return None;
            };
            let (sender, receiver) = crossbeam_channel::unbounded();
            let wake = vmux_ecs::JobWakeOps(wake).waker();
            match std::thread::Builder::new()
                .name("extension-conformance-wake".into())
                .spawn(move || {
                    let mut deadlines = BinaryHeap::<Reverse<Instant>>::new();
                    loop {
                        let result = deadlines.peek().map_or_else(
                            || receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
                            |deadline| {
                                receiver.recv_timeout(
                                    deadline.0.saturating_duration_since(Instant::now()),
                                )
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
                    self.0.scheduler = Some(sender);
                    self.0.worker = Some(worker);
                }
                Err(error) => {
                    bevy::log::warn!(
                        "failed to start extension conformance wake scheduler: {error}"
                    );
                    return None;
                }
            }
        }
        let sender = self.0.scheduler.as_ref()?;
        if let Err(error) = sender.send(deadline) {
            self.0.scheduler = None;
            if let Some(worker) = self.0.worker.take() {
                let _ = worker.join();
            }
            bevy::log::warn!("failed to schedule extension conformance wake: {error}");
            return None;
        }
        Some(deadline)
    }
}

impl Drop for ConformanceWakeScheduler {
    fn drop(&mut self) {
        self.scheduler = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct PendingEventResend<'a>(&'a ExtensionBridgeServer);

impl PendingEventResend<'_> {
    fn resend(&self, extension_id: &str, pending: &Query<(&crate::Id, &PendingBridgeEvent)>) {
        let mut events: Vec<_> = pending
            .iter()
            .filter_map(|(id, event)| (id.0 == extension_id).then_some(event))
            .collect();
        events.sort_unstable_by_key(|event| event.sequence);
        for event in events {
            if let Err(error) = ExtensionBridge(self.0).send(
                extension_id,
                BridgeServerMessage::Event(ApiEvent::from(event)),
            ) {
                bevy::log::warn!("failed to resend extension bridge event: {error}");
                break;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn subscribe(
    requests: Query<(Entity, &SubscribeRequest), Added<SubscribeRequest>>,
    server: Option<Single<&ExtensionBridgeServer>>,
    model: Single<&ExtensionModel>,
    mut wake_timer: Option<Single<&mut ConformanceWakeScheduler>>,
    wake: Option<Res<JobWake>>,
    mut subscriptions: Query<(&crate::Id, &mut BridgeSubscription)>,
    pending: Query<(&crate::Id, &PendingBridgeEvent)>,
    wakes: Query<&crate::Id, With<ConformanceWake>>,
    mut commands: Commands,
) {
    let Some(server) = server else {
        return;
    };
    for (entity, item) in &requests {
        commands.entity(entity).despawn();
        let extension_id = item.extension_id.as_str();
        let session_id = item.session_id;
        let subscription = &item.subscription;
        let caller =
            match CallerContextCheck(&model).validate(extension_id, &subscription.caller_context) {
                Ok(caller) => caller,
                Err(error) => {
                    BridgeSessionReply(&server).send_fatal(
                        extension_id,
                        session_id,
                        &error.code,
                        &error.message,
                    );
                    continue;
                }
            };
        let conformance_subscription = subscription.namespace == CONFORMANCE_NAMESPACE
            && subscription.event == MODEL_CHANGED_EVENT
            && wake_timer.is_some()
            && ExtensionBridge(&server)
                .authorization(extension_id)
                .is_some_and(|authorization| authorization.conformance);
        let windows_subscription = subscription.namespace == "windows"
            && matches!(
                subscription.event.as_str(),
                "onCreated" | "onRemoved" | "onFocusChanged" | "onBoundsChanged"
            );
        if !conformance_subscription && !windows_subscription {
            BridgeSessionReply(&server).send_fatal(
                extension_id,
                session_id,
                "unsupported_event",
                "bridge event is not supported",
            );
            continue;
        }
        let stored = BridgeSubscription {
            context_id: caller.context_id().to_string(),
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
                BridgeSessionReply(&server).send_fatal(
                    extension_id,
                    session_id,
                    "subscription_limit",
                    "extension bridge subscription limit reached",
                );
                continue;
            }
            commands.spawn((
                Name::new("Extension bridge subscription"),
                crate::Id(extension_id.into()),
                stored,
            ));
        }
        PendingEventResend(&server).resend(extension_id, &pending);
        if !conformance_subscription || wakes.iter().any(|id| id.0 == extension_id) {
            continue;
        }
        if let Some(timer) = wake_timer.as_deref_mut()
            && let Some(deadline) = WakeSchedulerMut(timer).schedule(wake.as_deref())
        {
            commands.spawn((
                Name::new("Extension conformance wake"),
                crate::Id(extension_id.into()),
                ConformanceWake {
                    deadline: Some(deadline),
                },
            ));
        }
    }
}

fn unsubscribe(
    requests: Query<(Entity, &UnsubscribeRequest), Added<UnsubscribeRequest>>,
    model: Single<&ExtensionModel>,
    subscriptions: Query<(Entity, &crate::Id, &BridgeSubscription)>,
    mut commands: Commands,
) {
    for (entity, item) in &requests {
        commands.entity(entity).despawn();
        let Ok(caller) =
            CallerContextCheck(&model).validate(&item.extension_id, &item.caller_context)
        else {
            continue;
        };
        for (sub_entity, id, subscription) in &subscriptions {
            if id.0 == item.extension_id
                && subscription.subscription_id == item.subscription_id
                && subscription.context_id == caller.context_id()
            {
                commands.entity(sub_entity).despawn();
            }
        }
    }
}

fn acknowledge(
    requests: Query<(Entity, &AckRequest), Added<AckRequest>>,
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
