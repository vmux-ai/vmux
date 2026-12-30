use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::{ClientOpId, EventId};
use vmux_ecs::{CreatedAt, IdentityIndex, Order};

use super::types::{ReplayAlias, SourceBlock, TargetBlock};
use super::{
    ConversationEvent, EventIdentity, MaterializedEvent, MessageContent, NativeAlias, SnapshotEvent,
};
use crate::{ProviderKind, ProviderSessionId, ProviderSessionKey, Session, SessionId};

#[derive(SystemParam)]
pub(super) struct SessionHistory<'w, 's> {
    pub(super) sessions: Query<
        'w,
        's,
        (
            Entity,
            &'static SessionId,
            Option<&'static Children>,
            Option<&'static ProviderKind>,
            Option<&'static ProviderSessionId>,
        ),
        With<Session>,
    >,
    pub(super) identities: Res<'w, IdentityIndex<SessionId, Session>>,
    pub(super) existing: Query<
        'w,
        's,
        (
            Entity,
            &'static EventIdentity,
            &'static MessageContent,
            &'static CreatedAt,
            Has<SnapshotEvent>,
            Option<&'static Order>,
            Option<&'static ProviderKind>,
            Option<&'static ProviderSessionId>,
        ),
        (With<ConversationEvent>, With<MaterializedEvent>),
    >,
    pub(super) aliases: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Name,
            &'static NativeAlias,
            &'static ProviderKind,
            &'static ProviderSessionId,
            Option<&'static SourceBlock>,
            Option<&'static TargetBlock>,
        ),
        With<NativeAlias>,
    >,
    pub(super) replays: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static ReplayAlias,
            Option<&'static ProviderKind>,
            Option<&'static ProviderSessionId>,
            Option<&'static SourceBlock>,
            Option<&'static TargetBlock>,
        ),
    >,
}

impl SessionHistory<'_, '_> {
    pub(super) fn index(&self, requested: &HashSet<SessionId>, reconcile: bool) -> EventIndex {
        let mut index = EventIndex::default();
        self.include_sessions(requested, reconcile, &mut index);
        if !reconcile {
            return index;
        }
        for slots in index.units.values_mut() {
            slots.sort_by_key(|(entity, slot)| (index.event_order[entity], *slot));
        }
        for slots in index.units.values() {
            for (position, slot) in slots.iter().enumerate() {
                index.unit_positions.insert(*slot, position);
            }
        }
        self.include_native_aliases(&mut index);
        self.include_replay_aliases(&mut index);
        for aliases in index.native_aliases.values_mut() {
            aliases.sort_by_key(|(_, source, _)| *source);
        }
        for aliases in index.replay_aliases.values_mut() {
            aliases.sort_by_key(|(_, source, _)| *source);
        }
        index
    }

    fn include_native_aliases(&self, index: &mut EventIndex) {
        for (record, parent, name, alias, kind, provider, source_slot, target_slot) in &self.aliases
        {
            let entity = parent.parent();
            let Some(session) = index.event_owners.get(&entity).copied() else {
                continue;
            };
            let source = ProviderSessionKey::from_components(kind, provider);
            index
                .native_entities
                .entry((session, source.clone(), *alias, name.as_str().to_string()))
                .or_default()
                .push(record);
            let source_slot = source_slot.map(|slot| slot.0);
            let target_slot = target_slot.map(|slot| slot.0);
            index
                .native_aliases
                .entry((session, source, *alias, name.as_str().to_string()))
                .or_default()
                .push((entity, source_slot, target_slot));
            index.claimed_units.insert((entity, target_slot));
            index.native_bound.insert(entity);
        }
    }

    fn include_replay_aliases(&self, index: &mut EventIndex) {
        for (parent, alias, kind, provider, source_slot, target_slot) in &self.replays {
            let entity = parent.parent();
            let Some(session) = index.event_owners.get(&entity).copied() else {
                continue;
            };
            let source = match (kind, provider) {
                (Some(kind), Some(provider)) => {
                    Some(ProviderSessionKey::from_components(kind, provider))
                }
                _ => None,
            };
            index
                .replay_aliases
                .entry((session, source, alias.0.clone()))
                .or_default()
                .push((
                    entity,
                    source_slot.map(|slot| slot.0),
                    target_slot.map(|slot| slot.0),
                ));
        }
    }
}

#[derive(Default)]
pub(super) struct EventIndex {
    pub(super) sessions: HashMap<SessionId, Entity>,
    pub(super) events: HashMap<(Entity, EventId), Entity>,
    pub(super) operations: HashMap<(Entity, ClientOpId), Entity>,
    pub(super) entity_keys: HashMap<Entity, (EventId, Option<ClientOpId>)>,
    pub(super) timestamps: HashMap<Entity, CreatedAt>,
    pub(super) snapshot_events: HashMap<Entity, HashMap<EventId, (Entity, Option<ClientOpId>)>>,
    pub(super) latest_sequences: HashMap<Entity, u64>,
    pub(super) latest_users: HashMap<Entity, ((bool, u64), EventId)>,
    pub(super) native_aliases: HashMap<
        (Entity, ProviderSessionKey, NativeAlias, String),
        Vec<(Entity, Option<usize>, Option<usize>)>,
    >,
    pub(super) native_entities:
        HashMap<(Entity, ProviderSessionKey, NativeAlias, String), Vec<Entity>>,
    pub(super) native_bound: HashSet<Entity>,
    pub(super) identities: HashMap<Entity, EventIdentity>,
    pub(super) event_order: HashMap<Entity, (bool, u64)>,
    pub(super) native_positions: HashMap<Entity, usize>,
    pub(super) event_owners: HashMap<Entity, Entity>,
    pub(super) units: HashMap<Entity, Vec<(Entity, Option<usize>)>>,
    pub(super) claimed_units: HashSet<(Entity, Option<usize>)>,
    pub(super) replay_aliases: HashMap<
        (Entity, Option<ProviderSessionKey>, EventId),
        Vec<(Entity, Option<usize>, Option<usize>)>,
    >,
    pub(super) replay_positions: HashMap<Entity, usize>,
    pub(super) sources: HashMap<Entity, ProviderSessionKey>,
    pub(super) origins: HashMap<Entity, ProviderSessionKey>,
    pub(super) unit_positions: HashMap<(Entity, Option<usize>), usize>,
}
