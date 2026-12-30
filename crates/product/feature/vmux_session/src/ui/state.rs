use dioxus::prelude::*;
use vmux_api::mcp::McpServersUiState;
use vmux_ui::components::composer_bar::ComposerMenuKind;
use vmux_ui::hooks::{UiStateBinding, use_theme, use_ui_state};

pub use transcript::{Transcript, use_transcript};

use crate::event::{
    ChatAttachments, ChatBranchesState, ChatComposerMenuKind, ChatComposerMenuState, ChatListKind,
    ChatListSelectionState, ChatMediaState, ChatResumeState, ChatSelectorState, ChatSnapshot,
    ComposerContext, LiveViewState, ModeState, ModelState, SessionMcpScopeState,
};
use crate::state::ChatUiState;

mod scroll_state;
mod setup;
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
    pub snapshot: ChatValue<ChatSnapshot>,
    pub composer: ChatValue<ComposerContext>,
    pub mode: Memo<ModeState>,
    pub model: ChatValue<ModelState>,
    pub attachments: Memo<ChatAttachments>,
    pub media: Memo<ChatMediaState>,
    pub branches: Memo<ChatBranchesState>,
    pub resume: Memo<ChatResumeState>,
    pub selector: Memo<ChatSelectorState>,
    pub mcp: Memo<McpServersUiState>,
    pub(super) selection: Memo<Option<ChatListSelectionState>>,
    pub list_selection: Memo<usize>,
    pub live_view: Memo<LiveViewState>,
    pub mcp_scope: Memo<SessionMcpScopeState>,
    pub menu: Memo<ChatComposerMenuState>,
    pub opened_menu: Memo<Option<ComposerMenuKind>>,
    pub status: Memo<String>,
    pub in_use: Memo<bool>,
    pub setup_pending: Memo<bool>,
    pub setup_busy: Memo<bool>,
    pub key_entry_open: Memo<bool>,
    pub(super) key_input_requested: Signal<bool>,
    pub(super) setup: Signal<crate::onboarding::OnboardingUiState>,
    pub submit: Callback<()>,
    pub edit_draft: Callback<String>,
}

pub fn use_chat(session: String) -> Chat {
    use_theme();
    let root = UiStateBinding::<ChatUiState>::use_context().state;
    let key_input_requested = use_signal(|| false);
    let onboarding = use_ui_state::<crate::onboarding::OnboardingUiState>().state;
    let transcript = use_transcript(root, session);
    let attachments = use_memo(move || root.read().attachments.clone());
    let selection = use_memo(move || root.read().list_selection);
    let menu = use_memo(move || root.read().composer_menu.clone());
    let opened_menu = use_memo(move || match menu.read().menu {
        Some(ChatComposerMenuKind::Effort) => Some(ComposerMenuKind::Effort),
        Some(ChatComposerMenuKind::Permission) => Some(ComposerMenuKind::Permission),
        Some(ChatComposerMenuKind::Project) => Some(ComposerMenuKind::Project),
        Some(ChatComposerMenuKind::Branch) => Some(ComposerMenuKind::Branch),
        Some(ChatComposerMenuKind::LiveView) => Some(ComposerMenuKind::LiveView),
        None => None,
    });
    let list_selection = use_memo(move || match *selection.read() {
        Some(selection)
            if !matches!(
                selection.kind,
                ChatListKind::Approval | ChatListKind::Composer
            ) =>
        {
            selection.index as usize
        }
        _ => 0,
    });
    let (status, in_use, setup_pending, setup_busy) = setup::use_chat_status(root);
    let key_entry_open = use_memo(move || {
        let onboarding = onboarding.read();
        status() == "authentication"
            && (key_input_requested()
                || onboarding.session_id == (transcript.session)()
                    && onboarding.key_entry_requested)
    });
    let (submit, edit_draft) = setup::use_chat_commands(
        root,
        attachments,
        transcript.at_bottom,
        in_use,
        setup_pending,
    );
    let chat = Chat {
        root,
        transcript,
        snapshot: ChatValue {
            value: use_memo(move || root.read().snapshot.clone()),
            ready: use_memo(move || root.read().snapshot_ready),
        },
        composer: ChatValue {
            value: use_memo(move || root.read().composer.clone()),
            ready: use_memo(move || root.read().composer_ready),
        },
        mode: use_memo(move || root.read().mode.clone()),
        model: ChatValue {
            value: use_memo(move || root.read().model.clone()),
            ready: use_memo(move || root.read().model_ready),
        },
        attachments,
        media: use_memo(move || root.read().media.clone()),
        branches: use_memo(move || root.read().branches.clone()),
        resume: use_memo(move || root.read().resume.clone()),
        selector: use_memo(move || root.read().selector.clone()),
        mcp: use_memo(move || root.read().mcp.clone()),
        selection,
        list_selection,
        live_view: use_memo(move || root.read().live_view),
        mcp_scope: use_memo(move || root.read().mcp_scope.clone()),
        menu,
        opened_menu,
        status,
        in_use,
        setup_pending,
        setup_busy,
        key_entry_open,
        key_input_requested,
        setup: onboarding,
        submit,
        edit_draft,
    };
    setup::use_chat_effects(chat);
    chat
}
