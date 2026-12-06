use dioxus::prelude::*;
use vmux_ui::components::composer::PromptComposerMode;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::Chat;
use crate::event::QueuedPromptSnapshot;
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

    pub(in super::super) fn key_input_requested(&self) -> bool {
        let setup = self.setup.read();
        self.status() == "authentication"
            && ((self.key_input_requested)()
                || setup.session_id == self.transcript.session_id() && setup.key_entry_requested)
    }

    pub(in super::super) fn request_key_input(&self, requested: bool) {
        let mut input = self.key_input_requested;
        input.set(requested);
        let _ = send(&crate::onboarding::ChatKeyEntryChanged { requested });
    }

    pub fn authentication_methods(&self) -> Vec<vmux_api::protocol::AuthenticationMethod> {
        self.identity
            .snapshot
            .value
            .read()
            .authentication_methods
            .clone()
    }

    pub fn authentication_pending(&self) -> bool {
        self.identity.snapshot.value.read().authentication_pending
    }

    pub fn install_percent(&self) -> Option<u8> {
        self.identity.snapshot.value.read().install_percent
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

    pub(in super::super) fn setup_prompt(&self) -> Option<QueuedPromptSnapshot> {
        if !self.setup_pending() || !self.transcript.current().items.is_empty() {
            return None;
        }
        self.queue.queued().first().cloned()
    }

    pub(in super::super) fn setup_pending(&self) -> bool {
        if !(self.identity.snapshot.ready)() {
            return false;
        }
        let status = self.status();
        if matches!(
            status.as_str(),
            "authentication" | "preparing" | "installing"
        ) || self.installing_splash()
        {
            return true;
        }
        status == "errored"
            && self.identity.snapshot.value.read().setup_pending
            && !matches!(
                vmux_session::Failure(&self.run.error()).kind(),
                crate::FailureKind::Busy | crate::FailureKind::MissingHistory
            )
    }

    pub(in super::super) fn setup_busy(&self) -> bool {
        matches!(self.status().as_str(), "preparing" | "installing")
            || self.installing_splash()
            || self.authentication_pending()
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
