use bevy_cef::prelude::UiInput;
use bevy_ecs::prelude::{Commands, Entity};
use vmux_api::prompt_media::InlineMediaQuery;

use super::types::{ActiveChatList, ChatLists};
use crate::event::{ChatComposerMenuKind, ChatListKind, SetLiveViewPolicy};

impl ChatLists<'_, '_> {
    pub(super) fn active(&self, webview: Entity, draft: &str) -> Option<ActiveChatList> {
        if let Ok(snapshot) = self.snapshots.get(webview)
            && let Some(approval) = &snapshot.0.approval
        {
            return Some(ActiveChatList {
                kind: ChatListKind::Approval,
                composer_menu: None,
                identity: approval.call_id.clone(),
                len: 3,
                initial: 0,
            });
        }
        if let Ok(choice) = self.choices.get(webview) {
            return Some(ActiveChatList {
                kind: ChatListKind::Choice,
                composer_menu: None,
                identity: ActiveChatList::key(&choice.question, &choice.options),
                len: choice.options.len(),
                initial: 0,
            });
        }
        if let Ok(menu) = self.menus.get(webview)
            && let Some(kind) = menu.menu
        {
            return Some(ActiveChatList {
                kind: ChatListKind::Composer,
                composer_menu: Some(kind),
                identity: String::new(),
                len: self.composer_rows(webview, kind),
                initial: menu.index,
            });
        }
        if let Some(query) = InlineMediaQuery::parse(draft) {
            let projection = self.media.get(webview).ok();
            let request_id = projection
                .map(|projection| projection.0.request_id)
                .unwrap_or_default();
            return Some(ActiveChatList {
                kind: ChatListKind::Media,
                composer_menu: None,
                identity: format!("{request_id}:{}", query.query),
                len: projection
                    .map(|projection| projection.0.entries.len())
                    .unwrap_or_default(),
                initial: 0,
            });
        }
        self.active_selector(webview, draft)
    }

    fn composer_rows(&self, webview: Entity, kind: ChatComposerMenuKind) -> usize {
        match kind {
            ChatComposerMenuKind::Effort => self
                .models
                .get(webview)
                .map(|projection| projection.0.effort_levels.len() + 1)
                .unwrap_or_default(),
            ChatComposerMenuKind::Permission => self
                .modes
                .get(webview)
                .map(|projection| projection.0.modes.len())
                .unwrap_or_default(),
            ChatComposerMenuKind::Project => self
                .contexts
                .get(webview)
                .map(|context| {
                    let roots = context
                        .0
                        .projects
                        .iter()
                        .filter(|project| project.depth == 0)
                        .count();
                    roots + 1
                })
                .unwrap_or_default(),
            ChatComposerMenuKind::Branch => self
                .branches
                .get(webview)
                .map(|projection| projection.0.branches.len())
                .unwrap_or_default(),
            ChatComposerMenuKind::LiveView => 4,
        }
    }

    pub(super) fn choose_live_view(&self, caller: Entity, row: usize, cmd: &mut Commands) -> bool {
        let cur = self
            .views
            .session(caller)
            .and_then(|s| self.live_views.get(s).ok().copied())
            .unwrap_or_default();
        let Some(next) = crate::LiveViewPolicyOps(cur).toggle_row(row) else {
            return false;
        };
        cmd.trigger(UiInput {
            webview: caller,
            payload: SetLiveViewPolicy::from(next),
        });
        true
    }
}
