use bevy_ecs::prelude::Entity;
use vmux_api::session::Message;

use super::MessageContentUnits;
use super::index::EventIndex;
use super::materializer::EventMaterializer;

impl EventMaterializer<'_, '_> {
    pub(super) fn resize(
        &mut self,
        index: &mut EventIndex,
        bindings: &mut Vec<(Entity, Option<usize>, Option<usize>)>,
        message: &Message,
        native: bool,
    ) {
        let Message::Assistant { blocks: incoming } = message else {
            return;
        };
        let Some((entity, _, _)) = bindings.first().copied() else {
            return;
        };
        if self.protected.get(entity).is_ok()
            && bindings.iter().all(|(current, _, _)| *current == entity)
        {
            return;
        }
        if incoming.len() == bindings.len()
            && bindings.iter().all(|(entity, source, target)| {
                self.existing
                    .get(*entity)
                    .is_ok_and(|content| content.same_unit(*target, message, *source))
            })
        {
            return;
        }
        if bindings.iter().all(|(current, _, _)| *current == entity)
            && bindings.iter().any(|(_, _, target)| target.is_none())
        {
            for source in 0..incoming.len() {
                if !bindings
                    .iter()
                    .any(|(_, current, _)| *current == Some(source))
                {
                    bindings.push((entity, Some(source), None));
                }
            }
            return;
        }
        if native && bindings.iter().any(|(current, _, _)| *current != entity) {
            self.trim(index, bindings, incoming.len());
        }
        if bindings
            .iter()
            .any(|(current, _, target)| *current != entity || target.is_none())
        {
            self.append_split_blocks(index, entity, bindings, incoming, native);
            return;
        }
        self.replace_assistant_slice(index, entity, bindings, message, incoming, native);
    }
}
