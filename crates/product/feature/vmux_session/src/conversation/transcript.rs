use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
pub use vmux_contract::session::conversation::{Transcript, TranscriptCache, Transcripts};
use vmux_ecs::{CreatedAt, Order};

use super::{ConversationEvent, EventIdentity, MessageContent, Retired};
use crate::Session;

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
    pub(super) changed_children: Query<'w, 's, Entity, (With<Session>, Changed<Children>)>,
    pub(super) uncached:
        Query<'w, 's, Entity, (With<Session>, With<Children>, Without<TranscriptCache>)>,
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
