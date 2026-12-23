use bevy_ecs::prelude::Entity;
use vmux_api::mcp::McpServerEntry;

use super::types::ChatLists;
use crate::event::{ChatListKind, ChatSelectorState};
use crate::selector::SelectorMode;

impl ChatLists<'_, '_> {
    pub(super) fn selector(&self, webview: Entity, draft: &str) -> ChatSelectorState {
        let Some(active) = self.active(webview, draft) else {
            return ChatSelectorState {
                key_context: vec!["chat".to_string()],
                ..Default::default()
            };
        };
        let mut state = match active.kind {
            ChatListKind::Approval
            | ChatListKind::Choice
            | ChatListKind::Composer
            | ChatListKind::Media
            | ChatListKind::Session => ChatSelectorState {
                active: Some(active.kind),
                ..Default::default()
            },
            ChatListKind::Mcp => {
                let SelectorMode::Mcp(query) = SelectorMode::from_draft(draft) else {
                    return ChatSelectorState::default();
                };
                ChatSelectorState {
                    active: Some(active.kind),
                    mcp_servers: self.mcp_entries(webview, query),
                    ..Default::default()
                }
            }
            ChatListKind::Model => {
                let SelectorMode::Models(query) = SelectorMode::from_draft(draft) else {
                    return ChatSelectorState::default();
                };
                ChatSelectorState {
                    active: Some(active.kind),
                    models: self
                        .models
                        .get(webview)
                        .map(|projection| {
                            super::super::model::ModelPickerFiltering::filtered(projection, query)
                        })
                        .unwrap_or_default(),
                    ..Default::default()
                }
            }
            ChatListKind::Command => {
                let SelectorMode::Commands(query) = SelectorMode::from_draft(draft) else {
                    return ChatSelectorState::default();
                };
                ChatSelectorState {
                    active: Some(active.kind),
                    commands: self
                        .commands
                        .get(webview)
                        .map(|projection| {
                            super::super::model::SlashCommandFiltering::filtered(projection, query)
                        })
                        .unwrap_or_default(),
                    ..Default::default()
                }
            }
        };
        state.key_context.push("chat".to_string());
        state.key_context.push("chat.list".to_string());
        if matches!(active.kind, ChatListKind::Approval | ChatListKind::Choice) {
            state.key_context.push("chat.choice".to_string());
        }
        if active.kind.is_selector() {
            state.key_context.push("chat.selector".to_string());
        }
        state
    }

    pub(super) fn mcp_entries(&self, webview: Entity, query: &str) -> Vec<McpServerEntry> {
        let Some(state) = self.mcp.get(webview).ok().and_then(|s| s.retained.as_ref()) else {
            return Vec::new();
        };
        let q = query.trim().to_ascii_lowercase();
        state
            .servers
            .iter()
            .filter(|s| {
                q.is_empty()
                    || s.id.to_ascii_lowercase().contains(&q)
                    || s.name.to_ascii_lowercase().contains(&q)
                    || s.description.to_ascii_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }
}
