use agent_client_protocol::schema::v1::SessionUpdate;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::{AgentAttachment, FileTouchKind};
use vmux_api::session::{AssistantBlock, Message};
use vmux_ecs::Order;

pub(crate) use self::config::{ApprovalDetailsQuery, ApprovalDetailsRequest};
use crate::driver::acp::AcpProjectionSenders;

mod blocks;
mod config;
mod diff;
mod file_touch;
mod observers;
mod tool_call;
mod tool_content;
mod tool_update;

pub(super) struct AcpProjectionPlugin;

impl Plugin for AcpProjectionPlugin {
    fn build(&self, app: &mut App) {
        AcpProjectionSenders::add_channels(app);
        app.add_plugins(observers::ObserverPlugin);
    }
}

#[derive(Component, Default)]
pub(crate) struct AcpProjectionOrder(u32);

#[derive(Component)]
pub(super) struct AcpTranscriptEntry;

#[derive(Component)]
pub(super) struct AcpMessage(pub(super) Message);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct AcpToolCallId(String);

struct AcpToolInput;

impl AcpToolInput {
    fn from_raw(raw: Option<&serde_json::Value>) -> String {
        raw.map(serde_json::Value::to_string)
            .unwrap_or_else(|| "{}".to_string())
    }
}

#[derive(EntityEvent)]
struct BeginHistoryReplay {
    #[event_target]
    session: Entity,
}

#[derive(EntityEvent)]
struct ApplySessionUpdate {
    #[event_target]
    session: Entity,
    update: Box<SessionUpdate>,
}

#[derive(EntityEvent)]
struct FinishHistoryReplay {
    #[event_target]
    session: Entity,
    loaded: bool,
}

#[derive(EntityEvent)]
struct EmitTranscriptSnapshot {
    #[event_target]
    session: Entity,
}

#[derive(EntityEvent)]
struct EmitProposedDiff {
    #[event_target]
    session: Entity,
    call_id: String,
    path: String,
    old_text: Option<String>,
    new_text: String,
}

#[derive(EntityEvent)]
struct EmitFileTouched {
    #[event_target]
    session: Entity,
    path: String,
    line: Option<u32>,
    kind: FileTouchKind,
}

#[derive(EntityEvent)]
struct ResolveApprovalDetails {
    #[event_target]
    session: Entity,
    request: ApprovalDetailsRequest,
}

#[derive(EntityEvent)]
pub(super) struct RecordUserMessage {
    #[event_target]
    pub(super) session: Entity,
    pub(super) text: String,
    pub(super) attachments: Vec<AgentAttachment>,
}

#[derive(SystemParam)]
pub(crate) struct AcpTranscripts<'w, 's> {
    entries: Query<
        'w,
        's,
        (&'static ChildOf, &'static Order, &'static AcpMessage),
        With<AcpTranscriptEntry>,
    >,
}

impl AcpTranscripts<'_, '_> {
    pub(crate) fn messages(&self, session: Entity) -> Vec<Message> {
        let mut ordered = Vec::new();
        for (parent, order, message) in &self.entries {
            if parent.parent() == session {
                ordered.push((order.0, &message.0));
            }
        }
        ordered.sort_by_key(|(order, _)| *order);
        let mut messages = Vec::with_capacity(ordered.len());
        for (_, message) in ordered {
            messages.push(message.clone());
        }
        messages
    }
}

#[derive(SystemParam)]
struct TranscriptWriter<'w, 's> {
    entries: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Order,
            &'static mut AcpMessage,
        ),
        With<AcpTranscriptEntry>,
    >,
    orders: Query<'w, 's, &'static mut AcpProjectionOrder>,
    commands: Commands<'w, 's>,
}

impl TranscriptWriter<'_, '_> {
    fn next_order(&mut self, session: Entity) -> Order {
        match self.orders.get_mut(session) {
            Ok(mut counter) => {
                let current = counter.0;
                counter.0 = counter.0.saturating_add(1);
                Order(current)
            }
            Err(_) => Order(0),
        }
    }

    fn last_entry(&self, session: Entity) -> Option<Entity> {
        let mut latest: Option<(u32, Entity)> = None;
        for (entity, parent, order, _) in &self.entries {
            if parent.parent() != session {
                continue;
            }
            if latest.is_none_or(|(best, _)| order.0 >= best) {
                latest = Some((order.0, entity));
            }
        }
        latest.map(|(_, entity)| entity)
    }

    fn spawn_entry(&mut self, session: Entity, message: Message) {
        let order = self.next_order(session);
        self.commands.spawn((
            AcpTranscriptEntry,
            AcpMessage(message),
            order,
            ChildOf(session),
        ));
    }

    fn push_assistant_blocks(&mut self, session: Entity, new_blocks: Vec<AssistantBlock>) {
        if new_blocks.is_empty() {
            return;
        }
        if let Some(last) = self.last_entry(session)
            && let Ok((_, _, _, mut entry)) = self.entries.get_mut(last)
            && let Message::Assistant { blocks } = &mut entry.0
        {
            blocks.extend(new_blocks);
            return;
        }
        self.spawn_entry(session, Message::Assistant { blocks: new_blocks });
    }

    fn push_assistant_block(&mut self, session: Entity, block: AssistantBlock) {
        self.push_assistant_blocks(session, vec![block]);
    }

    fn append_assistant_text(&mut self, session: Entity, text: &str) {
        if let Some(last) = self.last_entry(session)
            && let Ok((_, _, _, mut entry)) = self.entries.get_mut(last)
            && let Message::Assistant { blocks } = &mut entry.0
        {
            match blocks.last_mut() {
                Some(AssistantBlock::Text(existing)) => existing.push_str(text),
                _ => blocks.push(AssistantBlock::Text(text.to_string())),
            }
            return;
        }
        self.spawn_entry(
            session,
            Message::Assistant {
                blocks: vec![AssistantBlock::Text(text.to_string())],
            },
        );
    }

    fn append_thinking(&mut self, session: Entity, text: &str) {
        if let Some(last) = self.last_entry(session)
            && let Ok((_, _, _, mut entry)) = self.entries.get_mut(last)
            && let Message::Assistant { blocks } = &mut entry.0
        {
            match blocks.last_mut() {
                Some(AssistantBlock::Thinking(existing)) => existing.push_str(text),
                _ => blocks.push(AssistantBlock::Thinking(text.to_string())),
            }
            return;
        }
        self.spawn_entry(
            session,
            Message::Assistant {
                blocks: vec![AssistantBlock::Thinking(text.to_string())],
            },
        );
    }

    fn clear(&mut self, session: Entity) {
        for (entity, parent, _, _) in &self.entries {
            if parent.parent() == session {
                self.commands.entity(entity).despawn();
            }
        }
    }
}

#[cfg(test)]
mod tests;
