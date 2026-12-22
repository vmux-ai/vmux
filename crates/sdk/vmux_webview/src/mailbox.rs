use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::{Component, Entity, Message};
use vmux_page::LifecycleUpdate;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct HostedPageLifecycle {
    pub mount_revision: u64,
    pub remount_revision: u64,
    pub navigation_revision: u64,
    pub frames_applied: u64,
    pub frame_revision_delivered: u64,
    pub frame_revision_applied: u64,
    pub frame_revision_painted: u64,
    pub frame_pending: bool,
    pub ui_events: u64,
    pub host_events: u64,
    pub hydration_frame_count: Option<u64>,
    pub listeners: usize,
    pub measurements: usize,
}

pub trait HostedPageLifecycleState {
    fn painted_after(&self, navigation_revision: u64) -> bool;
}

impl HostedPageLifecycleState for HostedPageLifecycle {
    fn painted_after(&self, navigation_revision: u64) -> bool {
        self.navigation_revision > navigation_revision
            && self.frame_revision_painted >= self.navigation_revision
    }
}

pub struct PageMetadataUpdate {
    pub webview: Entity,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
    pub page_url: String,
    pub title: Option<String>,
    pub favicon: Option<String>,
}

#[derive(Clone, Default)]
pub struct PageMetadataMailbox {
    pending: Arc<Mutex<HashMap<PageLifecycleKey, PageMetadataUpdate>>>,
}

impl PageMetadataMailbox {
    pub fn send(&self, update: PageMetadataUpdate) {
        let key = PageLifecycleKey {
            webview: update.webview,
            generation: update.generation,
            navigation_revision: update.navigation_revision,
            ipc_epoch: update.ipc_epoch,
        };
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

    pub fn drain_into(&self, updates: &mut Vec<PageMetadataUpdate>) {
        updates.clear();
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        updates.extend(pending.drain().map(|(_, update)| update));
    }
}

#[derive(Component, Clone)]
pub struct PageMetadataSender(pub PageMetadataMailbox);

#[derive(Component)]
pub struct PageMetadataReceiver(pub PageMetadataMailbox);

#[derive(Message)]
pub struct PageLifecycleEnvelope {
    pub at: std::time::Instant,
    pub webview: Entity,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
    pub update: LifecycleUpdate,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageLifecycleKey {
    pub webview: Entity,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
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
pub struct PageLifecycleBatch {
    pub document_observed_at: Option<std::time::Instant>,
    pub mounts: u64,
    pub ready: Option<u64>,
    pub remounts: u64,
    pub frame_pending: Option<bool>,
    pub frame_delivered: Option<u64>,
    pub frames_applied: u64,
    pub frame_applied: Option<u64>,
    pub frame_painted: Option<u64>,
    pub frame_failed: Option<u64>,
    pub ui_events: u64,
    pub host_events: u64,
    pub listeners_cleared: bool,
    pub listeners_added: usize,
    pub measurements_cleared: bool,
    pub measurement_delta: i64,
}

#[derive(Message)]
pub struct PageLifecycleBatchEnvelope {
    pub key: PageLifecycleKey,
    pub batch: PageLifecycleBatch,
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
pub struct PageLifecycleMailbox {
    pending: Arc<Mutex<PageLifecyclePending>>,
}

impl PageLifecycleMailbox {
    pub fn send(&self, envelope: PageLifecycleEnvelope) {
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

    pub fn drain_into(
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
pub struct PageLifecycleSender(pub PageLifecycleMailbox);

#[derive(Component)]
pub struct PageLifecycleReceiver(pub PageLifecycleMailbox);

pub struct PageConsoleUpdate {
    pub webview: Entity,
    pub level: String,
    pub text: String,
}

#[derive(Clone, Default)]
pub struct PageConsoleMailbox {
    pending: Arc<Mutex<VecDeque<PageConsoleUpdate>>>,
}

impl PageConsoleMailbox {
    const MAX_PENDING: usize = 256;

    pub fn send(&self, update: PageConsoleUpdate) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if pending.len() >= Self::MAX_PENDING {
            pending.pop_front();
        }
        pending.push_back(update);
    }

    pub fn drain_into(&self, out: &mut Vec<PageConsoleUpdate>) {
        out.clear();
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        out.extend(pending.drain(..));
    }
}

#[derive(Component, Clone)]
pub struct PageConsoleSender(pub PageConsoleMailbox);

#[derive(Component)]
pub struct PageConsoleReceiver(pub PageConsoleMailbox);
