use dioxus::prelude::*;
use vmux_ui::components::composer::PromptComposerMode;
use vmux_ui::i18n::translate;

use super::Chat;
use crate::tab::Accent;

impl Chat {
    pub fn agent(&self) -> String {
        self.identity.id()
    }

    pub fn header_name(&self) -> String {
        self.identity.snapshot.value.read().header_name.clone()
    }

    pub fn accent(&self) -> Accent {
        let snapshot = self.identity.snapshot.value.read();
        Accent {
            css: snapshot.accent_color.clone(),
            rgb: snapshot.accent_rgb.clone(),
        }
    }

    pub fn status(&self) -> String {
        self.run.status()
    }

    pub fn in_use(&self) -> bool {
        self.status() == "errored" && vmux_session::Failure(&self.run.error()).in_use()
    }

    pub fn installing(&self) -> bool {
        self.identity.snapshot.value.read().installing
    }

    pub fn installing_splash(&self) -> bool {
        self.identity.snapshot.value.read().installing_splash
    }

    pub fn transcript_loading(&self) -> bool {
        self.identity.snapshot.value.read().transcript_loading
    }

    pub fn install_detail(&self) -> String {
        let detail = self.run.error();
        if detail.is_empty() {
            translate("agent-preparing")
        } else {
            detail
        }
    }

    pub fn draft(&self) -> String {
        self.root.read().composer_draft.clone()
    }

    pub fn streaming(&self) -> bool {
        self.identity.snapshot.value.read().streaming
    }

    pub fn prompt_mode(&self) -> PromptComposerMode {
        if self.streaming() && self.queue.snapshot.value.read().queued.is_empty() {
            PromptComposerMode::Stop
        } else {
            PromptComposerMode::Send
        }
    }

    pub fn prompt_action_title(&self) -> String {
        if self.streaming() && !self.queue.snapshot.value.read().queued.is_empty() {
            translate("agent-send-all-queued")
        } else if self.streaming() {
            translate("common-stop")
        } else {
            translate("agent-send")
        }
    }

    pub fn prompt_action_enabled(&self) -> bool {
        !self.in_use()
            && !self.choice_pending()
            && (self.streaming()
                || !self.draft().trim().is_empty()
                || !self
                    .composer
                    .attachments
                    .value
                    .read()
                    .attachments
                    .is_empty())
    }

    pub fn choice_pending(&self) -> bool {
        self.identity.snapshot.value.read().choice_pending
    }
}
