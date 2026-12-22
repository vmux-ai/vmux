use std::fmt::Write;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::protocol::{AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_layout::Browser;

use crate::page_backend::{
    PageAutomationSet, PageDocRevision, PageScriptDispatch, PageSnapshotCompleted,
    PageSnapshotDispatch,
};
use crate::snapshot::BrowserTarget;
use vmux_webview::dom_snapshot::{PageDigest, RawSnapshot};
use vmux_webview::scripts::ScrollScript;

struct PageReadDeadline;

const PAGE_READ_STEP_TIMEOUT: Duration = Duration::from_secs(10);
const READ_REQUEST_PREFIX: &str = "read-";

pub(crate) struct PageReadPlugin;

impl Plugin for PageReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<PageReadDeadline>::default())
            .add_message::<PageReadRequest>()
            .add_message::<ServiceRequest>()
            .add_observer(on_timeout)
            .add_systems(PostUpdate, start.in_set(PageAutomationSet::Prepare))
            .add_systems(
                PostUpdate,
                (step, cancel_missing)
                    .chain()
                    .in_set(PageAutomationSet::Complete),
            );
    }
}

#[derive(Message, Clone, Debug)]
pub(crate) struct PageReadRequest {
    pub request_id: [u8; 16],
    pub pane: Option<String>,
    pub max_steps: u8,
}

#[derive(Component)]
struct PageReadOperation {
    request_id: [u8; 16],
    webview: Entity,
    doc_revision: PageDocRevision,
    max_steps: u8,
    step: u8,
    initial_scroll_y: Option<i32>,
    last_scroll_y: Option<i32>,
    digest: PageDigest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageReadRequestId([u8; 16]);

impl From<PageReadRequestId> for String {
    fn from(id: PageReadRequestId) -> Self {
        let mut out = String::with_capacity(READ_REQUEST_PREFIX.len() + 32);
        out.push_str(READ_REQUEST_PREFIX);
        for byte in id.0 {
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }
}

impl TryFrom<&str> for PageReadRequestId {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let hex = value.strip_prefix(READ_REQUEST_PREFIX).ok_or(())?;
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

trait ReadScrollStep {
    fn next_scroll_delta(&self, raw: &RawSnapshot) -> Option<i32>;
}

impl ReadScrollStep for PageReadOperation {
    fn next_scroll_delta(&self, raw: &RawSnapshot) -> Option<i32> {
        if self.step + 1 >= self.max_steps {
            return None;
        }
        let viewport = raw.viewport.as_ref()?;
        if viewport.height <= 0
            || viewport.scroll_y.saturating_add(viewport.height) >= viewport.page_height
        {
            return None;
        }
        if self.last_scroll_y == Some(viewport.scroll_y) {
            return None;
        }
        let delta = ((viewport.height as f32) * 0.85).round() as i32;
        Some(delta.max(200))
    }
}

fn start(
    mut reader: MessageReader<PageReadRequest>,
    targets: BrowserTarget,
    revisions: Query<&PageDocRevision>,
    clock: Option<Res<Clock>>,
    mut dispatch: MessageWriter<PageSnapshotDispatch>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(
                    AgentRequestId(request.request_id),
                    Err("browser page target is unavailable".to_string()),
                ),
            )));
            continue;
        };
        let doc_revision = revisions.get(webview).copied().unwrap_or_default();
        dispatch.write(PageSnapshotDispatch {
            request_id: String::from(PageReadRequestId(request.request_id)),
            webview,
            doc_revision,
        });
        let mut spawned = commands.spawn(PageReadOperation {
            request_id: request.request_id,
            webview,
            doc_revision,
            max_steps: request.max_steps.clamp(1, 20),
            step: 0,
            initial_scroll_y: None,
            last_scroll_y: None,
            digest: PageDigest::default(),
        });
        if let Some(clock) = clock.as_deref() {
            spawned.insert(Deadline::<PageReadDeadline>::after(
                clock,
                PAGE_READ_STEP_TIMEOUT,
            ));
        }
    }
}

