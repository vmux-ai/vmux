use std::collections::HashSet;

use bevy_ecs::prelude::Entity;
use vmux_api::session::{AssistantBlock, Message};

use super::MessageContent;
use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::SameEventUnit;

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
        let mut mapping = vec![None; old_len];
        let mut consumed = HashSet::new();
        for (old_slot, mapped) in mapping.iter_mut().enumerate() {
            if old_slot < start {
                *mapped = Some(old_slot);
            } else if old_slot >= end {
                *mapped = Some(old_slot - (end - start) + incoming_len);
            }
        }
        for (old_slot, mapped) in mapping.iter_mut().enumerate().take(end).skip(start) {
            for new_slot in start..start + incoming_len {
                if !consumed.contains(&new_slot)
                    && SameEventUnit::from((&old.0, Some(old_slot), next, Some(new_slot))).0
                {
                    *mapped = Some(new_slot);
                    consumed.insert(new_slot);
                    break;
                }
            }
        }
        for (old_slot, mapped) in mapping.iter_mut().enumerate().take(end).skip(start) {
            if mapped.is_some() {
                continue;
            }
            let fallback = start + (old_slot - start);
            let assigned = if old_slot - start < incoming_len && !consumed.contains(&fallback) {
                Some(fallback)
            } else {
                (start..start + incoming_len).find(|new_slot| !consumed.contains(new_slot))
            };
            if let Some(slot) = assigned {
                consumed.insert(slot);
                *mapped = Some(slot);
            }
        }
        mapping
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_mapping_avoids_colliding_onto_consumed_slot_on_reorder_and_edit() {
        let old = MessageContent(Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("A".into()),
                AssistantBlock::Text("B".into()),
            ],
        });
        let next = Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("B_edited".into()),
                AssistantBlock::Text("A".into()),
            ],
        };
        assert_eq!(
            EventMaterializer::slot_mapping(&old, &next, 2, 0, 2, 2),
            vec![Some(1), Some(0)]
        );

        let padded_old = MessageContent(Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("P".into()),
                AssistantBlock::Text("A".into()),
                AssistantBlock::Text("B".into()),
                AssistantBlock::Text("Q".into()),
            ],
        });
        let padded_next = Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("P".into()),
                AssistantBlock::Text("B_edited".into()),
                AssistantBlock::Text("A".into()),
                AssistantBlock::Text("Q".into()),
            ],
        };
        assert_eq!(
            EventMaterializer::slot_mapping(&padded_old, &padded_next, 4, 1, 3, 2),
            vec![Some(0), Some(2), Some(1), Some(3)]
        );

        let shrinking_old = MessageContent(Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("A".into()),
                AssistantBlock::Text("B".into()),
                AssistantBlock::Text("C".into()),
            ],
        });
        assert_eq!(
            EventMaterializer::slot_mapping(&shrinking_old, &next, 3, 0, 3, 2),
            vec![Some(1), Some(0), None]
        );

        let moved_old = MessageContent(Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("X".into()),
                AssistantBlock::Text("A".into()),
            ],
        });
        let moved_next = Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("A".into()),
                AssistantBlock::Text("Y".into()),
            ],
        };
        assert_eq!(
            EventMaterializer::slot_mapping(&moved_old, &moved_next, 2, 0, 2, 2),
            vec![Some(1), Some(0)]
        );
    }
}
