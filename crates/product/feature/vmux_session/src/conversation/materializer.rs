use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::ConversationEvent as SerializedEvent;
use vmux_ecs::CreatedAt;

use super::index::EventIndex;
use super::types::{
    ImportedEvent, MaterializationSource, OperationEvent, ReplayAlias, TargetBlock,
};
use super::{
    ConversationEvent, EventIdentity, MaterializedEvent, MessageContent, MessageDelivery, Retired,
    SnapshotEvent,
};
use crate::{ProviderKind, ProviderSessionId};

#[derive(SystemParam)]
pub(super) struct EventMaterializer<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
    pub(super) existing: Query<'w, 's, &'static mut MessageContent, With<ConversationEvent>>,
    pub(super) targets: Query<'w, 's, (Entity, &'static ChildOf, &'static TargetBlock)>,
    pub(super) replay_records: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static ReplayAlias,
            Option<&'static ProviderKind>,
            Option<&'static ProviderSessionId>,
        ),
    >,
    pub(super) imported: Query<'w, 's, (), With<ImportedEvent>>,
    pub(super) protected: Query<'w, 's, (), With<OperationEvent>>,
    pub(super) retired: Query<'w, 's, (), With<Retired>>,
}

impl EventMaterializer<'_, '_> {
    pub(super) fn apply(
        &mut self,
        index: &mut EventIndex,
        mut event: SerializedEvent,
        delivery: MessageDelivery,
        source: MaterializationSource,
    ) -> Option<Entity> {
        let session = index.session(&event.session_id)?;
        if source == MaterializationSource::Snapshot {
            Self::normalize_snapshot_event(index, session, &mut event)?;
        }
        let existing = index
            .events
            .get(&(session, event.event_id.clone()))
            .copied()
            .or_else(|| {
                event
                    .client_op_id
                    .as_ref()
                    .and_then(|id| index.operations.get(&(session, id.clone())).copied())
            });
        let identity = EventIdentity::from_event(&event);
        let (entity, timestamp) = self.upsert_event_entity(
            index, session, existing, &event, &identity, delivery, source,
        );
        self.record_applied_event(index, session, entity, event, identity, timestamp, source);
        Some(entity)
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_event_entity(
        &mut self,
        index: &mut EventIndex,
        session: Entity,
        existing: Option<Entity>,
        event: &SerializedEvent,
        identity: &EventIdentity,
        delivery: MessageDelivery,
        source: MaterializationSource,
    ) -> (Entity, CreatedAt) {
        let mut timestamp = CreatedAt(i64::try_from(event.created_at_ms).unwrap_or(i64::MAX));
        let Some(entity) = existing else {
            let mut entity_commands = self.commands.spawn((
                ConversationEvent,
                MaterializedEvent,
                identity.clone(),
                timestamp,
                MessageContent(event.message.clone()),
                delivery,
                ChildOf(session),
            ));
            if source == MaterializationSource::Snapshot {
                entity_commands.insert(SnapshotEvent);
            }
            return (entity_commands.id(), timestamp);
        };
        if let Some((event_id, client_op_id)) = index.entity_keys.remove(&entity) {
            index.events.remove(&(session, event_id));
            if let Some(client_op_id) = client_op_id {
                index.operations.remove(&(session, client_op_id));
            }
        }
        if source == MaterializationSource::Snapshot {
            timestamp = index.timestamps.get(&entity).copied().unwrap_or(timestamp);
        }
        let mut entity_commands = self.commands.entity(entity);
        entity_commands.insert((
            identity.clone(),
            timestamp,
            MessageContent(event.message.clone()),
            delivery,
        ));
        if source == MaterializationSource::Snapshot && !index.native_bound.contains(&entity) {
            entity_commands.insert(SnapshotEvent);
        } else {
            entity_commands.remove::<SnapshotEvent>();
        }
        (entity, timestamp)
    }
}
