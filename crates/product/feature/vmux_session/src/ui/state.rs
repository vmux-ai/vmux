use dioxus::prelude::*;
use vmux_api::mcp::McpServersUiState;
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use vmux_ui::hooks::{UiStateBinding, use_selector, use_theme, use_versioned_effect};

pub use menus::ChatMenu;
pub use pickers::{
    AgentIdentity, ComposerDraft, EffortPicker, Handoff, MediaPicker, ModelPicker,
    PermissionPicker, ProjectPicker, PromptQueue, Resume, RunState, SlashCommands, UserIdentity,
    use_composer_draft,
};
pub use transcript::{Transcript, use_transcript};

use crate::event::{
    ChatListKind, ChatListSelectionState, ChatSelectorState, LiveViewState, SessionMcpScopeState,
};
use crate::state::ChatUiState;

mod chips;
mod commands;
mod menus;
mod pickers;
mod queries;
mod scroll_state;
mod transcript;

#[derive(PartialEq)]
pub struct ChatValue<T: 'static> {
    pub value: Memo<T>,
    pub ready: Memo<bool>,
}

impl<T> Clone for ChatValue<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for ChatValue<T> {}

#[derive(Clone, Copy, PartialEq)]
pub struct Chat {
    pub(super) root: Signal<ChatUiState>,
    pub transcript: Transcript,
    pub run: RunState,
    pub identity: AgentIdentity,
    pub user: UserIdentity,
    pub handoff: Handoff,
    pub composer: ComposerDraft,
    pub queue: PromptQueue,
    pub media: MediaPicker,
    pub mcp: ChatValue<McpServersUiState>,
    pub models: ModelPicker,
    pub effort: EffortPicker,
    pub permissions: PermissionPicker,
    pub projects: ProjectPicker,
    pub slash: SlashCommands,
    pub resume: Resume,
    pub selector: ChatValue<ChatSelectorState>,
    pub(super) selection: Memo<Option<ChatListSelectionState>>,
    pub live_view: Memo<LiveViewState>,
    pub mcp_scope: Memo<SessionMcpScopeState>,
    pub menu: ChatMenu,
    key_input_requested: Signal<bool>,
    setup: Signal<crate::onboarding::OnboardingUiState>,
}

pub fn use_chat(session: String) -> Chat {
    use_theme();
    let root = UiStateBinding::<ChatUiState>::use_context().state;
    let always_ready = use_memo(|| true);
    let snapshot = ChatValue {
        value: use_memo(move || root.read().snapshot.clone()),
        ready: use_memo(move || root.read().snapshot_ready),
    };
    let composer_context = ChatValue {
        value: use_memo(move || root.read().composer.clone()),
        ready: use_memo(move || root.read().composer_ready),
    };
    let mode = ChatValue {
        value: use_memo(move || root.read().mode.clone()),
        ready: always_ready,
    };
    let model = ChatValue {
        value: use_memo(move || root.read().model.clone()),
        ready: use_memo(move || root.read().model_ready),
    };
    let attachments = ChatValue {
        value: use_memo(move || root.read().attachments.clone()),
        ready: always_ready,
    };
    let media = ChatValue {
        value: use_memo(move || root.read().media.clone()),
        ready: always_ready,
    };
    let branches = ChatValue {
        value: use_memo(move || root.read().branches.clone()),
        ready: always_ready,
    };
    let resume = ChatValue {
        value: use_memo(move || root.read().resume.clone()),
        ready: always_ready,
    };
    let selector = ChatValue {
        value: use_memo(move || root.read().selector.clone()),
        ready: always_ready,
    };
    let mcp = ChatValue {
        value: use_memo(move || root.read().mcp.clone()),
        ready: always_ready,
    };
    let chat = Chat {
        key_input_requested: use_signal(|| false),
        setup: vmux_ui::hooks::use_ui_state::<crate::onboarding::OnboardingUiState>().state,
        root,
        transcript: use_transcript(root, session),
        run: RunState { snapshot },
        identity: AgentIdentity { snapshot },
        user: UserIdentity { snapshot },
        handoff: Handoff { snapshot },
        composer: use_composer_draft(attachments),
        queue: PromptQueue { snapshot },
        media: MediaPicker { state: media },
        mcp,
        models: ModelPicker { state: model },
        effort: EffortPicker { state: model },
        permissions: PermissionPicker { state: mode },
        projects: ProjectPicker {
            context: composer_context,
            branches,
        },
        slash: SlashCommands {
            context: composer_context,
        },
        resume: Resume { state: resume },
        selector,
        selection: use_memo(move || root.read().list_selection),
        live_view: use_memo(move || root.read().live_view),
        mcp_scope: use_memo(move || root.read().mcp_scope.clone()),
        menu: ChatMenu {
            state: use_memo(move || root.read().composer_menu.clone()),
        },
    };
    chat.listen(root);
    chat.watch();
    chat
}

impl Chat {
    fn listen(&self, root: Signal<ChatUiState>) {
        use_versioned_effect(
            move || {
                let state = root.read();
                Some((state.composer_effect.revision, state.composer_effect.focus))
            },
            move |focus| {
                if focus {
                    PromptFocus::end(PROMPT_INPUT_ID);
                }
            },
        );
        use_versioned_effect(
            move || {
                let effect = root.read().prompt_focus?;
                Some((effect.revision, ()))
            },
            move |()| PromptFocus::end(PROMPT_INPUT_ID),
        );
    }

    fn watch(&self) {
        let chat = *self;
        use_effect(move || {
            let native_authentication_pending =
                chat.authentication_pending() && !chat.setup.read().key_entry_requested;
            if (chat.status() != "authentication" || native_authentication_pending)
                && *chat.key_input_requested.peek()
            {
                let mut requested = chat.key_input_requested;
                requested.set(false);
            }
        });
        use_effect(move || PromptFocus::end(PROMPT_INPUT_ID));
        use_effect(move || {
            let _ = chat.transcript.revision();
            let _ = chat.run.status();
            chat.transcript.follow();
        });
        use_selector(
            move || chat.list_selection(),
            move |selected| {
                let selector = chat.selector.value.read().active;
                let _ = chat.resume.state.value.read().sessions.len();
                let _ = chat.media.state.value.read().entries.len();
                if !chat.run.choice_options().is_empty() {
                    format!("agent-choice-item-{selected}")
                } else if selector == Some(ChatListKind::Media) {
                    format!("prompt-media-item-{selected}")
                } else {
                    format!("agent-selector-item-{selected}")
                }
            },
        );
    }

    pub fn list_selection(&self) -> usize {
        let Some(selection) = *self.selection.read() else {
            return 0;
        };
        match selection.kind {
            ChatListKind::Choice
            | ChatListKind::Media
            | ChatListKind::Mcp
            | ChatListKind::Session
            | ChatListKind::Model
            | ChatListKind::Command => selection.index as usize,
            ChatListKind::Approval | ChatListKind::Composer => 0,
        }
    }

    pub fn approval_selection(&self) -> usize {
        let Some(selection) = *self.selection.read() else {
            return 0;
        };
        if selection.kind == ChatListKind::Approval {
            return selection.index as usize;
        }
        0
    }
}
