use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::Entity;
use vmux_api::session::Message;

use super::index::EventIndex;
use super::materializer::EventMaterializer;

impl EventMaterializer<'_, '_> {
    pub(super) fn trim(
        &mut self,
        index: &mut EventIndex,
        bindings: &mut [(Entity, Option<usize>, Option<usize>)],
        length: usize,
    ) {
        let mut removed = HashMap::<Entity, HashSet<usize>>::new();
        for (entity, source, target) in bindings.iter() {
            if source.is_none_or(|slot| slot < length)
                || self.imported.get(*entity).is_err()
                || self.content.protected.get(*entity).is_ok()
            {
                continue;
            }
            let Some(slot) = *target else {
                continue;
            };
            let mut shared = false;
            for other in index.native_aliases.values() {
                if other == bindings {
                    continue;
                }
                for (owner, source, target) in other {
                    if owner == entity && (source.is_none() || *target == Some(slot)) {
                        shared = true;
                        break;
                    }
                }
                if shared {
                    break;
                }
            }
            if !shared {
                removed.entry(*entity).or_default().insert(slot);
            }
        }
        for (entity, removed) in removed {
            let Ok(content) = self.content.existing.get(entity) else {
                continue;
            };
            let Message::Assistant { blocks } = &content.0 else {
                continue;
            };
            let mut next = Vec::with_capacity(blocks.len().saturating_sub(removed.len()));
            let mut mapping = Vec::with_capacity(blocks.len());
            for (slot, block) in blocks.iter().enumerate() {
                if removed.contains(&slot) {
                    mapping.push(None);
                } else {
                    mapping.push(Some(next.len()));
                    next.push(block.clone());
                }
            }
            if next.is_empty() {
                self.visibility(entity, true);
                continue;
            }
            if let Ok(mut content) = self.content.existing.get_mut(entity) {
                content.0 = Message::Assistant { blocks: next };
            }
            self.remap(index, entity, &mapping);
            for (owner, _, target) in bindings.iter_mut() {
                if *owner == entity
                    && let Some(slot) = *target
                {
                    *target = mapping.get(slot).copied().flatten();
                }
            }
        }
    }
}
