use bevy_ecs::prelude::Entity;
use vmux_api::session::Message;

use super::EventContent;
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
        let (Message::Assistant { blocks: incoming }, Some((entity, _, _))) =
            (message, bindings.first().copied())
        else {
            return;
        };
        let single_entity = bindings.iter().all(|(current, _, _)| *current == entity);
        if self.content.protected.contains(entity) && single_entity {
            return;
        }
        if incoming.len() == bindings.len()
            && bindings.iter().all(|(e, s, t)| {
                self.content
                    .existing
                    .get(*e)
                    .is_ok_and(|c| EventContent::same_unit(&c.0, *t, message, *s))
            })
        {
            return;
        }
        if single_entity && bindings.iter().any(|(_, _, target)| target.is_none()) {
            for source in 0..incoming.len() {
                if !bindings.iter().any(|(_, c, _)| *c == Some(source)) {
                    bindings.push((entity, Some(source), None));
                }
            }
            return;
        }
        if native && !single_entity {
            self.trim(index, bindings, incoming.len());
        }
        if !single_entity || bindings.iter().any(|(_, _, t)| t.is_none()) {
            self.append_split_blocks(index, entity, bindings, incoming, native);
            return;
        }
        self.replace_assistant_slice(index, entity, bindings, message, incoming, native);
    }
}
