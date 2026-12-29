use std::collections::HashMap;

use bevy_ecs::prelude::*;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};
use vmux_api::session::{
    AssistantBlock, ClientOpId, ConversationEvent as SerializedEvent, EventId, Message,
};
pub use vmux_contract::session::conversation::{
    ConversationAppendReceived, ConversationEvent, Document, DocumentKind, EventIdentity,
    FileHistory, MaterializedEvent, Member, MessageContent, MessageDelivery, OperationCommitted,
    OperationReceived, Retired, SnapshotReceived, TranscriptReadySet,
};
use vmux_store::Save;

use super::index::EventIndex;
use crate::history::{FileFacts, HistoryDiff, Page, Read};

pub(super) struct EventSlots<'a>(pub(super) &'a Message);

impl From<EventSlots<'_>> for Vec<Option<usize>> {
    fn from(EventSlots(message): EventSlots<'_>) -> Self {
        match message {
            Message::Assistant { blocks } => (0..blocks.len()).map(Some).collect(),
            _ => vec![None],
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct EventSlotCount(pub(super) usize);

impl From<&Message> for EventSlotCount {
    fn from(message: &Message) -> Self {
        Self(match message {
            Message::Assistant { blocks } => blocks.len(),
            _ => 1,
        })
    }
}

pub(super) struct SameEventUnit(pub(super) bool);

impl From<(&Message, Option<usize>, &Message, Option<usize>)> for SameEventUnit {
    fn from(
        (current, target, message, source): (&Message, Option<usize>, &Message, Option<usize>),
    ) -> Self {
        let same = match (current, target, message, source) {
            (
                Message::Assistant { blocks: current },
                Some(target),
                Message::Assistant { blocks: incoming },
                Some(source),
            ) => {
                let (Some(current), Some(incoming)) = (current.get(target), incoming.get(source))
                else {
                    return Self(false);
                };
                if current == incoming {
                    return Self(true);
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
                    return Self(false);
                };
                if left != right {
                    return Self(false);
                }
                if left_args == right_args {
                    return Self(true);
                }
                serde_json::from_str::<serde_json::Value>(left_args).ok()
                    == serde_json::from_str::<serde_json::Value>(right_args).ok()
                    && serde_json::from_str::<serde_json::Value>(left_args).is_ok()
            }
            (_, None, _, None) => HistoryDiff::same(current, message),
            _ => false,
        };
        Self(same)
    }
}

pub(super) struct ReplacedEventUnit;

impl From<(&mut Message, Option<usize>, &Message, Option<usize>)> for ReplacedEventUnit {
    fn from(
        (current, target, message, source): (&mut Message, Option<usize>, &Message, Option<usize>),
    ) -> Self {
        if SameEventUnit::from((&*current, target, message, source)).0 {
            return Self;
        }
        match (current, target, message, source) {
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
        Self
    }
}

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
#[component(storage = "SparseSet")]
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MaterializationSource {
    Snapshot,
    Operation,
    Native,
}
