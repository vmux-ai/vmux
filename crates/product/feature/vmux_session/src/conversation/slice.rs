use std::collections::HashSet;

use bevy_ecs::prelude::Entity;
use vmux_api::session::{AssistantBlock, Message};

use super::MessageContent;
use super::index::EventIndex;
use super::materializer::EventMaterializer;

impl EventMaterializer<'_, '_> {
    pub(super) fn replace_assistant_slice(
        &mut self,
        index: &mut EventIndex,
        entity: Entity,
        bindings: &mut Vec<(Entity, Option<usize>, Option<usize>)>,
        message: &Message,
        incoming: &[AssistantBlock],
        native: bool,
    ) {
        let Ok(content) = self.existing.get(entity) else {
            return;
        };
        let Message::Assistant { blocks: current } = &content.0 else {
            return;
        };
        let mut targets = Vec::with_capacity(bindings.len());
        for (_, _, target) in bindings.iter() {
            targets.push(target.unwrap());
        }
        targets.sort_unstable();
        targets.dedup();
        let Some(start) = targets.first().copied() else {
            return;
        };
        let end = targets.last().copied().unwrap() + 1;
        if end > current.len() || end - start != targets.len() {
            return;
        }
        if incoming.len() == targets.len() && !Self::slice_reordered(content, bindings, message) {
            return;
        }
        if !native && index.native_bound.contains(&entity) && incoming.len() < targets.len() {
            return;
        }
        let mut replaced = current.clone();
        replaced.splice(start..end, incoming.iter().cloned());
        let next = Message::Assistant { blocks: replaced };
        let mapping = Self::slot_mapping(content, &next, current.len(), start, end, incoming.len());
        if let Ok(mut content) = self.existing.get_mut(entity)
            && content.0 != next
        {
            content.0 = next;
        }
        self.remap(index, entity, &mapping);
        bindings.clear();
        for slot in 0..incoming.len() {
            bindings.push((entity, Some(slot), Some(start + slot)));
        }
    }

    fn slot_mapping(
        old: &MessageContent,
        next: &Message,
        old_len: usize,
        start: usize,
        end: usize,
        incoming_len: usize,
    ) -> Vec<Option<usize>> {
        let mut mapping = Vec::with_capacity(old_len);
        let mut consumed = HashSet::new();
        for old_slot in 0..old_len {
            if old_slot < start {
                mapping.push(Some(old_slot));
                continue;
            }
            if old_slot >= end {
                mapping.push(Some(old_slot - (end - start) + incoming_len));
                continue;
            }
            let mut found = None;
            for new_slot in start..start + incoming_len {
                if !consumed.contains(&new_slot)
                    && old.same_unit(Some(old_slot), next, Some(new_slot))
                {
                    found = Some(new_slot);
                    break;
                }
            }
            if found.is_none() && old_slot - start < incoming_len {
                found = Some(start + old_slot - start);
            }
            if let Some(slot) = found {
                consumed.insert(slot);
            }
            mapping.push(found);
        }
        mapping
    }
}
