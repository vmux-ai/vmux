use dioxus::prelude::*;
use vmux_ui::i18n::translate;

use super::super::format::ImportedMessages;
use super::ChatValue;
use crate::event::{
    ChatAttachments, ChatBranchesState, ChatMediaState, ChatResumeState, ChatSnapshot,
    ComposerContext, QueuedPromptSnapshot,
};

#[derive(Clone, Copy, PartialEq)]
pub struct RunState {
    pub(super) snapshot: ChatValue<ChatSnapshot>,
}

impl RunState {
    pub fn status(self) -> String {
        if !(self.snapshot.ready)() {
            return "installing".to_string();
        }
        self.snapshot.value.read().status.clone()
    }

    pub fn error(self) -> String {
        self.snapshot.value.read().error.clone()
    }

    pub fn approval(self) -> Option<crate::event::PendingApproval> {
        let snapshot = self.snapshot.value.read();
        if snapshot.status != "awaiting" {
            return None;
        }
        snapshot.approval.clone()
    }

    pub fn choice_question(self) -> String {
        self.snapshot.value.read().choice_question.clone()
    }

    pub fn choice_options(self) -> Vec<String> {
        self.snapshot.value.read().choice_options.clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct AgentIdentity {
    pub(super) snapshot: ChatValue<ChatSnapshot>,
}

impl AgentIdentity {
    pub fn id(self) -> String {
        self.snapshot.value.read().agent_id.clone()
    }

    pub fn icon(self) -> String {
        self.snapshot.value.read().agent_icon.clone()
    }

    pub fn accent(self) -> String {
        self.snapshot.value.read().accent_color.clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct UserIdentity {
    pub(super) snapshot: ChatValue<ChatSnapshot>,
}

impl UserIdentity {
    pub fn name(self) -> String {
        let name = self.snapshot.value.read().user_name.clone();
        if name.is_empty() {
            translate("team-you")
        } else {
            name
        }
    }

    pub fn color(self) -> String {
        let color = self.snapshot.value.read().user_color.clone();
        if color.is_empty() {
            "#3b82f6".to_string()
        } else {
            color
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Handoff {
    pub(super) snapshot: ChatValue<ChatSnapshot>,
}

impl Handoff {
    pub fn boundary(&self, message_index: usize) -> bool {
        ImportedMessages::new(self.snapshot.value.read().handoff_message_count)
            .boundary(message_index)
    }

    pub fn source(self) -> String {
        self.snapshot.value.read().handoff_source.clone()
    }

    pub fn truncated(self) -> bool {
        self.snapshot.value.read().handoff_truncated
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct ComposerDraft {
    pub effect_revision: Signal<u64>,
    pub focus_revision: Signal<u64>,
    pub attachments: ChatValue<ChatAttachments>,
}

pub fn use_composer_draft(attachments: ChatValue<ChatAttachments>) -> ComposerDraft {
    ComposerDraft {
        effect_revision: use_signal(|| 0),
        focus_revision: use_signal(|| 0),
        attachments,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct PromptQueue {
    pub(super) snapshot: ChatValue<ChatSnapshot>,
}

impl PromptQueue {
    pub fn queued(self) -> Vec<QueuedPromptSnapshot> {
        self.snapshot.value.read().queued.clone()
    }

    pub fn paused(self) -> bool {
        self.snapshot.value.read().paused
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct MediaPicker {
    pub(super) state: ChatValue<ChatMediaState>,
}

impl MediaPicker {
    pub fn current(self) -> ChatMediaState {
        self.state.value.read().clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct ModelPicker {
    pub(super) state: ChatValue<crate::event::ModelState>,
}

impl ModelPicker {
    pub fn current(self) -> crate::event::ModelState {
        self.state.value.read().clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct ProjectPicker {
    pub(super) context: ChatValue<ComposerContext>,
    pub(super) branches: ChatValue<ChatBranchesState>,
}

impl ProjectPicker {
    pub fn context_ready(self) -> bool {
        (self.context.ready)()
    }

    pub fn branches(self) -> ChatBranchesState {
        self.branches.value.read().clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct EffortPicker {
    pub(super) state: ChatValue<crate::event::ModelState>,
}

impl EffortPicker {
    pub fn current(self) -> crate::event::ModelState {
        self.state.value.read().clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct PermissionPicker {
    pub(super) state: ChatValue<crate::event::ModeState>,
}

impl PermissionPicker {
    pub fn current(self) -> crate::event::ModeState {
        self.state.value.read().clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct SlashCommands {
    pub(super) context: ChatValue<ComposerContext>,
}

impl SlashCommands {
    pub fn context(self) -> ComposerContext {
        self.context.value.read().clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Resume {
    pub(super) state: ChatValue<ChatResumeState>,
}

impl Resume {
    pub fn current(self) -> ChatResumeState {
        self.state.value.read().clone()
    }
}
