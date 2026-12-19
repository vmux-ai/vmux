use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use vmux_page::LifecycleUpdate;

pub(crate) struct PageMetadataUpdate {
    pub(crate) webview: Entity,
    pub(crate) generation: u64,
    pub(crate) navigation_revision: u64,
    pub(crate) ipc_epoch: u64,
    pub(crate) page_url: String,
    pub(crate) title: Option<String>,
    pub(crate) favicon: Option<String>,
}

#[derive(Clone, Default)]
pub(crate) struct PageMetadataMailbox {
    pending: Arc<Mutex<HashMap<(Entity, u64, u64, u64), PageMetadataUpdate>>>,
}

impl PageMetadataMailbox {
    pub(crate) fn send(&self, update: PageMetadataUpdate) {
        let key = (
            update.webview,
            update.generation,
            update.navigation_revision,
            update.ipc_epoch,
        );
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(current) = pending.get_mut(&key) {
            current.page_url = update.page_url;
            if update.title.is_some() {
                current.title = update.title;
            }
            if update.favicon.is_some() {
                current.favicon = update.favicon;
            }
            return;
        }
        pending.insert(key, update);
    }

    pub(crate) fn drain_into(&self, updates: &mut Vec<PageMetadataUpdate>) {
        updates.clear();
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        updates.extend(pending.drain().map(|(_, update)| update));
    }
}

#[derive(Component, Clone)]
pub(crate) struct PageMetadataSender(pub(crate) PageMetadataMailbox);

#[derive(Component)]
pub(crate) struct PageMetadataReceiver(pub(crate) PageMetadataMailbox);

#[derive(Message)]
pub(crate) struct PageLifecycleEnvelope {
    pub(crate) at: std::time::Instant,
    pub(crate) webview: Entity,
    pub(crate) generation: u64,
    pub(crate) navigation_revision: u64,
    pub(crate) ipc_epoch: u64,
    pub(crate) update: LifecycleUpdate,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct PageLifecycleKey {
    pub(crate) webview: Entity,
    pub(crate) generation: u64,
    pub(crate) navigation_revision: u64,
    pub(crate) ipc_epoch: u64,
}

impl From<&PageLifecycleEnvelope> for PageLifecycleKey {
    fn from(envelope: &PageLifecycleEnvelope) -> Self {
        Self {
            webview: envelope.webview,
            generation: envelope.generation,
            navigation_revision: envelope.navigation_revision,
            ipc_epoch: envelope.ipc_epoch,
        }
    }
}

#[derive(Default)]
pub(crate) struct PageLifecycleBatch {
    pub(crate) document_observed_at: Option<std::time::Instant>,
    pub(crate) mounts: u64,
    pub(crate) ready: Option<u64>,
    pub(crate) remounts: u64,
    pub(crate) frame_pending: Option<bool>,
    pub(crate) frame_delivered: Option<u64>,
    pub(crate) frames_applied: u64,
    pub(crate) frame_applied: Option<u64>,
    pub(crate) frame_painted: Option<u64>,
    pub(crate) frame_failed: Option<u64>,
    pub(crate) ui_events: u64,
    pub(crate) host_events: u64,
    pub(crate) listeners_cleared: bool,
    pub(crate) listeners_added: usize,
    pub(crate) measurements_cleared: bool,
    pub(crate) measurement_delta: i64,
}

#[derive(Message)]
pub(crate) struct PageLifecycleBatchEnvelope {
    pub(crate) key: PageLifecycleKey,
    pub(crate) batch: PageLifecycleBatch,
}

impl PageLifecycleBatch {
    fn record(&mut self, update: LifecycleUpdate, at: std::time::Instant) {
        if matches!(
            update,
            LifecycleUpdate::Mounted | LifecycleUpdate::Remounted | LifecycleUpdate::Ready(_)
        ) {
            self.document_observed_at = Some(
                self.document_observed_at
                    .map_or(at, |previous| previous.max(at)),
            );
        }
        match update {
            LifecycleUpdate::Mounted => self.mounts = self.mounts.saturating_add(1),
            LifecycleUpdate::Ready(revision) => self.ready = Some(revision),
            LifecycleUpdate::Remounted => self.remounts = self.remounts.saturating_add(1),
            LifecycleUpdate::Navigated(_) => {}
            LifecycleUpdate::FramePending => self.frame_pending = Some(true),
            LifecycleUpdate::FrameDelivered(revision) => {
                self.frame_pending = Some(false);
                self.frame_delivered = Some(self.frame_delivered.unwrap_or_default().max(revision));
            }
            LifecycleUpdate::FrameApplied(revision) => {
                self.frames_applied = self.frames_applied.saturating_add(1);
                self.frame_applied = Some(self.frame_applied.unwrap_or_default().max(revision));
            }
            LifecycleUpdate::FramePainted(revision) => {
                self.frame_painted = Some(self.frame_painted.unwrap_or_default().max(revision));
            }
            LifecycleUpdate::FrameFailed(revision) => {
                self.frame_pending = Some(false);
                self.frame_failed = Some(self.frame_failed.unwrap_or_default().max(revision));
            }
            LifecycleUpdate::UiEventHandled => {
                self.ui_events = self.ui_events.saturating_add(1);
            }
            LifecycleUpdate::HostEventDelivered => {
                self.host_events = self.host_events.saturating_add(1);
            }
            LifecycleUpdate::ListenerRegistered => {
                self.listeners_added = self.listeners_added.saturating_add(1);
            }
            LifecycleUpdate::ListenersCleared => {
                self.listeners_cleared = true;
                self.listeners_added = 0;
            }
            LifecycleUpdate::MeasurementStarted => {
                self.measurement_delta = self.measurement_delta.saturating_add(1);
            }
            LifecycleUpdate::MeasurementFinished => {
                self.measurement_delta = self.measurement_delta.saturating_sub(1);
            }
            LifecycleUpdate::MeasurementsCleared => {
                self.measurements_cleared = true;
                self.measurement_delta = 0;
            }
            LifecycleUpdate::DropdownOpened
            | LifecycleUpdate::PageInteracted
            | LifecycleUpdate::HistoryRequested(_) => {}
        }
    }
}

#[derive(Default)]
struct PageLifecyclePending {
    batches: HashMap<PageLifecycleKey, PageLifecycleBatch>,
    semantic: VecDeque<PageLifecycleEnvelope>,
}

#[derive(Clone, Default)]
pub(crate) struct PageLifecycleMailbox {
    pending: Arc<Mutex<PageLifecyclePending>>,
}

impl PageLifecycleMailbox {
    pub(crate) fn send(&self, envelope: PageLifecycleEnvelope) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if matches!(
            envelope.update,
            LifecycleUpdate::Navigated(_)
                | LifecycleUpdate::DropdownOpened
                | LifecycleUpdate::PageInteracted
                | LifecycleUpdate::HistoryRequested(_)
        ) {
            pending.semantic.push_back(envelope);
            return;
        }
        pending
            .batches
            .entry(PageLifecycleKey::from(&envelope))
            .or_default()
            .record(envelope.update, envelope.at);
    }

