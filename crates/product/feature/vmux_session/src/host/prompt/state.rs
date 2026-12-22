use std::collections::HashMap;

use bevy_ecs::prelude::*;
use vmux_api::prompt_media::ChatAttachment;
use vmux_api::session::RemoteMediaEntry;

use crate::event::{ChatMediaState, ChatPromptFocusEffect};

#[derive(Message)]
pub struct Attach(pub Vec<ChatAttachment>);

#[derive(Message)]
pub struct RemoveAttachment(pub String);

#[derive(Component, Default)]
pub(crate) struct ChatPromptFocusRevision(pub(crate) u64);

pub(crate) trait PromptFocusRevisioning {
    fn next_effect(&mut self) -> ChatPromptFocusEffect;
}

impl PromptFocusRevisioning for ChatPromptFocusRevision {
    fn next_effect(&mut self) -> ChatPromptFocusEffect {
        self.0 = self.0.wrapping_add(1).max(1);
        ChatPromptFocusEffect { revision: self.0 }
    }
}

#[derive(Component, Default, PartialEq)]
pub struct Attachments(pub Vec<ChatAttachment>);

#[derive(Component, Default, PartialEq)]
pub(crate) struct AttachmentPreviews(pub(super) HashMap<String, ChatAttachment>);

pub(crate) trait AttachmentPreviewHydration {
    fn hydrate(&self, attachments: &mut [ChatAttachment]) -> bool;
}

impl AttachmentPreviewHydration for AttachmentPreviews {
    fn hydrate(&self, attachments: &mut [ChatAttachment]) -> bool {
        let mut changed = false;
        for attachment in attachments {
            if !attachment.preview_data_url.is_empty() {
                continue;
            }
            let Some(preview) = self.0.get(&attachment.path) else {
                continue;
            };
            if preview.preview_data_url.is_empty() {
                continue;
            }
            attachment
                .preview_data_url
                .clone_from(&preview.preview_data_url);
            changed = true;
        }
        changed
    }
}

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Browsed {
    pub request_id: u64,
    pub query: String,
    pub entries: Vec<RemoteMediaEntry>,
}

#[derive(Component, Default)]
pub struct Media(pub ChatMediaState);
