use bevy::prelude::*;
use vmux_ecs::browser::{BrowserConsoleMessagesRequest, BrowserConsoleMessagesResponse};

use crate::page_backend::{
    PageAutomationSet, PageConsoleBuffer, PageConsoleEntry, PageConsoleRecorded,
};
use crate::snapshot::BrowserTarget;

const MAX_CONSOLE_ENTRIES: usize = 200;

pub(crate) struct PageConsolePlugin;

impl Plugin for PageConsolePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BrowserConsoleMessagesRequest>()
            .add_message::<BrowserConsoleMessagesResponse>()
            .add_systems(
                PostUpdate,
                (record, query).chain().in_set(PageAutomationSet::Complete),
            );
    }
}

fn record(
    mut reader: MessageReader<PageConsoleRecorded>,
    mut buffers: Query<&mut PageConsoleBuffer>,
    mut commands: Commands,
) {
    let mut created: std::collections::HashMap<Entity, PageConsoleBuffer> =
        std::collections::HashMap::new();
    for event in reader.read() {
        let entry = PageConsoleEntry {
            level: event.level.clone(),
            text: event.text.clone(),
        };
        if let Ok(mut buffer) = buffers.get_mut(event.webview) {
            if buffer.entries.len() >= MAX_CONSOLE_ENTRIES {
                buffer.entries.pop_front();
            }
            buffer.entries.push_back(entry);
        } else {
            let buffer = created.entry(event.webview).or_default();
            if buffer.entries.len() >= MAX_CONSOLE_ENTRIES {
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
    mut reader: MessageReader<BrowserConsoleMessagesRequest>,
    targets: BrowserTarget,
    mut buffers: Query<&mut PageConsoleBuffer>,
    metadata_q: Query<(Option<&vmux_ecs::PageMetadata>, Option<&ChildOf>)>,
    stack_meta_q: Query<&vmux_ecs::PageMetadata>,
    mut writer: MessageWriter<BrowserConsoleMessagesResponse>,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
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
