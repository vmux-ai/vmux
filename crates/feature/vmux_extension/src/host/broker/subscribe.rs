use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use crossbeam_channel::RecvTimeoutError;

use crate::protocol::EventSubscribe;

use super::super::bridge::ExtensionBridgeServer;
use super::super::model::ExtensionModel;
use super::{BridgeOrder, BridgeSubscription, BrokerRecords};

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

impl ConformanceWakeScheduler {
    pub(super) fn schedule(&mut self, proxy: Option<&EventLoopProxyWrapper>) -> Option<Instant> {
        let deadline = Instant::now() + self.delay;
        if self.scheduler.is_none() {
            let Some(proxy) = proxy else {
                bevy::log::warn!("extension conformance wake has no event-loop proxy");
                return None;
            };
            let (sender, receiver) = crossbeam_channel::unbounded();
            let proxy = (**proxy).clone();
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
                                let _ = proxy.send_event(WinitUserEvent::WakeUp);
                            }
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                }) {
                Ok(worker) => {
                    self.scheduler = Some(sender);
                    self.worker = Some(worker);
                }
                Err(error) => {
                    bevy::log::warn!(
                        "failed to start extension conformance wake scheduler: {error}"
                    );
                    return None;
                }
            }
        }
        let sender = self.scheduler.as_ref()?;
        if let Err(error) = sender.send(deadline) {
            self.scheduler = None;
            if let Some(worker) = self.worker.take() {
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

impl BrokerRecords<'_, '_> {
    pub(super) fn handle_subscribe(
        &mut self,
        server: &ExtensionBridgeServer,
        session: (&str, u64),
        subscription: EventSubscribe,
        model: &ExtensionModel,
        wake_timer: Option<&mut ConformanceWakeScheduler>,
        proxy: Option<&EventLoopProxyWrapper>,
    ) {
        let (extension_id, session_id) = session;
        let caller = match Self::validate_caller_context(
            extension_id,
            &subscription.caller_context,
            model,
        ) {
            Ok(caller) => caller,
            Err(error) => {
                Self::send_fatal_to_session(
                    server,
                    extension_id,
                    session_id,
                    &error.code,
                    &error.message,
                );
                return;
            }
        };
        let conformance_subscription = subscription.namespace == BridgeOrder::CONFORMANCE_NAMESPACE
            && subscription.event == BridgeOrder::MODEL_CHANGED_EVENT
            && wake_timer.is_some()
            && server
                .authorization(extension_id)
                .is_some_and(|authorization| authorization.conformance);
        let windows_subscription = subscription.namespace == "windows"
            && matches!(
                subscription.event.as_str(),
                "onCreated" | "onRemoved" | "onFocusChanged" | "onBoundsChanged"
            );
        if !conformance_subscription && !windows_subscription {
            Self::send_fatal_to_session(
                server,
                extension_id,
                session_id,
                "unsupported_event",
                "bridge event is not supported",
            );
            return;
        }
        let stored = BridgeSubscription {
            context_id: caller.context_id().to_string(),
            subscription_id: subscription.subscription_id,
            namespace: subscription.namespace,
            event: subscription.event,
        };
        if let Err(error) = self.upsert_subscription(extension_id, stored) {
            Self::send_fatal_to_session(
                server,
                extension_id,
                session_id,
                &error.code,
                &error.message,
            );
            return;
        }
        self.resend_pending(server, extension_id);
        if !conformance_subscription || self.has_wake(extension_id) {
            return;
        }
        if let Some(timer) = wake_timer
            && let Some(deadline) = timer.schedule(proxy)
        {
            self.spawn_wake(extension_id, deadline);
        }
    }
}
