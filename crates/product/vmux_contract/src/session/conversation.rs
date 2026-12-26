use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};
use vmux_api::session::{
    ClientOpId, ConversationEvent as SerializedEvent, EventId, MemberId, Message, SessionId,
};

use vmux_ecs::{CreatedAt, Order};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TranscriptReadySet;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Member;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(vmux_store::Save))]
#[require(MessageDelivery)]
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

impl EventIdentity {
    pub fn from_event(event: &SerializedEvent) -> Self {
        Self {
            event_id: event.event_id.clone(),
            actor_id: event.actor_id.clone(),
            client_op_id: event.client_op_id.clone(),
            sequence: event.server_seq,
            reply_to: event.reply_to.clone(),
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(opaque)]
#[reflect(Component, Serialize, Deserialize)]
#[type_path = "vmux_session"]
pub struct MessageContent(pub Message);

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

#[derive(Component, Clone, Debug, Eq, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[cfg_attr(feature = "store", require(vmux_store::Save))]
#[type_path = "vmux_session"]
pub struct FileHistory {
    pub identity: String,
    pub prefix: Vec<u8>,
    pub length: u64,
    pub cursor: u64,
    pub generation: u64,
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub struct Retired;

#[derive(Component, Clone, Debug, Default, Eq, PartialEq, Reflect)]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(vmux_store::Save))]
#[require(DocumentKind)]
#[type_path = "vmux_session"]
pub struct Document;

#[derive(
    Component, Clone, Copy, Debug, Default, Eq, PartialEq, Reflect, Serialize, Deserialize,
)]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(vmux_store::Save))]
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    pub messages: Vec<Message>,
    pub created_at: Vec<u64>,
    pub event_ids: Vec<EventId>,
}

impl Transcript {
    fn from_items(mut items: Vec<((bool, u64), Message, u64, EventId)>) -> Self {
        items.sort_by_key(|(sequence, _, _, _)| *sequence);
        let mut messages = Vec::with_capacity(items.len());
        let mut created_at = Vec::with_capacity(items.len());
        let mut event_ids = Vec::with_capacity(items.len());
        for (_, message, timestamp, event_id) in items {
            messages.push(message);
            created_at.push(timestamp);
            event_ids.push(event_id);
        }
        Self {
            messages,
            created_at,
            event_ids,
        }
    }
}

#[derive(Component, Default)]
pub struct TranscriptCache {
    pub transcript: Transcript,
    pub order: Vec<(Entity, (bool, u64))>,
    pub indices: EntityHashMap<usize>,
}

#[derive(SystemParam)]
pub struct Transcripts<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    events: Query<
        'w,
        's,
        (
            &'static EventIdentity,
            &'static MessageContent,
            &'static CreatedAt,
            Option<&'static Order>,
        ),
        (With<ConversationEvent>, Without<Retired>),
    >,
    cache: Query<'w, 's, &'static TranscriptCache>,
}

impl Transcripts<'_, '_> {
    pub fn get(&self, session: Entity) -> Transcript {
        self.read(session, Clone::clone)
    }

    pub fn read<R>(&self, session: Entity, read: impl FnOnce(&Transcript) -> R) -> R {
        if let Ok(cache) = self.cache.get(session) {
            return read(&cache.transcript);
        }
        let transcript = self.materialize(session);
        read(&transcript)
    }

    fn materialize(&self, session: Entity) -> Transcript {
        let items = self
            .children
            .get(session)
            .ok()
            .into_iter()
            .flat_map(|children| children.iter())
            .filter_map(|child| {
                let (identity, content, created_at, order) = self.events.get(child).ok()?;
                let key = order.map_or((true, identity.sequence), |order| {
                    (false, u64::from(order.0))
                });
                Some((
                    key,
                    content.0.clone(),
                    created_at.0.max(0) as u64,
                    identity.event_id.clone(),
                ))
            })
            .collect();
        Transcript::from_items(items)
    }
}
