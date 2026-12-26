use bevy::prelude::*;
use vmux_ecs::browser::{BrowserNetworkRequestsRequest, BrowserNetworkRequestsResponse};

use crate::page_backend::{PageAutomationSet, PageNetworkBuffer, PageNetworkEntry};
use crate::scroll::PageInteractionTargets;

pub(crate) struct PageNetworkPlugin;

impl Plugin for PageNetworkPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BrowserNetworkRequestsRequest>()
            .add_message::<BrowserNetworkRequestsResponse>()
            .add_systems(PostUpdate, query.in_set(PageAutomationSet::Complete));
    }
}

fn query(
    mut reader: PopulatedMessageReader<BrowserNetworkRequestsRequest>,
    targets: PageInteractionTargets,
    mut buffers: Query<&mut PageNetworkBuffer>,
    metadata_q: Query<(Option<&vmux_ecs::PageMetadata>, Option<&ChildOf>)>,
    stack_meta_q: Query<&vmux_ecs::PageMetadata>,
    mut writer: MessageWriter<BrowserNetworkRequestsResponse>,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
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