#[derive(SystemParam)]
struct PageReadResponder<'w, 's> {
    scripts: MessageWriter<'w, PageScriptDispatch>,
    service_requests: MessageWriter<'w, ServiceRequest>,
    commands: Commands<'w, 's>,
}

impl PageReadResponder<'_, '_> {
    fn restore_scroll(&mut self, operation: &PageReadOperation) {
        if operation.step > 0
            && let Some(origin_y) = operation.initial_scroll_y
        {
            self.scripts.write(PageScriptDispatch {
                webview: operation.webview,
                script: format!("window.scrollTo(0,{origin_y})"),
            });
        }
    }

    fn finish(&mut self, entity: Entity, request_id: [u8; 16], result: Result<String, String>) {
        self.service_requests
            .write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(AgentRequestId(request_id), result),
            )));
        self.commands.entity(entity).despawn();
    }
}

#[allow(clippy::too_many_arguments)]
fn step(
    mut reader: MessageReader<PageSnapshotCompleted>,
    mut operations: Query<(Entity, &mut PageReadOperation)>,
    revisions: Query<&PageDocRevision>,
    clock: Option<Res<Clock>>,
    mut dispatch: MessageWriter<PageSnapshotDispatch>,
    mut responder: PageReadResponder,
) {
    for completed in reader.read() {
        let Ok(PageReadRequestId(request_id)) =
            PageReadRequestId::try_from(completed.request_id.as_str())
        else {
            continue;
        };
        let Some((entity, mut operation)) = operations
            .iter_mut()
            .find(|(_, item)| item.request_id == request_id && item.webview == completed.webview)
        else {
            continue;
        };
        let current_revision = revisions
            .get(operation.webview)
            .copied()
            .unwrap_or_default();
        if current_revision != operation.doc_revision
            || completed.doc_revision != operation.doc_revision
        {
            responder.finish(
                entity,
                request_id,
                Err("page navigated before page read completed".to_string()),
            );
            continue;
        }
        let raw = match &completed.result {
            Ok(json) => match serde_json::from_str::<RawSnapshot>(json) {
                Ok(raw) => raw,
                Err(error) => {
                    responder.restore_scroll(&operation);
                    responder.finish(
                        entity,
                        request_id,
                        Err(format!("page read parse error: {error}")),
                    );
                    continue;
                }
            },
            Err(error) => {
                responder.restore_scroll(&operation);
                let message = if error == "no page backend available" {
                    "browser snapshot request failed".to_string()
                } else {
                    error.clone()
                };
                responder.finish(entity, request_id, Err(message));
                continue;
            }
        };
        if operation.initial_scroll_y.is_none() {
            operation.initial_scroll_y = raw.viewport.as_ref().map(|vp| vp.scroll_y);
        }
        operation.digest.merge_snapshot(&raw);
        if let Some(delta) = operation.next_scroll_delta(&raw) {
            operation.last_scroll_y = raw.viewport.as_ref().map(|vp| vp.scroll_y);
            operation.step = operation.step.saturating_add(1);
            responder.scripts.write(PageScriptDispatch {
                webview: operation.webview,
                script: String::from(ScrollScript {
                    to: None,
                    delta: Some(delta),
                    anchor: None,
                }),
            });
            dispatch.write(PageSnapshotDispatch {
                request_id: String::from(PageReadRequestId(request_id)),
                webview: operation.webview,
                doc_revision: operation.doc_revision,
            });
            if let Some(clock) = clock.as_deref() {
                responder
                    .commands
                    .entity(entity)
                    .insert(Deadline::<PageReadDeadline>::after(
                        clock,
                        PAGE_READ_STEP_TIMEOUT,
                    ));
            }
            continue;
        }
        responder.restore_scroll(&operation);
        let body = serde_json::to_string(&operation.digest).map_err(|error| error.to_string());
        responder.finish(entity, request_id, body);
    }
}

