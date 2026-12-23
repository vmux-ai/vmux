use bevy_ecs::prelude::Entity;
use vmux_api::session::ConversationEvent as SerializedEvent;
use vmux_ecs::{CreatedAt, Order};

use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::{ImportedEvent, MaterializationSource, OperationEvent};
use super::{EventContent, EventIdentity, Retired};

impl EventMaterializer<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_applied_event(
        &mut self,
        index: &mut EventIndex,
        session: Entity,
        entity: Entity,
        event: SerializedEvent,
        identity: EventIdentity,
        timestamp: CreatedAt,
        source: MaterializationSource,
    ) {
        index
            .events
            .insert((session, event.event_id.clone()), entity);
        let order = index.event_order.get(&entity).and_then(|(native, order)| {
            if *native {
                None
            } else {
                u32::try_from(*order).ok().map(Order)
            }
        });
        index.record_sequence(session, &identity, &event.message, order.as_ref());
        if let Some(client_op_id) = event.client_op_id.clone() {
            index.operations.insert((session, client_op_id), entity);
        }
        index.timestamps.insert(entity, timestamp);
        index.identities.insert(entity, identity);
        index.event_owners.insert(entity, session);
        if source == MaterializationSource::Operation {
            self.commands.entity(entity).insert(OperationEvent);
        } else {
            self.commands.entity(entity).insert(ImportedEvent);
        }
        if let Some(origin) = index.sources.get(&session) {
            self.commands
                .entity(entity)
                .insert((origin.kind.clone(), origin.id.clone()));
            index.origins.insert(entity, origin.clone());
        }
        let slots = index.units.entry(session).or_default();
        if !index.unit_positions.contains_key(&(entity, None))
            && !index.unit_positions.contains_key(&(entity, Some(0)))
        {
            for slot in EventContent::slots(&event.message) {
                index.unit_positions.insert((entity, slot), slots.len());
                slots.push((entity, slot));
            }
        }
        if source == MaterializationSource::Snapshot && !index.native_bound.contains(&entity) {
            index
                .snapshot_events
                .entry(session)
                .or_default()
                .insert(event.event_id.clone(), (entity, event.client_op_id.clone()));
        }
        index
            .entity_keys
            .insert(entity, (event.event_id, event.client_op_id));
    }

    pub(super) fn visibility(&mut self, entity: Entity, retired: bool) {
        if self.retired.get(entity).is_ok() == retired {
            return;
        }
        let Ok(content) = self.content.existing.get(entity) else {
            return;
        };
        let content = content.clone();
        if retired {
            self.commands.entity(entity).insert((Retired, content));
        } else {
            self.commands
                .entity(entity)
                .remove::<Retired>()
                .insert(content);
        }
    }
}
