use std::collections::HashMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::entity::EntityHashSet;
use bevy_ecs::prelude::*;
pub use vmux_contract::session::conversation::{Transcript, TranscriptCache, Transcripts};
use vmux_ecs::{CreatedAt, Order};

use super::{AcceptSet, ConversationEvent, EventIdentity, MessageContent, Retired};
use crate::Session;

pub(super) struct TranscriptCachePlugin;

impl Plugin for TranscriptCachePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(rebuild).add_systems(
            Update,
            update.after(AcceptSet).in_set(crate::history::Ready),
        );
    }
}

#[derive(EntityEvent)]
struct RebuildTranscriptCache {
    #[event_target]
    session: Entity,
}

fn update(
    changed_events: Query<
        (Entity, &ChildOf),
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
    changed_children: Query<Entity, (With<Session>, Changed<Children>)>,
    uncached: Query<Entity, (With<Session>, With<Children>, Without<TranscriptCache>)>,
    events: Query<
        (&EventIdentity, &MessageContent, &CreatedAt, Option<&Order>),
        (With<ConversationEvent>, Without<Retired>),
    >,
    mut sessions: Query<(Ref<Children>, Option<&mut TranscriptCache>), With<Session>>,
    mut commands: Commands,
) {
    let mut changed = HashMap::<Entity, Vec<Entity>>::new();
    for (entity, parent) in &changed_events {
        changed.entry(parent.parent()).or_default().push(entity);
    }
    let mut targets = changed.keys().copied().collect::<EntityHashSet>();
    targets.extend(changed_children.iter());
    targets.extend(uncached.iter());
    for session in targets {
        let Ok((children, Some(mut cache))) = sessions.get_mut(session) else {
            if sessions.contains(session) {
                commands.trigger(RebuildTranscriptCache { session });
            }
            continue;
        };
        let mut dirty = false;
        if children.is_changed() {
            let mut count = 0usize;
            for entity in children.iter() {
                let Ok((identity, _, _, order)) = events.get(entity) else {
                    continue;
                };
                let Some(position) = cache.indices.get(&entity).copied() else {
                    dirty = true;
                    break;
                };
                let key = order.map_or((true, identity.sequence), |o| (false, u64::from(o.0)));
                if cache.order[position].1 != key {
                    dirty = true;
                    break;
                }
                count += 1;
            }
            if count != cache.order.len() {
                dirty = true;
            }
        }
        if !dirty {
            for entity in changed.remove(&session).unwrap_or_default() {
                let Some(index) = cache.indices.get(&entity).copied() else {
                    dirty = true;
                    break;
                };
                let Ok((identity, content, created_at, order)) = events.get(entity) else {
                    dirty = true;
                    break;
                };
                let key = order.map_or((true, identity.sequence), |o| (false, u64::from(o.0)));
                if cache.order[index].1 != key {
                    dirty = true;
                    break;
                }
                cache.transcript.messages[index].clone_from(&content.0);
                cache.transcript.created_at[index] = created_at.0.max(0) as u64;
                cache.transcript.event_ids[index].clone_from(&identity.event_id);
            }
        }
        if dirty {
            commands.trigger(RebuildTranscriptCache { session });
        }
    }
}

fn rebuild(
    trigger: On<RebuildTranscriptCache>,
    mut sessions: Query<(&Children, Option<&mut TranscriptCache>), With<Session>>,
    events: Query<
        (&EventIdentity, &MessageContent, &CreatedAt, Option<&Order>),
        (With<ConversationEvent>, Without<Retired>),
    >,
    mut commands: Commands,
) {
    let session = trigger.event_target();
    let Ok((children, cache)) = sessions.get_mut(session) else {
        return;
    };
    let mut items = children
        .iter()
        .filter_map(|entity| {
            let (identity, content, created_at, order) = events.get(entity).ok()?;
            let key = order.map_or((true, identity.sequence), |o| (false, u64::from(o.0)));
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
    let mut owned = match cache {
        Some(mut existing) => {
            existing.order.clear();
            existing.indices.clear();
            existing.transcript.messages.clear();
            existing.transcript.created_at.clear();
            existing.transcript.event_ids.clear();
            for (entity, sequence, message, created_at, event_id) in items {
                let index = existing.order.len();
                existing.indices.insert(entity, index);
                existing.order.push((entity, sequence));
                existing.transcript.messages.push(message);
                existing.transcript.created_at.push(created_at);
                existing.transcript.event_ids.push(event_id);
            }
            return;
        }
        None => TranscriptCache::default(),
    };
    for (entity, sequence, message, created_at, event_id) in items {
        owned.indices.insert(entity, owned.order.len());
        owned.order.push((entity, sequence));
        owned.transcript.messages.push(message);
        owned.transcript.created_at.push(created_at);
        owned.transcript.event_ids.push(event_id);
    }
    commands.entity(session).try_insert(owned);
}
