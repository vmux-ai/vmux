use std::fmt::Write;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::browser::{BrowserWaitForRequest, BrowserWaitForResponse};
use vmux_contract::layout::surface::Browser;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};

use crate::page_backend::{
    PageAutomationSet, PageDocRevision, PageSnapshotCompleted, PageSnapshotDispatch,
};
use crate::scroll::PageInteractionTargets;
use crate::snapshot::LastSnapshotRefs;
use vmux_page::webview::dom_snapshot::{RawSnapshot, Snapshot};

struct PageWaitPollDeadline;

struct PageWaitTimeoutDeadline;

const POLL_INTERVAL: Duration = Duration::from_millis(150);
const WAIT_REQUEST_PREFIX: &str = "wait-";

pub(crate) struct PageWaitPlugin;

impl Plugin for PageWaitPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<PageWaitPollDeadline>::default(),
            DeadlinePlugin::<PageWaitTimeoutDeadline>::default(),
        ))
        .add_message::<BrowserWaitForRequest>()
        .add_message::<BrowserWaitForResponse>()
        .add_observer(on_poll_deadline)
        .add_observer(on_timeout_deadline)
        .add_systems(
            PostUpdate,
            (start, drive).chain().in_set(PageAutomationSet::Prepare),
        )
        .add_systems(
            PostUpdate,
            (observe, cancel_missing)
                .chain()
                .in_set(PageAutomationSet::Complete),
        );
    }
}

#[derive(Component)]
struct PageWaitOperation {
    request_id: PageWaitRequestId,
    webview: Entity,
    text: Option<String>,
    in_flight: bool,
    poll_due: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PageWaitRequestId([u8; 16]);

impl From<PageWaitRequestId> for String {
    fn from(id: PageWaitRequestId) -> Self {
        let mut out = String::with_capacity(WAIT_REQUEST_PREFIX.len() + 32);
        out.push_str(WAIT_REQUEST_PREFIX);
        for byte in id.0 {
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }
}

impl TryFrom<&str> for PageWaitRequestId {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let hex = value.strip_prefix(WAIT_REQUEST_PREFIX).ok_or(())?;
        if hex.len() != 32 || !hex.is_ascii() {
            return Err(());
        }
        let mut bytes = [0u8; 16];
        for (index, slot) in bytes.iter_mut().enumerate() {
            let pair = hex.get(index * 2..index * 2 + 2).ok_or(())?;
            *slot = u8::from_str_radix(pair, 16).map_err(|_| ())?;
        }
        Ok(Self(bytes))
    }
}

fn start(
    mut reader: PopulatedMessageReader<BrowserWaitForRequest>,
    targets: PageInteractionTargets,
    clock: Option<Res<Clock>>,
    mut writer: MessageWriter<BrowserWaitForResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            writer.write(BrowserWaitForResponse {
                request_id: request.request_id,
                result: Err("browser_wait_for: target page is unavailable".to_string()),
            });
            continue;
        };
        let timeout = Duration::from_millis(u64::from(request.timeout_ms.clamp(100, 30_000)));
        let mut spawned = commands.spawn(PageWaitOperation {
            request_id: PageWaitRequestId(request.request_id),
            webview,
            text: request.text.clone(),
            in_flight: false,
            poll_due: true,
        });
        if let Some(clock) = clock.as_deref() {
            spawned.insert(Deadline::<PageWaitTimeoutDeadline>::from((clock, timeout)));
        }
    }
}

fn drive(
    mut operations: Populated<&mut PageWaitOperation>,
    revisions: Query<&PageDocRevision>,
    mut dispatch: MessageWriter<PageSnapshotDispatch>,
) {
    for mut operation in &mut operations {
        if operation.in_flight || !operation.poll_due {
            continue;
        }
        let doc_revision = revisions
            .get(operation.webview)
            .copied()
            .unwrap_or_default();
        dispatch.write(PageSnapshotDispatch {
            request_id: String::from(operation.request_id),
            webview: operation.webview,
            doc_revision,
        });
        operation.in_flight = true;
        operation.poll_due = false;
    }
}