fn on_timeout(
    trigger: On<DeadlineReached<PageReadDeadline>>,
    operations: Query<&PageReadOperation>,
    revisions: Query<&PageDocRevision>,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Ok(operation) = operations.get(trigger.entity) else {
        return;
    };
    let same_doc = revisions
        .get(operation.webview)
        .copied()
        .unwrap_or_default()
        == operation.doc_revision;
    if same_doc
        && operation.step > 0
        && let Some(origin_y) = operation.initial_scroll_y
    {
        scripts.write(PageScriptDispatch {
            webview: operation.webview,
            script: format!("window.scrollTo(0,{origin_y})"),
        });
    }
    let result = if operation.digest.steps_captured > 0 {
        serde_json::to_string(&operation.digest).map_err(|error| error.to_string())
    } else {
        Err("browser page read timed out".to_string())
    };
    service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
        AgentQueryResult::text(AgentRequestId(operation.request_id), result),
    )));
    commands.entity(trigger.entity).despawn();
}

fn cancel_missing(
    operations: Query<(Entity, &PageReadOperation)>,
    browsers: Query<(), With<Browser>>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for (entity, operation) in &operations {
        if browsers.contains(operation.webview) {
            continue;
        }
        let result = if operation.digest.steps_captured > 0 {
            serde_json::to_string(&operation.digest).map_err(|error| error.to_string())
        } else {
            Err("browser page closed before page read completed".to_string())
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(AgentRequestId(operation.request_id), result),
        )));
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_webview::dom_snapshot::{RawDomNode, RawViewport};

    fn node(tag: &str, text: &str, attrs: Vec<(&str, &str)>) -> RawDomNode {
        RawDomNode {
            tag: tag.to_owned(),
            text: text.to_owned(),
            value: String::new(),
            attrs: attrs
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            bounds: [0, 0, 400, 40],
        }
    }

    #[test]
    fn page_digest_merges_multi_pass_snapshots_and_deduplicates_references() {
        let mut digest = PageDigest::default();
        let pass_one = RawSnapshot {
            url: "https://example.com/guide".into(),
            title: "Guide".into(),
            viewport: Some(RawViewport {
                scroll_x: 0,
                scroll_y: 0,
                width: 1200,
                height: 800,
                page_width: 1200,
                page_height: 1600,
            }),
            nodes: vec![
                node("h1", "Getting Started", vec![]),
                node(
                    "p",
                    "First paragraph explaining core concepts clearly.",
                    vec![],
                ),
                node("a", "Docs", vec![("href", "https://example.com/docs")]),
            ],
            truncated: false,
        };
        let pass_two = RawSnapshot {
            url: "https://example.com/guide".into(),
            title: "Guide".into(),
            viewport: Some(RawViewport {
                scroll_x: 0,
                scroll_y: 800,
                width: 1200,
                height: 800,
                page_width: 1200,
                page_height: 1600,
            }),
            nodes: vec![
                node("h1", "Getting Started", vec![]),
                node("h2", "References", vec![]),
                node(
                    "p",
                    "First paragraph explaining core concepts clearly.",
                    vec![],
                ),
                node(
                    "p",
                    "Second paragraph detailing architecture and workflows.",
                    vec![],
                ),
                node("a", "Docs", vec![("href", "https://example.com/docs")]),
                node(
                    "a",
                    "GitHub",
                    vec![("href", "https://github.com/vmux-ai/vmux")],
                ),
            ],
            truncated: false,
        };

        digest.merge_snapshot(&pass_one);
        assert_eq!(digest.coverage_pct, 50);
        digest.merge_snapshot(&pass_two);
        assert_eq!(digest.steps_captured, 2);
        assert_eq!(digest.coverage_pct, 100);
        assert_eq!(digest.headings.len(), 2);
        assert_eq!(digest.sections.len(), 2);
        assert_eq!(digest.references.len(), 2);
        assert_eq!(digest.references[0].reference, 1);
        assert_eq!(digest.references[1].href, "https://github.com/vmux-ai/vmux");
    }

    #[test]
    fn encodes_and_decodes_prefixed_page_read_request_ids() {
        let id = [0xAB; 16];
        let encoded = String::from(PageReadRequestId(id));
        assert!(encoded.starts_with("read-"));
        assert_eq!(
            PageReadRequestId::try_from(encoded.as_str()),
            Ok(PageReadRequestId(id))
        );
        assert_eq!(
            PageReadRequestId::try_from("abababababababababababababababab"),
            Err(())
        );
    }
}
