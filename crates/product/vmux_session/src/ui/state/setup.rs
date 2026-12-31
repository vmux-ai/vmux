use dioxus::prelude::*;
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{send, use_selector, use_versioned_effect};

use super::Chat;
use crate::event::{
    ChatAttachments, ChatComposerMenuRequest, ChatDraftChanged, ChatListKind, ChatSubmit,
};
use crate::state::ChatUiState;

pub(super) fn use_chat_status(
    root: Signal<ChatUiState>,
) -> (Memo<String>, Memo<bool>, Memo<bool>, Memo<bool>) {
    let status = use_memo(move || {
        let state = root.read();
        if state.snapshot_ready {
            state.snapshot.status.clone()
        } else {
            "installing".to_string()
        }
    });
    let in_use = use_memo(move || {
        let state = root.read();
        state.snapshot_ready
            && state.snapshot.status == "errored"
            && crate::FailureKind::from(&vmux_session::Failure(&state.snapshot.error))
                == crate::FailureKind::Busy
    });
    let setup_pending = use_memo(move || {
        let state = root.read();
        if !state.snapshot_ready {
            return false;
        }
        let status = state.snapshot.status.as_str();
        if matches!(status, "authentication" | "installing") || state.snapshot.installing_splash {
            return true;
        }
        if status == "preparing" && state.snapshot.setup_pending {
            return true;
        }
        status == "errored"
            && state.snapshot.setup_pending
            && !matches!(
                crate::FailureKind::from(&vmux_session::Failure(&state.snapshot.error)),
                crate::FailureKind::Busy | crate::FailureKind::MissingHistory
            )
    });
    let setup_busy = use_memo(move || {
        let state = root.read();
        let status = if state.snapshot_ready {
            state.snapshot.status.as_str()
        } else {
            "installing"
        };
        matches!(status, "preparing" | "installing")
            || state.snapshot.installing_splash
            || state.snapshot.authentication_pending
    });
    (status, in_use, setup_pending, setup_busy)
}

pub(super) fn use_chat_commands(
    root: Signal<ChatUiState>,
    attachments: Memo<ChatAttachments>,
    mut at_bottom: Signal<bool>,
    in_use: Memo<bool>,
    setup_pending: Memo<bool>,
) -> (Callback<()>, Callback<String>) {
    let submit = use_callback(move |()| {
        if in_use() || setup_pending() {
            return;
        }
        let text = root.read().composer_draft.trim().to_string();
        let empty = text.is_empty() && attachments.peek().attachments.is_empty();
        if empty || send(&ChatSubmit { text }).is_err() {
            return;
        }
        at_bottom.set(true);
    });
    let edit_draft = use_callback(move |value: String| {
        if in_use() {
            return;
        }
        let _ = send(&ChatComposerMenuRequest {
            menu: None,
            index: 0,
        });
        if root.peek().composer_draft == value {
            return;
        }
        let _ = send(&ChatDraftChanged { text: value });
    });
    (submit, edit_draft)
}

pub(super) fn use_chat_effects(chat: Chat) {
    let root = chat.root;
    use_versioned_effect(
        move || {
            let state = root.read();
            Some((state.composer_effect.revision, state.composer_effect.focus))
        },
        move |focus| {
            if focus {
                () = <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into())));
            }
        },
    );
    use_versioned_effect(
        move || {
            let effect = root.read().prompt_focus?;
            Some((effect.revision, ()))
        },
        move |()| <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into()))),
    );
    use_effect(move || {
        let native_authentication_pending = chat.snapshot.value.read().authentication_pending
            && !chat.setup.read().key_entry_requested;
        if ((chat.status)() != "authentication" || native_authentication_pending)
            && *chat.key_input_requested.peek()
        {
            let mut requested = chat.key_input_requested;
            requested.set(false);
        }
    });
    use_effect(move || <()>::from(FocusClaim::from(PromptFocus(PROMPT_INPUT_ID.into()))));
    use_effect(move || {
        let _ = chat.root.read().transcript_revision;
        let _ = (chat.status)();
        chat.transcript.follow.call(());
    });
    use_selector(
        move || (chat.list_selection)(),
        move |selected| {
            let selector = chat.selector.read().active;
            let _ = chat.resume.read().sessions.len();
            let _ = chat.media.read().entries.len();
            if !chat.snapshot.value.read().choice_options.is_empty() {
                format!("agent-choice-item-{selected}")
            } else if selector == Some(ChatListKind::Media) {
                format!("prompt-media-item-{selected}")
            } else {
                format!("agent-selector-item-{selected}")
            }
        },
    );
}
