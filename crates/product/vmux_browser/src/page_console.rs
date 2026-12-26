use bevy::prelude::*;
use vmux_ecs::browser::{BrowserConsoleMessagesRequest, BrowserConsoleMessagesResponse};

use crate::page_backend::{PageAutomationSet, PageConsoleBuffer, PageConsoleEntry};
use crate::scroll::PageInteractionTargets;

pub(crate) struct PageConsolePlugin;

impl Plugin for PageConsolePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BrowserConsoleMessagesRequest>()
            .add_message::<BrowserConsoleMessagesResponse>()
            .add_systems(PostUpdate, query.in_set(PageAutomationSet::Complete));
    }
}

fn query(
    mut reader: PopulatedMessageReader<BrowserConsoleMessagesRequest>,
    targets: PageInteractionTargets,
    mut buffers: Query<&mut PageConsoleBuffer>,
    metadata_q: Query<(Option<&vmux_ecs::PageMetadata>, Option<&ChildOf>)>,
    stack_meta_q: Query<&vmux_ecs::PageMetadata>,
    mut writer: MessageWriter<BrowserConsoleMessagesResponse>,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            writer.write(BrowserConsoleMessagesResponse {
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
        writer.write(BrowserConsoleMessagesResponse {
            request_id: request.request_id,
            result: Ok(body),
        });
    }
}
