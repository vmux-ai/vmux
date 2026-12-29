use super::format::PromptHistoryDirection;
use super::state::Chat;
use dioxus::prelude::*;
use vmux_api::input::KeyContextRequest;
use vmux_ui::components::composer::PROMPT_INPUT_ID;
use vmux_ui::dom::DomSelection;
use vmux_ui::hooks::Unclaimed;
use vmux_ui::hooks::{KeyClaim, send, use_key_claim};

#[derive(Clone, Copy)]
pub struct ChatKeys {
    chat: Chat,
    pub(super) claim: KeyClaim,
}

pub fn use_chat_keys(chat: Chat) -> ChatKeys {
    let keys = ChatKeys {
        chat,
        claim: use_key_claim(Unclaimed::Types, move || {
            if chat.in_use() && !chat.menu.navigation_open() {
                Vec::new()
            } else {
                chat.selector.value.read().key_context.clone()
            }
        }),
    };
    use_drop(move || {
        let _ = send(&KeyContextRequest { keys: Vec::new() });
    });
    keys
}

impl ChatKeys {
    pub fn on_prompt_keydown(&self, event: KeyboardEvent) {
        event.stop_propagation();
        let modifiers = event.modifiers();
        let submits = event.key() == Key::Enter
            && !modifiers.shift()
            && !modifiers.ctrl()
            && !modifiers.alt()
            && !modifiers.meta()
            && self.chat.menu.opened().is_none()
            && self.chat.selector.value.read().active.is_none();
        if submits {
            event.prevent_default();
            self.chat.submit();
            return;
        }
        if self.claim.resolves() {
            let chat = self.chat;
            self.claim.on_keydown(&event, |stroke| {
                let copies = stroke.mods.ctrl
                    && !stroke.mods.alt
                    && !stroke.mods.super_key
                    && stroke.code == "KeyC";
                if copies {
                    return DomSelection::in_document();
                }
                let moves_caret = !(stroke.mods.super_key || stroke.mods.alt)
                    && match stroke.code.as_str() {
                        "ArrowUp" | "ArrowDown" => !stroke.mods.ctrl,
                        "KeyN" | "KeyP" => stroke.mods.ctrl,
                        _ => false,
                    };
                if !moves_caret || chat.selector.value.read().active.is_some() {
                    return false;
                }
                let draft = chat.draft();
                let (start, end) = DomSelection::in_field(PROMPT_INPUT_ID);
                PromptHistoryDirection::from_key(&stroke.key, stroke.mods.ctrl, &draft, start, end)
                    .is_none()
            });
        }
    }
}
