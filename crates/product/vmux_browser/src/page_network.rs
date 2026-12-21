use bevy::prelude::*;
use vmux_ecs::browser::{BrowserNetworkRequestsRequest, BrowserNetworkRequestsResponse};

use crate::page_backend::{
    PageAutomationSet, PageNetworkBuffer, PageNetworkEntry, PageNetworkRecorded,
};
use crate::snapshot::BrowserTarget;

const MAX_NETWORK_ENTRIES: usize = 200;

pub(crate) struct PageNetworkPlugin;

impl Plugin for PageNetworkPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BrowserNetworkRequestsRequest>()
            .add_message::<BrowserNetworkRequestsResponse>()
            .add_systems(
                PostUpdate,
                (record, query).chain().in_set(PageAutomationSet::Complete),
            );
    }
}

fn record(
    mut reader: MessageReader<PageNetworkRecorded>,
    mut buffers: Query<&mut PageNetworkBuffer>,
    mut commands: Commands,
) {
    let mut created: std::collections::HashMap<Entity, PageNetworkBuffer> =
        std::collections::HashMap::new();
    for event in reader.read() {
        let entry = PageNetworkEntry {
            url: event.url.clone(),
            method: event.method.clone(),
            resource_type: event.resource_type.clone(),
            status: event.status,
            status_text: event.status_text.clone(),
            bytes: event.bytes,
            failed: event.failed,
        };
        if let Ok(mut buffer) = buffers.get_mut(event.webview) {
            if buffer.entries.len() >= MAX_NETWORK_ENTRIES {
                buffer.entries.pop_front();
            }
            buffer.entries.push_back(entry);
        } else {
            let buffer = created.entry(event.webview).or_default();
            if buffer.entries.len() >= MAX_NETWORK_ENTRIES {
                buffer.entries.pop_front();
            }
            buffer.entries.push_back(entry);
        }
    }
    for (webview, buffer) in created {
        commands.entity(webview).try_insert(buffer);
    }
}

fn query(
    mut reader: MessageReader<BrowserNetworkRequestsRequest>,
    targets: BrowserTarget,
    mut buffers: Query<&mut PageNetworkBuffer>,
    metadata_q: Query<(Option<&vmux_ecs::PageMetadata>, Option<&ChildOf>)>,
    stack_meta_q: Query<&vmux_ecs::PageMetadata>,
    mut writer: MessageWriter<BrowserNetworkRequestsResponse>,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
            writer.write(BrowserNetworkRequestsResponse {
                request_id: request.request_id,
                result: Err("browser_network_requests: target page is unavailable".to_string()),
            });
            continue;
        };
        let url = metadata_q
            .get(webview)
            .ok()
            .and_then(|(own, parent)| own.or_else(|| stack_meta_q.get(parent?.parent()).ok()))
            .map(|meta| meta.url.as_str())
            .unwrap_or_default();
        let kind_filter = request
            .resource_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let requests: Vec<PageNetworkEntry> = match buffers.get_mut(webview) {
            Ok(mut buffer) => {
                let matched: Vec<PageNetworkEntry> = buffer
                    .entries
                    .iter()
                    .filter(|entry| {
                        (!request.failed_only || entry.failed)
                            && kind_filter
                                .is_none_or(|kind| entry.resource_type.eq_ignore_ascii_case(kind))
                    })
                    .cloned()
                    .collect();
                if request.clear {
                    buffer.entries.clear();
                }
                matched
            }
            Err(_) => Vec::new(),
        };
        let body = serde_json::json!({
            "url": url,
            "requests": requests,
        })
        .to_string();
        writer.write(BrowserNetworkRequestsResponse {
            request_id: request.request_id,
            result: Ok(body),
        });
    }
}
