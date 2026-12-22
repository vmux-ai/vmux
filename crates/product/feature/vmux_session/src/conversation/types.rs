use std::collections::HashMap;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use moonshine_save::prelude::Save;
use serde::{Deserialize, Serialize};
use vmux_api::session::{
    AssistantBlock, ClientOpId, ConversationEvent as SerializedEvent, EventId, MemberId, Message,
};
use vmux_ecs::Order;

use super::index::EventIndex;
use crate::history::{FileFacts, Page, Read, Versions};
use crate::{ProviderKind, ProviderSessionId, SessionId};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TranscriptReadySet;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Member;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save, MessageDelivery)]
#[type_path = "vmux_session"]
pub struct ConversationEvent;

#[derive(Component, Clone, Debug, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(opaque)]
#[reflect(Component, Serialize, Deserialize)]
#[type_path = "vmux_session"]
pub struct EventIdentity {
    pub event_id: EventId,
    pub actor_id: MemberId,
    pub client_op_id: Option<ClientOpId>,
    pub sequence: u64,
    pub reply_to: Option<EventId>,
}

#[derive(Component, Clone, Debug, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(opaque)]
#[reflect(Component, Serialize, Deserialize)]
#[type_path = "vmux_session"]
pub struct MessageContent(pub Message);

pub(super) trait MessageSlots {
    fn slots(&self) -> Vec<Option<usize>>;
}

impl MessageSlots for Message {
    fn slots(&self) -> Vec<Option<usize>> {
        match self {
            Message::Assistant { blocks } => (0..blocks.len()).map(Some).collect(),
            _ => vec![None],
        }
    }
}

pub(super) trait MessageContentUnits {
    fn same_unit(&self, target: Option<usize>, message: &Message, source: Option<usize>) -> bool;

    fn replace_unit(&mut self, target: Option<usize>, message: &Message, source: Option<usize>);
}

impl MessageContentUnits for MessageContent {
    fn same_unit(&self, target: Option<usize>, message: &Message, source: Option<usize>) -> bool {
        match (&self.0, target, message, source) {
            (
                Message::Assistant { blocks: current },
                Some(target),
                Message::Assistant { blocks: incoming },
                Some(source),
            ) => {
                let (Some(current), Some(incoming)) = (current.get(target), incoming.get(source))
                else {
                    return false;
                };
                if current == incoming {
                    return true;
                }
                let (
                    AssistantBlock::ToolUse {
                        call_id: left,
                        args: left_args,
                        ..
                    },
                    AssistantBlock::ToolUse {
                        call_id: right,
                        args: right_args,
                        ..
                    },
                ) = (current, incoming)
                else {
                    return false;
                };
                if left != right {
                    return false;
                }
                if left_args == right_args {
                    return true;
                }
                let Ok(left) = serde_json::from_str::<serde_json::Value>(left_args) else {
                    return false;
                };
                let Ok(right) = serde_json::from_str::<serde_json::Value>(right_args) else {
                    return false;
                };
                left == right
            }
            (_, None, _, None) => Versions::same(&self.0, message),
            _ => false,
        }
    }

    fn replace_unit(&mut self, target: Option<usize>, message: &Message, source: Option<usize>) {
        if self.same_unit(target, message, source) {
            return;
        }
        match (&mut self.0, target, message, source) {
            (
                Message::Assistant { blocks: current },
                Some(target),
                Message::Assistant { blocks: incoming },
                Some(source),
            ) => {
                if let (Some(current), Some(incoming)) =
                    (current.get_mut(target), incoming.get(source))
                {
                    current.clone_from(incoming);
                }
            }
            (current, None, incoming, None) => current.clone_from(incoming),
            _ => {}
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub enum MessageDelivery {
    Pending,
    #[default]
    Committed,
    Failed,
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub struct MaterializedEvent;

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub(crate) struct SnapshotEvent;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Reflect, Serialize, Deserialize)]
#[reflect(Serialize, Deserialize)]
#[type_path = "vmux_session"]
pub(crate) struct NativeFileAlias {
    pub(crate) generation: u64,
    pub(crate) offset: u64,
    pub(crate) subrecord: usize,
}

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq, Hash, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub(crate) struct NativeAlias {
    pub(crate) file: Option<NativeFileAlias>,
}

impl NativeAlias {
    pub(crate) fn external() -> Self {
        Self { file: None }
    }

    pub(crate) fn file(generation: u64, offset: u64, subrecord: usize) -> Self {
        Self {
            file: Some(NativeFileAlias {
                generation,
                offset,
                subrecord,
            }),
        }
    }
}

#[derive(Component, Clone, Debug, Eq, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub(crate) struct FileHistory {
    identity: String,
    prefix: Vec<u8>,
    length: u64,
    cursor: u64,
    pub(super) generation: u64,
}

impl From<&FileHistory> for FileFacts {
    fn from(history: &FileHistory) -> Self {
        Self {
            before: None,
            identity: history.identity.clone(),
            prefix: history.prefix.clone(),
            length: history.length,
            cursor: history.cursor,
            positions: Vec::new(),
        }
    }
}

#[derive(SystemParam)]
pub(super) struct FileSources<'w, 's> {
    files: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static ProviderKind,
            &'static ProviderSessionId,
            &'static FileHistory,
        ),
    >,
}

