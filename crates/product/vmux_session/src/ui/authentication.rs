use dioxus::prelude::*;
use vmux_ui::i18n::translate;

use super::state::Chat;

#[component]
pub(super) fn Authentication(chat: Chat) -> Element {
    let (agent_name, auth_pending) = {
        let snapshot = chat.snapshot.value.read();
        (
            snapshot.header_name.clone(),
            snapshot.authentication_pending,
        )
    };
    if auth_pending {
        return rsx! { super::setup::Turn { agent_name: agent_name.clone(),
            p { class: "text-sm leading-relaxed", {vmux_ui::i18n::translate_with("onboarding-login-finish-agent", &[("agent", vmux_ui::i18n::TranslationValue::String(&agent_name))])} }
        } };
    }
    let has_setup_prompt = ((chat.setup_pending)() || (chat.setup_busy)()) && {
        let root = chat.root.read();
        root.transcript.items.is_empty() && !root.snapshot.queued.is_empty()
    };
    rsx! {
        super::setup::Turn { agent_name,
            p { class: "text-sm leading-relaxed", {translate(if (chat.key_entry_open)() { "onboarding-key-question" } else { "onboarding-auth-question" })} }
            if has_setup_prompt {
                p { class: "text-sm leading-relaxed", {translate("onboarding-auth-hint")} }
            }
        }
    }
}