    pub(crate) fn drain_into(
        &self,
        batches: &mut Vec<(PageLifecycleKey, PageLifecycleBatch)>,
        semantic: &mut Vec<PageLifecycleEnvelope>,
    ) {
        batches.clear();
        semantic.clear();
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        batches.extend(pending.batches.drain());
        semantic.extend(pending.semantic.drain(..));
    }
}

#[derive(Component, Clone)]
pub(crate) struct PageLifecycleSender(pub(crate) PageLifecycleMailbox);

#[derive(Component)]
pub(crate) struct PageLifecycleReceiver(pub(crate) PageLifecycleMailbox);

pub(crate) struct PageConsoleUpdate {
    pub(crate) webview: Entity,
    pub(crate) level: String,
    pub(crate) text: String,
}

#[derive(Clone, Default)]
pub(crate) struct PageConsoleMailbox {
    pending: Arc<Mutex<VecDeque<PageConsoleUpdate>>>,
}

impl PageConsoleMailbox {
    const MAX_PENDING: usize = 256;

    pub(crate) fn send(&self, update: PageConsoleUpdate) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if pending.len() >= Self::MAX_PENDING {
            pending.pop_front();
        }
        pending.push_back(update);
    }

    pub(crate) fn drain_into(&self, out: &mut Vec<PageConsoleUpdate>) {
        out.clear();
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        out.extend(pending.drain(..));
    }
}

#[derive(Component, Clone)]
pub(crate) struct PageConsoleSender(pub(crate) PageConsoleMailbox);

#[derive(Component)]
pub(crate) struct PageConsoleReceiver(pub(crate) PageConsoleMailbox);
