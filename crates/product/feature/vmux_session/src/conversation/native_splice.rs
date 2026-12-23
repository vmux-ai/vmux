use bevy_ecs::prelude::Entity;
use vmux_api::session::Message;

use super::index::EventIndex;
use super::materializer::EventMaterializer;
use crate::ProviderSessionKey;

impl EventMaterializer<'_, '_> {
    pub(super) fn splice_page(
        &mut self,
        index: &mut EventIndex,
        session: Entity,
        after: usize,
        before: usize,
        message: &Message,
    ) -> Option<(Vec<(Entity, Option<usize>, Option<usize>)>, usize)> {
        let Message::Assistant { blocks: inserted } = message else {
            return None;
        };
        if inserted.is_empty() || after == 0 || after > before {
            return None;
        }
        let units = index.units.get(&session)?;
        let (entity, Some(left)) = *units.get(after - 1)? else {
            return None;
        };
        let (right, Some(at)) = *units.get(after)? else {
            return None;
        };
        let boundary = *units.get(before)?;
        if entity != right
            || left.checked_add(1) != Some(at)
            || self.content.protected.contains(entity)
        {
            return None;
        }
        let mut crossing = Vec::new();
        for (key, aliases) in &index.replay_aliases {
            let left = aliases.iter().any(|(current, _, target)| {
                *current == entity && target.is_some_and(|target| target < at)
            });
            let right = aliases.iter().any(|(current, _, target)| {
                *current == entity && target.is_some_and(|target| target >= at)
            });
            if left && right {
                crossing.push(key.clone());
            }
        }
        let mapping = {
            let mut content = self.content.existing.get_mut(entity).ok()?;
            let Message::Assistant { blocks } = &mut content.0 else {
                return None;
            };
            let mapping = (0..blocks.len())
                .map(|slot| {
                    Some(if slot < at {
                        slot
                    } else {
                        slot + inserted.len()
                    })
                })
                .collect::<Vec<_>>();
            blocks.splice(at..at, inserted.iter().cloned());
            mapping
        };
        self.remap(index, entity, &mapping);
        for key in crossing {
            index.replay_aliases.remove(&key);
            for (alias, parent, record, kind, provider) in &self.replay_records {
                let source = match (kind, provider) {
                    (Some(kind), Some(provider)) => {
                        Some(ProviderSessionKey::from_components(kind, provider))
                    }
                    (None, None) => None,
                    _ => continue,
                };
                if record.0 == key.2
                    && source == key.1
                    && index.event_owners.get(&parent.parent()) == Some(&key.0)
                {
                    self.commands.entity(alias).despawn();
                }
            }
        }
        let boundary = if boundary.0 == entity {
            (
                entity,
                boundary
                    .1
                    .and_then(|slot| mapping.get(slot).copied().flatten()),
            )
        } else {
            boundary
        };
        let next_before = *index.unit_positions.get(&boundary)?;
        let bindings = (0..inserted.len())
            .map(|source| (entity, Some(source), Some(at + source)))
            .collect();
        Some((bindings, next_before))
    }
}
