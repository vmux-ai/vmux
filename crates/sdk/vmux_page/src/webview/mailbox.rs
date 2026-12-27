use std::collections::HashMap;
use std::time::Instant;

use bevy_ecs::prelude::{Component, Entity, Message};
use vmux_ecs::channel::{AsyncChannel, ChannelSender};

use crate::LifecycleUpdate;

pub use ConsoleReceiver as PageConsoleReceiver;
pub use ConsoleSender as PageConsoleSender;
pub use ConsoleUpdate as PageConsoleUpdate;
pub use LifecycleBatch as PageLifecycleBatch;
pub use LifecycleBatchEnvelope as PageLifecycleBatchEnvelope;
pub use LifecycleEnvelope as PageLifecycleEnvelope;
pub use LifecycleKey as PageLifecycleKey;
pub use LifecycleReceiver as PageLifecycleReceiver;
pub use LifecycleSender as PageLifecycleSender;
pub use MetadataReceiver as PageMetadataReceiver;
pub use MetadataSender as PageMetadataSender;
pub use MetadataUpdate as PageMetadataUpdate;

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

pub struct MetadataUpdate {
    pub webview: Entity,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
    pub page_url: String,
    pub title: Option<String>,
    pub favicon: Option<String>,
}

pub struct CoalescedMetadata(pub Vec<MetadataUpdate>);

impl From<Vec<MetadataUpdate>> for CoalescedMetadata {
    fn from(raw: Vec<MetadataUpdate>) -> Self {
        let mut pending: HashMap<LifecycleKey, MetadataUpdate> = HashMap::new();
        for update in raw {
            let key = LifecycleKey {
                webview: update.webview,
                generation: update.generation,
                navigation_revision: update.navigation_revision,
                ipc_epoch: update.ipc_epoch,
            };
            if let Some(current) = pending.get_mut(&key) {
                current.page_url = update.page_url;
                if update.title.is_some() {
                    current.title = update.title;
                }
                if update.favicon.is_some() {
                    current.favicon = update.favicon;
                }
            } else {
                pending.insert(key, update);
            }
        }
        Self(pending.into_values().collect())
    }
}

#[derive(Component, Clone)]
pub struct MetadataSender(pub ChannelSender<MetadataUpdate>);

#[derive(Component)]
pub struct MetadataReceiver(pub AsyncChannel<MetadataUpdate>);

#[derive(Message)]
pub struct LifecycleEnvelope {
    pub at: Instant,
    pub webview: Entity,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
    pub update: LifecycleUpdate,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct LifecycleKey {
    pub webview: Entity,
    pub generation: u64,
    pub navigation_revision: u64,
    pub ipc_epoch: u64,
}

impl From<&LifecycleEnvelope> for LifecycleKey {
    fn from(envelope: &LifecycleEnvelope) -> Self {
        Self {
            webview: envelope.webview,
            generation: envelope.generation,
            navigation_revision: envelope.navigation_revision,
            ipc_epoch: envelope.ipc_epoch,
        }
    }
}

#[derive(Default)]
pub struct LifecycleBatch {
    pub document_observed_at: Option<Instant>,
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
pub struct LifecycleBatchEnvelope {
    pub key: LifecycleKey,
    pub batch: LifecycleBatch,
}

#[derive(Default)]
pub struct DrainedLifecycle {
    pub batches: Vec<(LifecycleKey, LifecycleBatch)>,
    pub semantic: Vec<LifecycleEnvelope>,
}

impl From<Vec<LifecycleEnvelope>> for DrainedLifecycle {
    fn from(raw: Vec<LifecycleEnvelope>) -> Self {
        let mut batches: HashMap<LifecycleKey, LifecycleBatch> = HashMap::new();
        let mut semantic = Vec::new();
        for envelope in raw {
            if matches!(
                envelope.update,
                LifecycleUpdate::Navigated(_)
                    | LifecycleUpdate::DropdownOpened
                    | LifecycleUpdate::PageInteracted
                    | LifecycleUpdate::HistoryRequested(_)
            ) {
                semantic.push(envelope);
                continue;
            }
            let batch = batches.entry(LifecycleKey::from(&envelope)).or_default();
            if matches!(
                envelope.update,
                LifecycleUpdate::Mounted | LifecycleUpdate::Remounted | LifecycleUpdate::Ready(_)
            ) {
                batch.document_observed_at = Some(
                    batch
                        .document_observed_at
                        .map_or(envelope.at, |previous| previous.max(envelope.at)),
                );
            }
            match envelope.update {
                LifecycleUpdate::Mounted => batch.mounts = batch.mounts.saturating_add(1),
                LifecycleUpdate::Ready(revision) => batch.ready = Some(revision),
                LifecycleUpdate::Remounted => batch.remounts = batch.remounts.saturating_add(1),
                LifecycleUpdate::Navigated(_) => {}
                LifecycleUpdate::FramePending => batch.frame_pending = Some(true),
                LifecycleUpdate::FrameDelivered(revision) => {
                    batch.frame_pending = Some(false);
                    batch.frame_delivered =
                        Some(batch.frame_delivered.unwrap_or_default().max(revision));
                }
                LifecycleUpdate::FrameApplied(revision) => {
                    batch.frames_applied = batch.frames_applied.saturating_add(1);
                    batch.frame_applied =
                        Some(batch.frame_applied.unwrap_or_default().max(revision));
                }
                LifecycleUpdate::FramePainted(revision) => {
                    batch.frame_painted =
                        Some(batch.frame_painted.unwrap_or_default().max(revision));
                }
                LifecycleUpdate::FrameFailed(revision) => {
                    batch.frame_pending = Some(false);
                    batch.frame_failed = Some(batch.frame_failed.unwrap_or_default().max(revision));
                }
                LifecycleUpdate::UiEventHandled => {
                    batch.ui_events = batch.ui_events.saturating_add(1);
                }
                LifecycleUpdate::HostEventDelivered => {
                    batch.host_events = batch.host_events.saturating_add(1);
                }
                LifecycleUpdate::ListenerRegistered => {
                    batch.listeners_added = batch.listeners_added.saturating_add(1);
                }
                LifecycleUpdate::ListenersCleared => {
                    batch.listeners_cleared = true;
                    batch.listeners_added = 0;
                }
                LifecycleUpdate::MeasurementStarted => {
                    batch.measurement_delta = batch.measurement_delta.saturating_add(1);
                }
                LifecycleUpdate::MeasurementFinished => {
                    batch.measurement_delta = batch.measurement_delta.saturating_sub(1);
                }
                LifecycleUpdate::MeasurementsCleared => {
                    batch.measurements_cleared = true;
                    batch.measurement_delta = 0;
                }
                LifecycleUpdate::DropdownOpened
                | LifecycleUpdate::PageInteracted
                | LifecycleUpdate::HistoryRequested(_) => {}
            }
        }
        Self {
            batches: batches.into_iter().collect(),
            semantic,
        }
    }
}

#[derive(Component, Clone)]
pub struct LifecycleSender(pub ChannelSender<LifecycleEnvelope>);

#[derive(Component)]
pub struct LifecycleReceiver(pub AsyncChannel<LifecycleEnvelope>);

pub struct ConsoleUpdate {
    pub webview: Entity,
    pub level: String,
    pub text: String,
}

#[derive(Component, Clone)]
pub struct ConsoleSender(pub ChannelSender<ConsoleUpdate>);

#[derive(Component)]
pub struct ConsoleReceiver(pub AsyncChannel<ConsoleUpdate>);
