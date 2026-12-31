use bevy_ecs::prelude::Entity;
use vmux_api::session::MemberKind;
use vmux_api::session::{ConversationEvent as SerializedEvent, EventId, MemberId, Message};

use super::MessageDelivery;
use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::EventSlots;
use super::types::MaterializationSource;
use crate::history::Read;

impl EventMaterializer<'_, '_> {
    pub(super) fn append_native_event(
        &mut self,
        index: &mut EventIndex,
        session: Entity,
        read: &Read,
        message: &Message,
        created_at: u64,
    ) -> Vec<(Entity, Option<usize>, Option<usize>)> {
        let prev = index.latest_sequences.get(&session).copied().unwrap_or(0);
        let Some(sequence) = prev.checked_add(1) else {
            return Vec::new();
        };
        let id = EventId::new(format!(
            "session:{}:event:{sequence}",
            read.session.as_str()
        ));
        let is_user = matches!(message, Message::User { .. });
        let _ = self.apply(
            index,
            SerializedEvent {
                event_id: id.clone(),
                session_id: read.session.clone(),
                actor_id: if is_user {
                    MemberId::from((&read.session, MemberKind::Human))
                } else {
                    MemberId::from((&read.session, MemberKind::Agent))
                },
                client_op_id: None,
                server_seq: sequence,
                created_at_ms: created_at,
                reply_to: if is_user {
                    None
                } else {
                    index.latest_users.get(&session).map(|(_, id)| id.clone())
                },
                message: message.clone(),
            },
            MessageDelivery::Committed,
            MaterializationSource::Native,
        );
        let entity = index.events[&(session, id)];
        let mut bindings = Vec::new();
        for slot in Vec::<Option<usize>>::from(EventSlots(message)) {
            bindings.push((entity, slot, slot));
        }
        bindings
    }
}
