use bevy_ecs::prelude::Entity;
use vmux_api::session::MemberKind;
use vmux_api::session::{
    AssistantBlock, ConversationEvent as SerializedEvent, EventId, MemberId, Message,
};

use super::MessageDelivery;
use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::MaterializationSource;

impl EventMaterializer<'_, '_> {
    pub(super) fn append_split_blocks(
        &mut self,
        index: &mut EventIndex,
        entity: Entity,
        bindings: &mut Vec<(Entity, Option<usize>, Option<usize>)>,
        incoming: &[AssistantBlock],
        native: bool,
    ) {
        let covered = bindings
            .iter()
            .filter_map(|(_, source, _)| *source)
            .max()
            .map_or(0, |last| last + 1);
        if covered >= incoming.len() {
            return;
        }
        let Some(session) = index.event_owners.get(&entity).copied() else {
            return;
        };
        let Some((session_id, _)) = index
            .sessions
            .iter()
            .find(|(_, current)| **current == session)
        else {
            return;
        };
        let session_id = session_id.clone();
        let Some(sequence) = index
            .latest_sequences
            .get(&session)
            .copied()
            .unwrap_or_default()
            .checked_add(1)
        else {
            return;
        };
        let event_id = EventId::new(format!("session:{}:event:{sequence}", session_id.as_str()));
        let mut appended = Vec::with_capacity(incoming.len() - covered);
        for block in &incoming[covered..] {
            appended.push(block.clone());
        }
        let event = SerializedEvent {
            event_id,
            session_id: session_id.clone(),
            actor_id: MemberId::from((&session_id, MemberKind::Agent)),
            client_op_id: None,
            server_seq: sequence,
            created_at_ms: index
                .timestamps
                .get(&entity)
                .map_or(0, |time| time.0.max(0) as u64),
            reply_to: index.latest_users.get(&session).map(|(_, id)| id.clone()),
            message: Message::Assistant { blocks: appended },
        };
        let source = if native {
            MaterializationSource::Native
        } else {
            MaterializationSource::Snapshot
        };
        let Some(new_entity) = self.apply(index, event, MessageDelivery::Committed, source) else {
            return;
        };
        for source_slot in covered..incoming.len() {
            bindings.push((new_entity, Some(source_slot), Some(source_slot - covered)));
        }
    }
}
