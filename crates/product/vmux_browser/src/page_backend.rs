use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::browser::{
    BrowserConsoleMessagesRequest, BrowserNetworkRequestsRequest, ConsoleMessagesReply,
    NetworkRequestsReply,
};
use vmux_ecs::PageMetadata;
pub(crate) use vmux_page::webview::{
    PageAutomationSet, PageConsoleBuffer, PageConsoleEntry, PageConsoleRecorded,
    PageDispatchedEvals, PageDispatchedSnapshots, PageDocRevision, PageEvalCompleted,
    PageEvalDispatch, PageNetworkBuffer, PageNetworkEntry, PageNetworkRecorded, PageScriptDispatch,
    PageSnapshotCompleted, PageSnapshotDispatch, WebviewAutomationPlugin,
};

use crate::platform::PageBackendPlatformPlugin;
use crate::scroll::PageInteractionTargets;

#[cfg(test)]
mod tests;

pub(crate) struct PageBackendPlugin;

impl Plugin for PageBackendPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WebviewAutomationPlugin)
            .add_message::<BrowserConsoleMessagesRequest>()
            .add_message::<ConsoleMessagesReply>()
            .add_message::<BrowserNetworkRequestsRequest>()
            .add_message::<NetworkRequestsReply>()
            .configure_sets(
                PostUpdate,
                (
                    PageAutomationSet::Prepare,
                    PageAutomationSet::Dispatch,
                    PageAutomationSet::RejectUnclaimed,
                    PageAutomationSet::Drain,
                    PageAutomationSet::Record,
                    PageAutomationSet::Complete,
                )
                    .in_set(crate::BrowserSystemSet::Snapshot)
                    .after(crate::BrowserSystemSet::Scroll),
            )
            .add_plugins((
                crate::page_backend_cef::CefPageBackendPlugin,
                crate::page_read::PageReadPlugin,
                crate::page_wait::PageWaitPlugin,
                crate::page_eval::PageEvalPlugin,
                PageBackendPlatformPlugin,
            ))
            .add_systems(
                PostUpdate,
                (query_console, query_network).in_set(PageAutomationSet::Complete),
            );
    }
}

fn query_console(
    mut reader: PopulatedMessageReader<BrowserConsoleMessagesRequest>,
    targets: PageInteractionTargets,
    mut buffers: Query<&mut PageConsoleBuffer>,
    metadata_q: Query<(Option<&PageMetadata>, Option<&ChildOf>)>,
    stack_meta_q: Query<&PageMetadata>,
    mut writer: MessageWriter<ConsoleMessagesReply>,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            writer.write(ConsoleMessagesReply {
                request_id: request.request_id,
                result: Err("browser_console_messages: target page is unavailable".to_string()),
            });
            continue;
        };
        let url = metadata_q
            .get(webview)
            .ok()
            .and_then(|(own, parent)| own.or_else(|| stack_meta_q.get(parent?.parent()).ok()))
            .map(|meta| meta.url.as_str())
            .unwrap_or_default();
        let filter = request
            .level
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let messages: Vec<PageConsoleEntry> = match buffers.get_mut(webview) {
            Ok(mut buffer) => {
                let matched: Vec<PageConsoleEntry> = buffer
                    .entries
                    .iter()
                    .filter(|entry| {
                        filter.is_none_or(|level| entry.level.eq_ignore_ascii_case(level))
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
            "messages": messages,
        })
        .to_string();
        writer.write(ConsoleMessagesReply {
            request_id: request.request_id,
            result: Ok(body),
        });
    }
}

fn query_network(
    mut reader: PopulatedMessageReader<BrowserNetworkRequestsRequest>,
    targets: PageInteractionTargets,
    mut buffers: Query<&mut PageNetworkBuffer>,
    metadata_q: Query<(Option<&PageMetadata>, Option<&ChildOf>)>,
    stack_meta_q: Query<&PageMetadata>,
    mut writer: MessageWriter<NetworkRequestsReply>,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            writer.write(NetworkRequestsReply {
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
        writer.write(NetworkRequestsReply {
            request_id: request.request_id,
            result: Ok(body),
        });
    }
}
