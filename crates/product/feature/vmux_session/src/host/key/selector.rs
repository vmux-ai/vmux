use bevy_ecs::prelude::Entity;

use super::types::{ActiveChatList, ChatLists};
use crate::event::ChatListKind;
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
                let entries = self
                    .models
                    .get(webview)
                    .map(|projection| {
                        super::super::model::ModelPickerProjectionOps(projection).filtered(query)
                    })
                    .unwrap_or_default();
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
                let entries = self
                    .commands
                    .get(webview)
                    .map(|projection| {
                        super::super::model::SlashCommandProjectionOps(projection).filtered(query)
                    })
                    .unwrap_or_default();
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
}