fn observe(
    mut reader: PopulatedMessageReader<PageSnapshotCompleted>,
    mut operations: Query<(Entity, &mut PageWaitOperation)>,
    revisions: Query<&PageDocRevision>,
    clock: Option<Res<Clock>>,
    mut writer: MessageWriter<BrowserWaitForResponse>,
    mut commands: Commands,
) {
    for completed in reader.read() {
        let Ok(request_id) = PageWaitRequestId::try_from(completed.request_id.as_str()) else {
            continue;
        };
        let Some((entity, mut operation)) = operations
            .iter_mut()
            .find(|(_, item)| item.request_id == request_id && item.webview == completed.webview)
        else {
            continue;
        };
        operation.in_flight = false;
        let current_revision = revisions
            .get(completed.webview)
            .copied()
            .unwrap_or_default();
        if current_revision != completed.doc_revision {
            if let Some(clock) = clock.as_deref() {
                commands
                    .entity(entity)
                    .insert(Deadline::<PageWaitPollDeadline>::from((
                        clock,
                        POLL_INTERVAL,
                    )));
            } else {
                operation.poll_due = true;
            }
            continue;
        }
        let parsed = completed
            .result
            .as_deref()
            .ok()
            .and_then(|json| serde_json::from_str::<RawSnapshot>(json).ok());
        if let Some(raw) = parsed {
            let snapshot = Snapshot::from(raw.clone());
            let matched = match operation.text.as_deref() {
                None => true,
                Some(needle) => {
                    let needle = needle.to_lowercase();
                    snapshot.title.to_lowercase().contains(&needle)
                        || snapshot.url.to_lowercase().contains(&needle)
                        || raw
                            .nodes
                            .iter()
                            .any(|node| node.text.to_lowercase().contains(&needle))
                        || snapshot.nodes.iter().any(|node| {
                            node.name.to_lowercase().contains(&needle)
                                || node
                                    .value
                                    .as_deref()
                                    .is_some_and(|value| value.to_lowercase().contains(&needle))
                        })
                }
            };
            if matched {
                let refs = snapshot
                    .nodes
                    .iter()
                    .map(|node| (node.reference, node.bbox))
                    .collect();
                let viewport = snapshot.viewport.as_ref().map(|vp| (vp.width, vp.height));
                commands
                    .entity(completed.webview)
                    .try_insert(LastSnapshotRefs {
                        refs,
                        viewport,
                        doc_revision: completed.doc_revision,
                    });
                writer.write(BrowserWaitForResponse {
                    request_id: request_id.0,
                    result: Ok(serde_json::to_string(&snapshot).unwrap_or_default()),
                });
                commands.entity(entity).despawn();
                continue;
            }
        } else if let Err(error) = &completed.result
            && error == "no page backend available"
        {
            writer.write(BrowserWaitForResponse {
                request_id: request_id.0,
                result: Err("browser_wait_for: no browser page backend available".to_string()),
            });
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(clock) = clock.as_deref() {
            commands
                .entity(entity)
                .insert(Deadline::<PageWaitPollDeadline>::from((
                    clock,
                    POLL_INTERVAL,
                )));
        } else {
            operation.poll_due = true;
        }
    }
}

fn on_poll_deadline(
    trigger: On<DeadlineReached<PageWaitPollDeadline>>,
    mut operations: Query<&mut PageWaitOperation>,
) {
    if let Ok(mut operation) = operations.get_mut(trigger.entity) {
        operation.poll_due = true;
    }
}

fn on_timeout_deadline(
    trigger: On<DeadlineReached<PageWaitTimeoutDeadline>>,
    operations: Query<&PageWaitOperation>,
    mut writer: MessageWriter<BrowserWaitForResponse>,
    mut commands: Commands,
) {
    let Ok(operation) = operations.get(trigger.entity) else {
        return;
    };
    let reason = match &operation.text {
        Some(text) => format!("browser_wait_for timed out waiting for \"{text}\""),
        None => "browser_wait_for timed out".to_string(),
    };
    writer.write(BrowserWaitForResponse {
        request_id: operation.request_id.0,
        result: Err(reason),
    });
    commands.entity(trigger.entity).despawn();
}

fn cancel_missing(
    operations: Populated<(Entity, &PageWaitOperation)>,
    browsers: Query<(), With<Browser>>,
    mut writer: MessageWriter<BrowserWaitForResponse>,
    mut commands: Commands,
) {
    for (entity, operation) in &operations {
        if browsers.contains(operation.webview) {
            continue;
        }
        writer.write(BrowserWaitForResponse {
            request_id: operation.request_id.0,
            result: Err("browser page closed before wait_for completed".to_string()),
        });
        commands.entity(entity).despawn();
    }
}
