use bevy_ecs::prelude::Entity;
use vmux_api::session::Message;

use super::MessageContent;
use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::{EventSlots, SameEventUnit};
use crate::ProviderSessionKey;

impl EventMaterializer<'_, '_> {
    pub(super) fn match_units(
        &self,
        index: &EventIndex,
        selection: (
            Entity,
            Option<&ProviderSessionKey>,
            std::ops::Range<usize>,
            bool,
        ),
        message: &Message,
    ) -> Option<(Vec<(Entity, Option<usize>, Option<usize>)>, usize)> {
        let (session, source, range, unclaimed) = selection;
        let candidates = index.units.get(&session)?;
        let incoming = Vec::<Option<usize>>::from(EventSlots(message));
        if incoming.is_empty() {
            return None;
        }
        for start in range.clone() {
            if start + incoming.len() > range.end {
                break;
            }
            let Some(window) = candidates.get(start..start + incoming.len()) else {
                break;
            };
            let mut bindings = Vec::with_capacity(incoming.len());
            for ((entity, target), source_slot) in window.iter().zip(&incoming) {
                if unclaimed && index.claimed_units.contains(&(*entity, *target)) {
                    break;
                }
                if index
                    .origins
                    .get(entity)
                    .is_some_and(|origin| Some(origin) != source)
                {
                    break;
                }
                let Ok(content) = self.existing.get(*entity) else {
                    break;
                };
                if !SameEventUnit::from((&content.0, *target, message, *source_slot)).0 {
                    break;
                }
                bindings.push((*entity, *source_slot, *target));
            }
            if bindings.len() == incoming.len() {
                return Some((bindings, start + incoming.len()));
            }
        }
        None
    }

    pub(super) fn slice_reordered(
        content: &MessageContent,
        bindings: &[(Entity, Option<usize>, Option<usize>)],
        message: &Message,
    ) -> bool {
        for (_, source, target) in bindings {
            if SameEventUnit::from((&content.0, *target, message, *source)).0 {
                continue;
            }
            for (_, _, other_target) in bindings {
                if other_target != target
                    && SameEventUnit::from((&content.0, *other_target, message, *source)).0
                {
                    return true;
                }
            }
        }
        false
    }
}
