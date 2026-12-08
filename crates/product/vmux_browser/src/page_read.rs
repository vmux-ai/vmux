use std::fmt::Write;
use std::time::Duration;

use bevy::prelude::*;
use bevy_cef::prelude::{Browsers, SnapshotResult};
use vmux_api::protocol::{AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_layout::Browser;

use crate::dom_snapshot::{PageDigest, RawSnapshot};
use crate::snapshot::BrowserTarget;

struct PageReadDeadline;

const PAGE_READ_STEP_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct PageReadPlugin;

impl Plugin for PageReadPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<PageReadDeadline>::default())
            .add_message::<PageReadRequest>()
            .add_message::<ServiceRequest>()
            .add_observer(on_timeout)
            .add_systems(
                Update,
                (start, step, cancel_missing)
                    .chain()
                    .after(crate::BrowserSystemSet::Scroll)
                    .after(vmux_command::WriteCommandRequests),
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
    max_steps: u8,
    step: u8,
    initial_scroll_y: Option<i32>,
    last_scroll_y: Option<i32>,
    digest: PageDigest,
}

struct PageReadRequestId([u8; 16]);

impl PageReadRequestId {
    const PREFIX: &'static str = "read-";

    fn encode(&self) -> String {
        let mut out = String::with_capacity(Self::PREFIX.len() + 32);
        out.push_str(Self::PREFIX);
        for byte in self.0 {
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }

    fn decode(value: &str) -> Option<[u8; 16]> {
        let hex = value.strip_prefix(Self::PREFIX)?;
        if hex.len() != 32 || !hex.is_ascii() {
            return None;
        }
        let mut bytes = [0u8; 16];
        for (index, slot) in bytes.iter_mut().enumerate() {
            *slot = u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok()?;
        }
        Some(bytes)
    }
}

struct PageReadOperationOps<'a>(&'a PageReadOperation);

impl PageReadOperationOps<'_> {
    fn next_scroll_delta(&self, raw: &RawSnapshot) -> Option<i32> {
        if self.0.step + 1 >= self.0.max_steps {
            return None;
        }
        let viewport = raw.viewport.as_ref()?;
        if viewport.height <= 0
            || viewport.scroll_y.saturating_add(viewport.height) >= viewport.page_height
        {
            return None;
        }
        if self.0.last_scroll_y == Some(viewport.scroll_y) {
            return None;
        }
        let delta = ((viewport.height as f32) * 0.85).round() as i32;
        Some(delta.max(200))
    }
}

fn start(
    mut reader: MessageReader<PageReadRequest>,
    cef_browsers: NonSend<Browsers>,
    targets: BrowserTarget,
    clock: Option<Res<Clock>>,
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
        let encoded = PageReadRequestId(request.request_id).encode();
        if !cef_browsers.request_snapshot(&webview, &encoded) {
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(
                    AgentRequestId(request.request_id),
                    Err("browser snapshot request failed".to_string()),
                ),
            )));
            continue;
        }
        let mut spawned = commands.spawn(PageReadOperation {
            request_id: request.request_id,
            webview,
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

fn step(
    mut reader: MessageReader<SnapshotResult>,
    mut operations: Query<(Entity, &mut PageReadOperation)>,
    cef_browsers: NonSend<Browsers>,
    clock: Option<Res<Clock>>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for result in reader.read() {
        let Some(request_id) = PageReadRequestId::decode(&result.request_id) else {
            continue;
        };
        let Some((entity, mut operation)) = operations
            .iter_mut()
            .find(|(_, item)| item.request_id == request_id && item.webview == result.webview)
        else {
            continue;
        };
        let parsed = serde_json::from_str::<RawSnapshot>(&result.json);
        let Ok(raw) = parsed else {
            let message = format!("page read parse error: {}", parsed.unwrap_err());
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(AgentRequestId(request_id), Err(message)),
            )));
            commands.entity(entity).despawn();
            continue;
        };
        if operation.initial_scroll_y.is_none() {
            operation.initial_scroll_y = raw.viewport.as_ref().map(|vp| vp.scroll_y);
        }
        operation.digest.merge_snapshot(&raw);
        if let Some(delta) = PageReadOperationOps(&operation).next_scroll_delta(&raw) {
            operation.last_scroll_y = raw.viewport.as_ref().map(|vp| vp.scroll_y);
            operation.step = operation.step.saturating_add(1);
            cef_browsers.execute_js(&operation.webview, &format!("window.scrollBy(0,{delta})"));
            let encoded = PageReadRequestId(request_id).encode();
            if cef_browsers.request_snapshot(&operation.webview, &encoded) {
                if let Some(clock) = clock.as_deref() {
                    commands
                        .entity(entity)
                        .insert(Deadline::<PageReadDeadline>::after(
                            clock,
                            PAGE_READ_STEP_TIMEOUT,
                        ));
                }
                continue;
            }
        }
        if operation.step > 0
            && let Some(origin_y) = operation.initial_scroll_y
        {
            cef_browsers.execute_js(
                &operation.webview,
                &format!("window.scrollTo(0,{origin_y})"),
            );
        }
        let body = serde_json::to_string(&operation.digest).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(AgentRequestId(request_id), body),
        )));
        commands.entity(entity).despawn();
    }
}

fn on_timeout(
    trigger: On<DeadlineReached<PageReadDeadline>>,
    operations: Query<&PageReadOperation>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Ok(operation) = operations.get(trigger.entity) else {
        return;
    };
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
    use crate::dom_snapshot::{RawDomNode, RawViewport};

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
        let encoded = PageReadRequestId(id).encode();
        assert!(encoded.starts_with("read-"));
        assert_eq!(PageReadRequestId::decode(&encoded), Some(id));
        assert_eq!(
            PageReadRequestId::decode("abababababababababababababababab"),
            None
        );
    }
}
