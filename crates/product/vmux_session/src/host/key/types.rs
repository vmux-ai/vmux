use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::mcp::McpServersUiState;
use vmux_ecs::UiState;

use super::super::model::{ModeProjection, ModelPickerProjection, SlashCommandProjection};
use super::super::session::{
    ChatBranchesProjection, ChatComposerContext, ChatMediaProjection, ChatResumeProjection,
    ChatSnapshotProjection, PendingAgentChoice, SessionViews,
};
use crate::event::{ChatComposerMenuKind, ChatListKind, ChatSelectorState};

#[derive(Component, Default)]
pub(crate) struct ChatListSelection {
    pub(super) kind: Option<ChatListKind>,
    pub(super) composer_menu: Option<ChatComposerMenuKind>,
    pub(super) identity: String,
    pub(super) index: usize,
}

#[derive(Component, Default)]
pub(crate) struct ChatSelectorProjection(pub ChatSelectorState);

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ActiveChatList {
    pub(super) kind: ChatListKind,
    pub(super) composer_menu: Option<ChatComposerMenuKind>,
    pub(super) identity: String,
    pub(super) len: usize,
    pub(super) initial: usize,
}

impl From<(ChatListKind, &str, Vec<&str>)> for ActiveChatList {
    fn from((kind, primary, items): (ChatListKind, &str, Vec<&str>)) -> Self {
        let len = items.len();
        let mut identity = format!("{}:{primary}", primary.len());
        for item in items {
            identity.push_str(&format!("|{}:{item}", item.len()));
        }
        Self {
            kind,
            composer_menu: None,
            identity,
            len,
            initial: 0,
        }
    }
}

impl TryFrom<(&ActiveChatList, usize)> for ActiveComposerMenu {
    type Error = ();

    fn try_from((list, index): (&ActiveChatList, usize)) -> Result<Self, Self::Error> {
        let kind = list.composer_menu.ok_or(())?;
        Ok(Self {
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

#[vmux_manifest::command::command]
pub(super) struct ChatListNextBinding;

#[vmux_manifest::command::command]
pub(super) struct ChatListPreviousBinding;

#[vmux_manifest::command::command]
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

#[vmux_manifest::command::command(binding)]
#[derive(Component)]
pub(super) struct ChoiceNumberBinding(pub(super) u32);

impl TryFrom<&str> for ChoiceNumberBinding {
    type Error = ();

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        match id {
            "chat_choice_1" => Ok(Self(0)),
            "chat_choice_2" => Ok(Self(1)),
            "chat_choice_3" => Ok(Self(2)),
            _ => Err(()),
        }
    }
}

#[vmux_manifest::command::command]
pub(super) struct ChatHistoryOlderBinding;

#[vmux_manifest::command::command]
pub(super) struct ChatHistoryNewerBinding;

#[vmux_manifest::command::command]
pub(super) struct ChatSubmitBinding;

#[vmux_manifest::command::command]
pub(super) struct ChatDismissSelectorBinding;

#[vmux_manifest::command::command]
pub(super) struct ChatInterruptBinding;

#[vmux_manifest::command::command]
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
