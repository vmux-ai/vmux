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
        let mut state = ChatSelectorState {
            active: Some(active.kind),
            key_context: vec!["chat".into(), "chat.list".into()],
            ..Default::default()
        };
        match (active.kind, SelectorMode::from(draft)) {
            (ChatListKind::Mcp, SelectorMode::Mcp(q)) => {
                state.mcp_servers = self.mcp_entries(webview, q)
            }
            (ChatListKind::Model, SelectorMode::Models(q)) => {
                state.models = self.model_entries(webview, q)
            }
            (ChatListKind::Command, SelectorMode::Commands(q)) => {
                state.commands = self.command_entries(webview, q)
            }
            (ChatListKind::Mcp | ChatListKind::Model | ChatListKind::Command, _) => {
                return ChatSelectorState::default();
            }
            _ => {}
        }
        let extra = match active.kind {
            ChatListKind::Approval | ChatListKind::Choice => Some("chat.choice"),
            ChatListKind::Composer => None,
            _ => Some("chat.selector"),
        };
        state.key_context.extend(extra.map(Into::into));
        state
    }

    pub(super) fn mcp_entries(&self, webview: Entity, query: &str) -> Vec<McpServerEntry> {
        let Some(state) = self.mcp.get(webview).ok().and_then(|s| s.retained.as_ref()) else {
            return Vec::new();
        };
        let q = query.trim().to_ascii_lowercase();
        let has = |v: &str| v.to_ascii_lowercase().contains(&q);
        state
            .servers
            .iter()
            .filter(|s| q.is_empty() || has(&s.id) || has(&s.name) || has(&s.description))
            .cloned()
            .collect()
    }
}
