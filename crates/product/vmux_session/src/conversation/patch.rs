use bevy_ecs::prelude::Entity;
use vmux_api::session::Message;

use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::{ReplacedEventUnit, SameEventUnit};

impl EventMaterializer<'_, '_> {
    pub(super) fn patch(
        &mut self,
        index: &mut EventIndex,
        bindings: &mut [(Entity, Option<usize>, Option<usize>)],
        message: &Message,
    ) {
        for (entity, source, target) in bindings {
            if self.protected.get(*entity).is_ok() {
                continue;
            }
            let covered = match message {
                Message::Assistant { blocks } => source.is_some_and(|slot| slot < blocks.len()),
                _ => source.is_none(),
            };
            if !covered {
                continue;
            }
            self.visibility(*entity, false);
            let Ok(current) = self.existing.get(*entity) else {
                continue;
            };
            if let (Some(source_slot), None) = (*source, *target) {
                let Message::Assistant { blocks: incoming } = message else {
                    continue;
                };
                let Some(block) = incoming.get(source_slot) else {
                    continue;
                };
                let Message::Assistant {
                    blocks: current_blocks,
                } = &current.0
                else {
                    continue;
                };
                let slot = current_blocks.len();
                if let Ok(mut current) = self.existing.get_mut(*entity)
                    && let Message::Assistant { blocks } = &mut current.0
                {
                    blocks.push(block.clone());
                }
                *target = Some(slot);
                if let Some(session) = index.event_owners.get(entity).copied() {
                    let units = index.units.entry(session).or_default();
                    units.push((*entity, Some(slot)));
                    units.sort_by_key(|(entity, slot)| (index.event_order[entity], *slot));
                    index
                        .unit_positions
                        .retain(|(e, _), _| index.event_owners.get(e) != Some(&session));
                    for (pos, unit) in units.iter().enumerate() {
                        index.unit_positions.insert(*unit, pos);
                    }
                }
                continue;
            }
            if SameEventUnit::from((&current.0, *target, message, *source)).0 {
                continue;
            }
            if let Ok(mut current) = self.existing.get_mut(*entity) {
                let _ = ReplacedEventUnit::from((&mut current.0, *target, message, *source));
            }
        }
    }
}
