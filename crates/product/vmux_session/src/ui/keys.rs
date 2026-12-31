use super::format::PromptHistoryDirection;
use super::state::Chat;
use dioxus::prelude::*;
use vmux_api::input::{KeyContextRequest, KeyStroke};
use vmux_ui::components::composer::PROMPT_INPUT_ID;
use vmux_ui::components::composer_bar::ComposerMenuKind;
use vmux_ui::dom::{DocumentSelection, DomSelection};
use vmux_ui::hooks::{KeyClaim, KeyClaimed, Unclaimed, send, use_key_claim};

#[derive(Clone, Copy)]
pub struct ChatKeys {
    pub(super) claim: KeyClaim,
    pub on_prompt_keydown: Callback<KeyboardEvent>,
}

pub fn use_chat_keys(chat: Chat) -> ChatKeys {
    let claim = use_key_claim(Unclaimed::Types, move || {
        let navigation_open = matches!(
            (chat.opened_menu)(),
            Some(ComposerMenuKind::Project | ComposerMenuKind::Branch)
        );
        if (chat.in_use)() && !navigation_open {
            Vec::new()
        } else {
            chat.selector.read().key_context.clone()
        }
    });
    let on_prompt_keydown = use_callback(move |event: KeyboardEvent| {
        event.stop_propagation();
        let modifiers = event.modifiers();
        let submits = event.key() == Key::Enter
            && !modifiers.shift()
            && !modifiers.ctrl()
            && !modifiers.alt()
            && !modifiers.meta()
            && (chat.opened_menu)().is_none()
            && chat.selector.read().active.is_none();
        if submits {
            event.prevent_default();
            chat.submit.call(());
            return;
        }
        if claim.resolves {
            let _ = KeyClaimed::from((&claim, &event, |stroke: KeyStroke| {
                let copies = stroke.mods.ctrl
                    && !stroke.mods.alt
                    && !stroke.mods.super_key
                    && stroke.code == "KeyC";
                if copies {
                    return bool::from(DocumentSelection);
                }
                let moves_caret = !(stroke.mods.super_key || stroke.mods.alt)
                    && match stroke.code.as_str() {
                        "ArrowUp" | "ArrowDown" => !stroke.mods.ctrl,
                        "KeyN" | "KeyP" => stroke.mods.ctrl,
                        _ => false,
                    };
                if !moves_caret || chat.selector.read().active.is_some() {
                    return false;
                }
                let draft = chat.root.read().composer_draft.clone();
                let DomSelection { start, end } = DomSelection::from(PROMPT_INPUT_ID);
                PromptHistoryDirection::try_from((
                    stroke.key.as_str(),
                    stroke.mods.ctrl,
                    draft.as_str(),
                    start,
                    end,
                ))
                .ok()
                .is_none()
            }));
        }
    });
    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });
    ChatKeys {
        claim,
        on_prompt_keydown,
    }
}
