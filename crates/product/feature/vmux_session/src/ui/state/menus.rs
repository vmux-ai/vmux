use dioxus::prelude::*;
use vmux_api::mcp::McpServerEntry;
use vmux_api::prompt_media::{PromptComposerAttachment, PromptMediaOption};
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use vmux_ui::components::composer_bar::ComposerMenuKind;
use vmux_ui::hooks::send;

use super::super::format::ResumeMenuState;
use super::Chat;
use crate::event::{
    ChatComposerMenuKind, ChatComposerMenuState, ChatListKind, ModelOptionEntry, SetLiveViewPolicy,
    SlashCommandEntry, ToggleSessionMcpServer,
};

#[derive(Clone, Copy, PartialEq)]
pub struct ChatMenu {
    pub(super) state: Memo<ChatComposerMenuState>,
}

impl ChatMenu {
    pub fn navigation_open(self) -> bool {
        matches!(
            self.opened(),
            Some(ComposerMenuKind::Project | ComposerMenuKind::Branch)
        )
    }

    pub fn opened(self) -> Option<ComposerMenuKind> {
        match self.state.read().menu {
            Some(ChatComposerMenuKind::Effort) => Some(ComposerMenuKind::Effort),
            Some(ChatComposerMenuKind::Permission) => Some(ComposerMenuKind::Permission),
            Some(ChatComposerMenuKind::Project) => Some(ComposerMenuKind::Project),
            Some(ChatComposerMenuKind::Branch) => Some(ComposerMenuKind::Branch),
            Some(ChatComposerMenuKind::LiveView) => Some(ComposerMenuKind::LiveView),
            None => None,
        }
    }

    pub fn cursor(self) -> usize {
        self.state.read().index as usize
    }
}

impl Chat {
    pub fn filtered_commands(&self) -> Vec<SlashCommandEntry> {
        self.selector.value.read().commands.clone()
    }

    pub fn filtered_models(&self) -> Vec<ModelOptionEntry> {
        self.selector.value.read().models.clone()
    }

    pub fn filtered_mcp_servers(&self) -> Vec<McpServerEntry> {
        self.selector.value.read().mcp_servers.clone()
    }

    pub fn command_menu_open(&self) -> bool {
        self.selector.value.read().active == Some(ChatListKind::Command)
    }

    pub fn resume_menu_open(&self) -> bool {
        self.selector.value.read().active == Some(ChatListKind::Session)
    }

    pub fn model_menu_open(&self) -> bool {
        self.selector.value.read().active == Some(ChatListKind::Model)
    }

    pub fn mcp_menu_open(&self) -> bool {
        self.selector.value.read().active == Some(ChatListKind::Mcp)
    }

    pub fn selector_open(&self) -> bool {
        self.selector
            .value
            .read()
            .active
            .is_some_and(ChatListKind::is_selector)
    }

    pub fn resume_state(&self) -> Option<ResumeMenuState> {
        if !self.resume_menu_open() {
            return None;
        }
        let state = self.resume.state.value.read();
        Some(ResumeMenuState::resolve(
            state.active,
            state.loading,
            &state.query,
            state.rows.len(),
        ))
    }

    pub fn media_menu_open(&self) -> bool {
        self.selector.value.read().active == Some(ChatListKind::Media)
    }

    pub fn media_options(&self) -> Vec<PromptMediaOption> {
        self.root.read().composer_media.options.clone()
    }

    pub fn composer_attachments(&self) -> Vec<PromptComposerAttachment> {
        self.root.read().composer_media.attachments.clone()
    }

    pub fn set_live_view(&self, terminal: bool, editor: bool, browser: bool) {
        let _ = send(&SetLiveViewPolicy {
            terminal,
            editor,
            browser,
        });
        PromptFocus::end(PROMPT_INPUT_ID);
    }

    pub fn toggle_session_mcp_server(&self, id: String) {
        let _ = send(&ToggleSessionMcpServer { id });
        PromptFocus::end(PROMPT_INPUT_ID);
    }
}
