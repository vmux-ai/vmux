use bevy_ecs::prelude::*;

use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::{SourceBlock, TargetBlock};
use super::{NativeAlias, SnapshotEvent};
use crate::ProviderSessionKey;
use crate::history::Read;

impl EventMaterializer<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind_native_units(
        &mut self,
        index: &mut EventIndex,
        session: Entity,
        read: &Read,
        key: Option<(Entity, ProviderSessionKey, NativeAlias, String)>,
        previous: &[(Entity, Option<usize>, Option<usize>)],
        bindings: &[(Entity, Option<usize>, Option<usize>)],
        page_limit: Option<usize>,
    ) {
        let cursor = index.native_positions.entry(session).or_default();
        for (entity, _, target) in bindings {
            if let Some(position) = index.unit_positions.get(&(*entity, *target))
                && page_limit.is_none_or(|before| *position < before)
            {
                *cursor = (*cursor).max(position + 1);
            }
        }
        for (entity, _, target) in bindings {
            if let Some(identity) = index.identities.get(entity)
                && let Some(events) = index.snapshot_events.get_mut(&session)
            {
                events.remove(&identity.event_id);
            }
            self.commands.entity(*entity).remove::<SnapshotEvent>();
            index.native_bound.insert(*entity);
            index.claimed_units.insert((*entity, *target));
        }
        if let Some(key) = key
            && (!index.native_aliases.contains_key(&key) || previous != bindings)
        {
            if let Some(aliases) = index.native_entities.remove(&key) {
                for alias in aliases {
                    self.commands.entity(alias).despawn();
                }
            }
            let mut entities = Vec::new();
            for (entity, source_slot, target_slot) in bindings {
                let mut alias = self.commands.spawn((
                    key.2,
                    Name::new(key.3.clone()),
                    read.source.kind.clone(),
                    read.source.id.clone(),
                    ChildOf(*entity),
                ));
                if let Some(slot) = source_slot {
                    alias.insert(SourceBlock(*slot));
                }
                if let Some(slot) = target_slot {
                    alias.insert(TargetBlock(*slot));
                }
                entities.push(alias.id());
            }
            index.native_entities.insert(key.clone(), entities);
            index.native_aliases.insert(key, bindings.to_vec());
        }
    }
}
