use bevy_ecs::prelude::Entity;
use vmux_api::session::{ConversationEvent as SerializedEvent, EventId, MemberId, Message};

use super::MessageDelivery;
use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::MaterializationSource;
use crate::SessionId;

impl EventMaterializer<'_, '_> {
    pub(super) fn append(
        &mut self,
        index: &mut EventIndex,
        session_id: &SessionId,
        messages: &[Message],
    ) {
        let Some(session) = index.sessions.get(session_id).copied() else {
            return;
        };
        let mut sequence = index
            .latest_sequences
            .get(&session)
            .copied()
            .unwrap_or_default();
        let mut reply_to = index
            .latest_users
            .get(&session)
            .map(|(_, event_id)| event_id.clone());
        let created_at = vmux_ecs::UnixMillis::now().0.max(0) as u64;
        for (offset, message) in messages.iter().enumerate() {
            sequence = sequence.saturating_add(1);
            let event_id =
                EventId::new(format!("session:{}:event:{sequence}", session_id.as_str()));
            let is_user = matches!(message, Message::User { .. });
            let event = SerializedEvent {
                event_id: event_id.clone(),
                session_id: session_id.clone(),
                actor_id: if is_user {
                    MemberId::local(session_id)
                } else {
                    MemberId::agent(session_id)
                },
                client_op_id: None,
                server_seq: sequence,
                created_at_ms: created_at.saturating_add(offset as u64),
                reply_to: if is_user { None } else { reply_to.clone() },
                message: message.clone(),
            };
            let _ = self.apply(
                index,
                event,
                MessageDelivery::Committed,
                MaterializationSource::Snapshot,
            );
            if is_user {
                reply_to = Some(event_id);
            }
        }
    }

    pub(super) fn normalize_snapshot_event(
        index: &EventIndex,
        session: Entity,
        event: &mut SerializedEvent,
    ) -> Option<()> {
        let current_source = index.sources.get(&session);
        let incompatible = index
            .events
            .get(&(session, event.event_id.clone()))
            .is_some_and(|entity| {
                index
                    .origins
                    .get(entity)
                    .is_some_and(|origin| Some(origin) != current_source)
            });
        if incompatible {
            let mut sequence = index
                .latest_sequences
                .get(&session)
                .copied()
                .unwrap_or_default();
            loop {
                sequence = sequence.checked_add(1)?;
                let id = EventId::new(format!(
                    "session:{}:event:{sequence}",
                    event.session_id.as_str()
                ));
                if index.events.contains_key(&(session, id.clone())) {
                    continue;
                }
                event.event_id = id;
                event.server_seq = sequence;
                break;
            }
        }
        if let Some(reply) = &event.reply_to {
            let key = (session, current_source.cloned(), reply.clone());
            if let Some(bindings) = index.replay_aliases.get(&key)
                && let Some((entity, _, _)) = bindings.first()
                && let Some(identity) = index.identities.get(entity)
            {
                event.reply_to = Some(identity.event_id.clone());
            }
        }
        Some(())
    }
}
