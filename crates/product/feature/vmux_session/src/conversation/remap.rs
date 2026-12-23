use bevy_ecs::prelude::Entity;
use vmux_api::session::Message;

use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::TargetBlock;

impl EventMaterializer<'_, '_> {
    pub(super) fn remap(
        &mut self,
        index: &mut EventIndex,
        entity: Entity,
        mapping: &[Option<usize>],
    ) {
        for aliases in index.native_aliases.values_mut() {
            for (target_entity, _, target) in aliases {
                if *target_entity == entity
                    && let Some(slot) = *target
                {
                    *target = mapping.get(slot).copied().flatten();
                }
            }
        }
        for aliases in index.replay_aliases.values_mut() {
            for (target_entity, _, target) in aliases {
                if *target_entity == entity
                    && let Some(slot) = *target
                {
                    *target = mapping.get(slot).copied().flatten();
                }
            }
        }
        for (alias, parent, target) in &self.targets {
            if parent.parent() != entity {
                continue;
            }
            match mapping.get(target.0).copied().flatten() {
                Some(slot) => {
                    self.commands.entity(alias).insert(TargetBlock(slot));
                }
                None => {
                    self.commands.entity(alias).remove::<TargetBlock>();
                }
            }
        }
        let Some(session) = index.event_owners.get(&entity).copied() else {
            return;
        };
        let slots = index.units.entry(session).or_default();
        slots.retain(|(current, _)| *current != entity);
        let length = match self.content.existing.get(entity).map(|content| &content.0) {
            Ok(Message::Assistant { blocks }) => blocks.len(),
            _ => 0,
        };
        for slot in 0..length {
            slots.push((entity, Some(slot)));
        }
        slots.sort_by_key(|(entity, slot)| (index.event_order[entity], *slot));
        index
            .unit_positions
            .retain(|(entity, _), _| index.event_owners.get(entity) != Some(&session));
        for (position, slot) in slots.iter().enumerate() {
            index.unit_positions.insert(*slot, position);
        }
        index
            .claimed_units
            .retain(|(current, _)| *current != entity);
        for aliases in index.native_aliases.values() {
            for (current, source, target) in aliases {
                if *current == entity && (source.is_none() || target.is_some()) {
                    index.claimed_units.insert((*current, *target));
                }
            }
        }
    }
}
