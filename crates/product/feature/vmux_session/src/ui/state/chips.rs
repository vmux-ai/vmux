use dioxus::prelude::*;
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use vmux_ui::components::composer_bar::{ComposerChip, ComposerMenuKind};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use super::Chat;

impl Chat {
    pub fn agent_chip(&self) -> ComposerChip {
        ComposerChip::ready(self.header_name(), self.header_name()).with_agent(
            vmux_api::PageIcon::favicon(self.identity.icon()),
            self.agent(),
        )
    }

    pub fn model_chip(&self) -> Option<ComposerChip> {
        if !(self.models.state.ready)() {
            return Some(ComposerChip::loading());
        }
        let model = self.models.state.value.read();
        let name = model.current_model_name.clone();
        if name.is_empty() {
            return None;
        }
        let label = match model.current_model_id == model.default_model_id {
            true => translate_with(
                "agent-option-default",
                &[("value", TranslationValue::String(&name))],
            ),
            false => name,
        };
        let chat = *self;
        let open = EventHandler::new(move |()| {
            chat.edit_draft("/model ".to_string());
            PromptFocus::end(PROMPT_INPUT_ID);
        });
        Some(ComposerChip::ready(label, translate("agent-change-model")).opens(open))
    }

    pub fn effort_chip(&self) -> Option<ComposerChip> {
        if !(self.models.state.ready)() {
            return Some(ComposerChip::loading());
        }
        let effort = self.effort.state.value.read();
        if effort.effort_levels.is_empty() {
            return None;
        }
        let selected = effort.effort_current.clone();
        let label = match selected.is_empty() {
            false => selected,
            true => translate_with(
                "agent-option-default",
                &[("value", TranslationValue::String(&effort.effort_default))],
            ),
        };
        let chat = *self;
        let open = EventHandler::new(move |()| {
            chat.open_menu(ComposerMenuKind::Effort);
            PromptFocus::end(PROMPT_INPUT_ID);
        });
        Some(ComposerChip::ready(label, translate("agent-effort-tooltip")).opens(open))
    }

    pub fn permission_chip(&self) -> Option<ComposerChip> {
        let state = self.permissions.state.value.read();
        if state.modes.is_empty() {
            return None;
        }
        let current = state
            .modes
            .iter()
            .find(|mode| mode.id == state.current_mode_id);
        let label = current
            .map(|mode| mode.name.clone())
            .unwrap_or_else(|| state.current_mode_id.clone());
        let title = current
            .and_then(|mode| mode.description.clone())
            .filter(|description| !description.is_empty())
            .unwrap_or_else(|| translate("composer-permission-change"));
        let selected = state
            .modes
            .iter()
            .position(|mode| mode.id == state.current_mode_id)
            .unwrap_or(0);
        let chat = *self;
        let open = EventHandler::new(move |()| {
            chat.open_menu_at(ComposerMenuKind::Permission, selected);
            PromptFocus::end(PROMPT_INPUT_ID);
        });
        Some(ComposerChip::ready(label, title).opens(open))
    }

    pub fn live_view_chip(&self) -> ComposerChip {
        let state = *self.live_view.read();
        let any_live = state.terminal || state.editor || state.browser;
        let label = if any_live {
            translate("composer-live-view-live")
        } else {
            translate("composer-live-view-quiet")
        };
        let chat = *self;
        let open = EventHandler::new(move |()| {
            chat.open_menu(ComposerMenuKind::LiveView);
            PromptFocus::end(PROMPT_INPUT_ID);
        });
        ComposerChip::ready(label, translate("composer-live-view-tooltip")).opens(open)
    }
}
