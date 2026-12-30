use super::format::PromptHistoryDirection;
use super::state::Chat;
use dioxus::prelude::*;
use vmux_api::input::KeyContextRequest;
use vmux_ui::components::composer::PROMPT_INPUT_ID;
use vmux_ui::components::composer_bar::ComposerMenuKind;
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
            let navigation_open = matches!(
                (chat.opened_menu)(),
                Some(ComposerMenuKind::Project | ComposerMenuKind::Branch)
            );
            if (chat.in_use)() && !navigation_open {
                Vec::new()
            } else {
                chat.selector.read().key_context.clone()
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
            && (self.chat.opened_menu)().is_none()
            && self.chat.selector.read().active.is_none();
        if submits {
            event.prevent_default();
            self.chat.submit.call(());
            return;
        }
        if self.claim.resolves {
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
            });
        }
    }
}
