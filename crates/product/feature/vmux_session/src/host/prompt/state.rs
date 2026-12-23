use std::collections::HashMap;

use bevy_ecs::prelude::*;
use vmux_api::prompt_media::ChatAttachment;
use vmux_api::session::RemoteMediaEntry;

use crate::event::ChatMediaState;

#[derive(Message)]
pub struct Attach(pub Vec<ChatAttachment>);

#[derive(Message)]
pub struct RemoveAttachment(pub String);

#[derive(Component, Default)]
pub(crate) struct ChatPromptFocusRevision(pub(crate) u64);

#[derive(Component, Default, PartialEq)]
pub struct Attachments(pub Vec<ChatAttachment>);

#[derive(Component, Default, PartialEq)]
pub(crate) struct AttachmentPreviews(pub(crate) HashMap<String, ChatAttachment>);

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Browsed {
    pub request_id: u64,
    pub query: String,
    pub entries: Vec<RemoteMediaEntry>,
}

#[derive(Component, Default)]
pub struct Media(pub ChatMediaState);
