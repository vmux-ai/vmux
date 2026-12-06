use dioxus::prelude::*;
use vmux_ui::components::composer::{PROMPT_INPUT_ID, PromptFocus};
use vmux_ui::components::composer_bar::ComposerMenuKind;
use vmux_ui::hooks::send;

use super::Chat;
use crate::event::{
    ApprovalDecision, ChatApproval, ChatComposerMenuKind, ChatComposerMenuRequest,
    ChatDismissSelectorRequest, ChatDraftChanged, ChatListChooseRequest, ChatListSelectionChanged,
    ChatRemoveAttachment, ChatStop, ChatSubmit, SelectMode,
};

impl Chat {
    pub fn submit(&self) {
        if self.in_use() || self.setup_pending() {
            return;
        }
        let mut at_bottom = self.transcript.at_bottom;
        let text = self.draft().trim().to_string();
        let selected = self.composer.attachments.value.peek().attachments.clone();
        if text.is_empty() && selected.is_empty() {
            return;
        }
        if send(&ChatSubmit { text }).is_err() {
            return;
        }
        at_bottom.set(true);
    }

    pub fn stop_or_flush(&self) {
        let _ = send(&ChatStop);
    }

    pub fn select_mode(&self, mode_id: String) {
        let _ = send(&SelectMode { mode_id });
        PromptFocus::end(PROMPT_INPUT_ID);
    }

    pub fn choose_list(&self, index: usize) {
        let _ = send(&ChatListChooseRequest {
            index: index as u32,
        });
    }

    pub fn point_at_choice(&self, index: usize) {
        let _ = send(&ChatListSelectionChanged {
            index: index as u32,
        });
    }

    pub fn answer_approval(&self, call_id: String, decision: ApprovalDecision) {
        let _ = send(&ChatApproval { call_id, decision });
    }

    pub fn point_at_approval(&self, index: usize) {
        let _ = send(&ChatListSelectionChanged {
            index: index as u32,
        });
    }

    pub fn point_at_list(&self, index: usize) {
        let _ = send(&ChatListSelectionChanged {
            index: index as u32,
        });
    }

    pub fn open_menu(&self, kind: ComposerMenuKind) {
        self.open_menu_at(kind, 0);
    }

    pub fn open_menu_at(&self, kind: ComposerMenuKind, index: usize) {
        if self.selector_open() {
            self.dismiss_selector();
        }
        let menu = match kind {
            ComposerMenuKind::Effort => ChatComposerMenuKind::Effort,
            ComposerMenuKind::Permission => ChatComposerMenuKind::Permission,
            ComposerMenuKind::Project => ChatComposerMenuKind::Project,
            ComposerMenuKind::Branch => ChatComposerMenuKind::Branch,
            ComposerMenuKind::LiveView => ChatComposerMenuKind::LiveView,
            ComposerMenuKind::Agent | ComposerMenuKind::Model => return,
        };
        let _ = send(&ChatComposerMenuRequest {
            menu: Some(menu),
            index: index as u32,
        });
    }

    pub fn dismiss_selector(&self) {
        let _ = send(&ChatDismissSelectorRequest);
    }

    pub fn edit_draft(&self, value: String) {
        if self.in_use() {
            return;
        }
        let _ = send(&ChatComposerMenuRequest {
            menu: None,
            index: 0,
        });
        self.set_draft(value);
    }

    pub(crate) fn set_draft(&self, value: String) {
        if self.root.peek().composer_draft == value {
            return;
        }
        let _ = send(&ChatDraftChanged { text: value });
    }

    pub fn remove_attachment(&self, index: usize) {
        let attachments = self.composer.attachments.value.read();
        let Some(attachment) = attachments.attachments.get(index) else {
            return;
        };
        let _ = send(&ChatRemoveAttachment {
            path: attachment.path.clone(),
        });
    }
}
