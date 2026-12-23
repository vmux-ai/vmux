use bevy_ecs::prelude::Entity;

use super::types::{ActiveChatList, ChatLists};
use crate::event::{ChatListKind, ModelOptionEntry, SlashCommandEntry};
use crate::selector::SelectorMode;

impl ChatLists<'_, '_> {
    pub(super) fn active_selector(&self, webview: Entity, draft: &str) -> Option<ActiveChatList> {
        match SelectorMode::from_draft(draft) {
            SelectorMode::Mcp(query) => {
                let entries = self.mcp_entries(webview, query);
                Some(ActiveChatList {
                    kind: ChatListKind::Mcp,
                    composer_menu: None,
                    identity: ActiveChatList::key(
                        query,
                        entries.iter().map(|entry| entry.id.as_str()),
                    ),
                    len: entries.len(),
                    initial: 0,
                })
            }
            SelectorMode::Resume(query) => {
                let projection = self.resumes.get(webview).ok();
                let request_id = projection
                    .map(|projection| projection.0.request_id)
                    .unwrap_or_default();
                Some(ActiveChatList {
                    kind: ChatListKind::Session,
                    composer_menu: None,
                    identity: format!("{request_id}:{query}"),
                    len: projection
                        .map(|projection| projection.0.sessions.len())
                        .unwrap_or_default(),
                    initial: 0,
                })
            }
            SelectorMode::Models(query) => {
                let entries = self.model_entries(webview, query);
                Some(ActiveChatList {
                    kind: ChatListKind::Model,
                    composer_menu: None,
                    identity: ActiveChatList::key(
                        query,
                        entries.iter().map(|entry| entry.id.as_str()),
                    ),
                    len: entries.len(),
                    initial: 0,
                })
            }
            SelectorMode::Commands(query) => {
                let entries = self.command_entries(webview, query);
                if entries.is_empty() {
                    return None;
                }
                Some(ActiveChatList {
                    kind: ChatListKind::Command,
                    composer_menu: None,
                    identity: ActiveChatList::key(
                        query,
                        entries.iter().map(|entry| entry.command.name()),
                    ),
                    len: entries.len(),
                    initial: 0,
                })
            }
            SelectorMode::None => None,
        }
    }

    pub(super) fn model_entries(&self, webview: Entity, query: &str) -> Vec<ModelOptionEntry> {
        let Ok(projection) = self.models.get(webview) else {
            return Vec::new();
        };
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return projection.0.models.clone();
        }
        projection
            .0
            .models
            .iter()
            .filter(|m| {
                m.id.to_lowercase().contains(&q)
                    || m.name.to_lowercase().contains(&q)
                    || m.description.to_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }

    pub(super) fn command_entries(&self, webview: Entity, query: &str) -> Vec<SlashCommandEntry> {
        let Ok(projection) = self.commands.get(webview) else {
            return Vec::new();
        };
        let q = query.to_lowercase();
        projection
            .0
            .commands
            .iter()
            .filter(|c| c.command.name().starts_with(&q))
            .cloned()
            .collect()
    }
}
