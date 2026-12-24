use bevy_ecs::prelude::*;
use vmux_api::session::Message;
use vmux_ecs::Order;

use crate::MessageContent;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ImportedConversation {
    pub source_agent: String,
    pub source_sid: String,
    pub truncated: bool,
    pub first_prompt: Option<String>,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandoffEvent;

pub struct HandoffEventBatch(pub Vec<(HandoffEvent, Order, MessageContent, ChildOf)>);

impl From<(Entity, Vec<Message>)> for HandoffEventBatch {
    fn from((session, messages): (Entity, Vec<Message>)) -> Self {
        let mut events = Vec::with_capacity(messages.len());
        for (index, message) in messages.into_iter().enumerate() {
            let order = u32::try_from(index).unwrap_or(u32::MAX);
            events.push((
                HandoffEvent,
                Order(order),
                MessageContent(message),
                ChildOf(session),
            ));
        }
        Self(events)
    }
}

pub struct SessionHandoffMessages(pub Vec<Message>);

impl<'a, I> From<(Entity, I)> for SessionHandoffMessages
where
    I: IntoIterator<Item = (&'a ChildOf, &'a Order, &'a MessageContent)>,
{
    fn from((session, events): (Entity, I)) -> Self {
        let mut ordered = Vec::new();
        for (parent, order, content) in events {
            if parent.parent() == session {
                ordered.push((order.0, &content.0));
            }
        }
        ordered.sort_by_key(|(order, _)| *order);
        let mut messages = Vec::with_capacity(ordered.len());
        for (_, message) in ordered {
            messages.push(message.clone());
        }
        Self(messages)
    }
}
