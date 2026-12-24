use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::{EventId, Message};
use vmux_ecs::{CreatedAt, Order};

use super::{ConversationEvent, EventIdentity, MessageContent, Retired};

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
pub(crate) struct TranscriptCache {
    transcript: Transcript,
    order: Vec<(Entity, (bool, u64))>,
    indices: bevy_ecs::entity::EntityHashMap<usize>,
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

#[derive(SystemParam)]
pub(super) struct TranscriptUpdates<'w, 's> {
    pub(super) changed: Query<
        'w,
        's,
        (Entity, &'static ChildOf),
        (
            With<ConversationEvent>,
            Or<(
                Added<ConversationEvent>,
                Changed<EventIdentity>,
                Changed<MessageContent>,
                Changed<CreatedAt>,
                Changed<Order>,
            )>,
        ),
    >,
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
}

impl TranscriptUpdates<'_, '_> {
    pub(super) fn rebuild(&self, cache: &mut TranscriptCache, children: &Children) {
        let mut items = children
            .iter()
            .filter_map(|entity| {
                let (identity, content, created_at, order) = self.events.get(entity).ok()?;
                let key = order.map_or((true, identity.sequence), |order| {
                    (false, u64::from(order.0))
                });
                Some((
                    entity,
                    key,
                    content.0.clone(),
                    created_at.0.max(0) as u64,
                    identity.event_id.clone(),
                ))
            })
            .collect::<Vec<_>>();
        items.sort_by_key(|(_, sequence, _, _, _)| *sequence);
        cache.order.clear();
        cache.indices.clear();
        cache.transcript.messages.clear();
        cache.transcript.created_at.clear();
        cache.transcript.event_ids.clear();
        cache.order.reserve(items.len());
        cache.indices.reserve(items.len());
        cache.transcript.messages.reserve(items.len());
        cache.transcript.created_at.reserve(items.len());
        cache.transcript.event_ids.reserve(items.len());
        for (entity, sequence, message, created_at, event_id) in items {
            cache.indices.insert(entity, cache.order.len());
            cache.order.push((entity, sequence));
            cache.transcript.messages.push(message);
            cache.transcript.created_at.push(created_at);
            cache.transcript.event_ids.push(event_id);
        }
    }

    pub(super) fn membership_matches(&self, cache: &TranscriptCache, children: &Children) -> bool {
        let mut count = 0;
        for entity in children.iter() {
            let Ok((identity, _, _, order)) = self.events.get(entity) else {
                continue;
            };
            let Some(position) = cache.indices.get(&entity).copied() else {
                return false;
            };
            let key = order.map_or((true, identity.sequence), |order| {
                (false, u64::from(order.0))
            });
            if cache.order[position].1 != key {
                return false;
            }
            count += 1;
        }
        count == cache.order.len()
    }

    pub(super) fn update(&self, cache: &mut TranscriptCache, entity: Entity) -> bool {
        let Some(index) = cache.indices.get(&entity).copied() else {
            return false;
        };
        let Ok((identity, content, created_at, order)) = self.events.get(entity) else {
            return false;
        };
        let key = order.map_or((true, identity.sequence), |order| {
            (false, u64::from(order.0))
        });
        if cache.order[index].1 != key {
            return false;
        }
        cache.transcript.messages[index].clone_from(&content.0);
        cache.transcript.created_at[index] = created_at.0.max(0) as u64;
        cache.transcript.event_ids[index].clone_from(&identity.event_id);
        true
    }
}
