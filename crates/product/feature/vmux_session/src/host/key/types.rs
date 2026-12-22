use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::mcp::McpServersUiState;
use vmux_command::CommandBinding;
use vmux_ecs::UiState;

use super::super::model::{ModeProjection, ModelPickerProjection, SlashCommandProjection};
use super::super::session::{
    ChatBranchesProjection, ChatComposerContext, ChatMediaProjection, ChatResumeProjection,
    ChatSnapshotProjection, PendingAgentChoice, SessionViews,
};
use crate::event::{ChatComposerMenuKind, ChatListKind, ChatListSelectionState, ChatSelectorState};

#[derive(Component, Default)]
pub(crate) struct ChatListSelection {
    pub(super) kind: Option<ChatListKind>,
    pub(super) composer_menu: Option<ChatComposerMenuKind>,
    pub(super) identity: String,
    pub(super) index: usize,
}

#[derive(Component, Default)]
pub(crate) struct ChatSelectorProjection(pub ChatSelectorState);

pub(super) trait ChatListSelecting {
    fn current(&mut self, list: &ActiveChatList) -> &mut usize;

    fn update(&mut self, list: &ActiveChatList, index: usize);

    fn open_composer_menu(&mut self, kind: ChatComposerMenuKind, index: usize);

    fn close_composer_menu(&mut self);

    fn project(&mut self, list: &ActiveChatList) -> Option<ChatListSelectionState>;
}

impl ChatListSelecting for ChatListSelection {
    fn current(&mut self, list: &ActiveChatList) -> &mut usize {
        if self.kind != Some(list.kind)
            || self.composer_menu != list.composer_menu
            || self.identity != list.identity
        {
            self.kind = Some(list.kind);
            self.composer_menu = list.composer_menu;
            self.identity.clone_from(&list.identity);
            self.index = list.initial;
        }
        self.index = self.index.min(list.len.saturating_sub(1));
        &mut self.index
    }

    fn update(&mut self, list: &ActiveChatList, index: usize) {
        self.kind = Some(list.kind);
        self.composer_menu = list.composer_menu;
        self.identity.clone_from(&list.identity);
        self.index = index.min(list.len.saturating_sub(1));
    }

    fn open_composer_menu(&mut self, kind: ChatComposerMenuKind, index: usize) {
        self.kind = Some(ChatListKind::Composer);
        self.composer_menu = Some(kind);
        self.identity.clear();
        self.index = index;
    }

    fn close_composer_menu(&mut self) {
        if self.kind == Some(ChatListKind::Composer) {
            self.kind = None;
            self.composer_menu = None;
            self.identity.clear();
            self.index = 0;
        }
    }

    fn project(&mut self, list: &ActiveChatList) -> Option<ChatListSelectionState> {
        let same_list = self.kind == Some(list.kind)
            && self.composer_menu == list.composer_menu
            && self.identity == list.identity;
        let previous_index = self.index;
        let index = *self.current(list);
        if same_list && previous_index == index {
            return None;
        }
        Some(ChatListSelectionState {
            kind: list.kind,
            index: index as u32,
        })
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ActiveChatList {
    pub(super) kind: ChatListKind,
    pub(super) composer_menu: Option<ChatComposerMenuKind>,
    pub(super) identity: String,
    pub(super) len: usize,
    pub(super) initial: usize,
}

impl ActiveChatList {
    pub(super) fn key(primary: &str, items: impl IntoIterator<Item = impl AsRef<str>>) -> String {
        let mut out = format!("{}:{primary}", primary.len());
        for item in items {
            let s = item.as_ref();
            out.push_str(&format!("|{}:{s}", s.len()));
        }
        out
    }

    pub(super) fn composer_menu(&self, index: usize) -> Option<ActiveComposerMenu> {
        let kind = self.composer_menu?;
        Some(ActiveComposerMenu {
            menu: Some(kind),
            index,
        })
    }
}

#[derive(Component, Clone, Copy, Default)]
pub(crate) struct ActiveComposerMenu {
    pub(super) menu: Option<ChatComposerMenuKind>,
    pub(super) index: usize,
}

#[vmux_command::command]
pub(super) struct ChatListNextBinding;

#[vmux_command::command]
pub(super) struct ChatListPreviousBinding;

#[vmux_command::command]
pub(super) struct ChatListChooseBinding;

#[derive(EntityEvent)]
pub(super) struct ChooseList {
    #[event_target]
    pub(super) target: Entity,
    pub(super) index: Option<usize>,
}

#[derive(EntityEvent)]
pub(super) struct DismissSelector {
    #[event_target]
    pub(super) target: Entity,
}

#[vmux_command::command(binding)]
#[derive(Component)]
pub(super) struct ChoiceNumberBinding(pub(super) u32);

impl CommandBinding for ChoiceNumberBinding {
    fn for_command(id: &str) -> Option<Self> {
        match id {
            "chat_choice_1" => Some(Self(0)),
            "chat_choice_2" => Some(Self(1)),
            "chat_choice_3" => Some(Self(2)),
            _ => None,
        }
    }
}

#[vmux_command::command]
pub(super) struct ChatHistoryOlderBinding;

#[vmux_command::command]
pub(super) struct ChatHistoryNewerBinding;

#[vmux_command::command]
pub(super) struct ChatSubmitBinding;

#[vmux_command::command]
pub(super) struct ChatDismissSelectorBinding;

#[vmux_command::command]
pub(super) struct ChatInterruptBinding;

#[vmux_command::command]
pub(super) struct ChatCancelBinding;

#[derive(SystemParam)]
pub(super) struct ChatLists<'w, 's> {
    pub(super) snapshots: Query<'w, 's, &'static ChatSnapshotProjection>,
    pub(super) choices: Query<'w, 's, &'static PendingAgentChoice>,
    pub(super) menus: Query<'w, 's, &'static ActiveComposerMenu>,
    pub(super) media: Query<'w, 's, &'static ChatMediaProjection>,
    pub(super) resumes: Query<'w, 's, &'static ChatResumeProjection>,
    pub(super) models: Query<'w, 's, &'static ModelPickerProjection>,
    pub(super) modes: Query<'w, 's, &'static ModeProjection>,
    pub(super) contexts: Query<'w, 's, &'static ChatComposerContext>,
    pub(super) branches: Query<'w, 's, &'static ChatBranchesProjection>,
    pub(super) commands: Query<'w, 's, &'static SlashCommandProjection>,
    pub(super) mcp: Query<'w, 's, &'static UiState<McpServersUiState>>,
    pub(super) views: SessionViews<'w, 's>,
    pub(super) live_views: Query<'w, 's, &'static crate::LiveViewPolicy>,
}