impl FileSources<'_, '_> {
    pub(super) fn prepare(
        &self,
        session: Entity,
        read: &Read,
        facts: &FileFacts,
    ) -> Option<(Option<Entity>, FileHistory)> {
        for (entity, parent, kind, provider, history) in &self.files {
            if parent.parent() == session
                && kind == &read.source.kind
                && provider == &read.source.id
            {
                let retained = history.identity == facts.identity
                    && facts.length >= history.length
                    && facts.prefix.starts_with(&history.prefix);
                let generation = if retained {
                    history.generation
                } else {
                    history.generation.checked_add(1)?
                };
                return Some((
                    Some(entity),
                    FileHistory {
                        identity: facts.identity.clone(),
                        prefix: facts.prefix.clone(),
                        length: facts.length,
                        cursor: if retained {
                            history.cursor.max(facts.cursor)
                        } else {
                            facts.cursor
                        },
                        generation,
                    },
                ));
            }
        }
        Some((
            None,
            FileHistory {
                identity: facts.identity.clone(),
                prefix: facts.prefix.clone(),
                length: facts.length,
                cursor: facts.cursor,
                generation: 1,
            },
        ))
    }
}

#[derive(Component, Clone, Debug, Eq, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(opaque)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub(super) struct ReplayAlias(pub(super) EventId);

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[type_path = "vmux_session"]
pub(super) struct SourceBlock(pub(super) usize);

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[type_path = "vmux_session"]
pub(super) struct TargetBlock(pub(super) usize);

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub(super) struct ImportedEvent;

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub(super) struct OperationEvent;

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub(crate) struct Retired;

#[derive(Component, Clone, Debug, Default, Eq, PartialEq, Reflect)]
#[reflect(Component)]
#[require(Save, DocumentKind)]
#[type_path = "vmux_session"]
pub struct Document;

#[derive(
    Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect, Serialize, Deserialize,
)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub enum DocumentKind {
    #[default]
    Draft,
    Notes,
    Plan,
}

#[derive(Message, Event, Clone, Debug)]
pub struct SnapshotReceived {
    pub session: SessionId,
    pub messages: Vec<Message>,
}

#[derive(Message, Event, Clone, Debug)]
pub struct ConversationAppendReceived {
    pub session: SessionId,
    pub messages: Vec<Message>,
}

#[derive(Message, Event, Clone, Debug)]
pub struct OperationReceived(pub SerializedEvent);

#[derive(Message, Clone, Debug)]
pub struct OperationCommitted(pub SerializedEvent);

#[derive(Event)]
pub(super) struct NativeReceived {
    pub(super) operation: Entity,
    pub(super) read: Read,
    pub(super) entries: Vec<(Option<String>, Message)>,
    pub(super) updated_at: i64,
    pub(super) file: Option<FileFacts>,
    pub(super) page: Option<Page>,
}

#[derive(Component)]
pub(super) struct Reconciliation {
    pub(super) index: EventIndex,
}

#[derive(Component)]
pub(super) struct SnapshotBatch {
    pub(super) stale: HashMap<EventId, (Entity, Option<ClientOpId>)>,
}

#[derive(EntityEvent)]
pub(super) struct SnapshotItem {
    #[event_target]
    pub(super) operation: Entity,
    pub(super) event: Option<SerializedEvent>,
}

#[derive(EntityEvent)]
pub(super) struct SnapshotFinished {
    #[event_target]
    pub(super) operation: Entity,
}

#[derive(EntityEvent)]
pub(super) struct NativeItem {
    #[event_target]
    pub(super) operation: Entity,
    pub(super) identity: Option<(NativeAlias, String)>,
    pub(super) message: Message,
}

#[derive(EntityEvent)]
pub(super) struct NativeFinished {
    #[event_target]
    pub(super) operation: Entity,
}

impl EventIdentity {
    pub(super) fn from_event(event: &SerializedEvent) -> Self {
        Self {
            event_id: event.event_id.clone(),
            actor_id: event.actor_id.clone(),
            client_op_id: event.client_op_id.clone(),
            sequence: event.server_seq,
            reply_to: event.reply_to.clone(),
        }
    }
}

pub(crate) trait EventOrdering {
    fn order(&self, history: Option<&Order>) -> (bool, u64);
}

impl EventOrdering for EventIdentity {
    fn order(&self, history: Option<&Order>) -> (bool, u64) {
        match history {
            Some(order) => (false, u64::from(order.0)),
            None => (true, self.sequence),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MaterializationSource {
    Snapshot,
    Operation,
    Native,
}
