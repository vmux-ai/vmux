use bevy_ecs::prelude::Entity;
use vmux_api::session::ConversationEvent as SerializedEvent;
use vmux_ecs::{CreatedAt, Order};

use super::index::EventIndex;
use super::materializer::EventMaterializer;
use super::types::{EventSlots, RecordedSequence};
use super::types::{ImportedEvent, MaterializationSource, OperationEvent};
use super::{EventIdentity, Retired};

impl EventMaterializer<'_, '_> {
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
        let (id, op) = (event.event_id, event.client_op_id);
        index.events.insert((session, id.clone()), entity);
        let order = index
            .event_order
            .get(&entity)
            .and_then(|&(n, o)| (!n).then(|| u32::try_from(o).ok().map(Order)).flatten());
        let _ = RecordedSequence::from((
            &mut *index,
            session,
            &identity,
            &event.message,
            order.as_ref(),
        ));
        if let Some(op) = op.clone() {
            index.operations.insert((session, op), entity);
        }
        index.timestamps.insert(entity, timestamp);
        index.identities.insert(entity, identity);
        index.event_owners.insert(entity, session);
        let mut cmd = self.commands.entity(entity);
        if source == MaterializationSource::Operation {
            cmd.insert(OperationEvent);
        } else {
            cmd.insert(ImportedEvent);
        }
        if let Some(origin) = index.sources.get(&session) {
            cmd.insert((origin.kind.clone(), origin.id.clone()));
            index.origins.insert(entity, origin.clone());
        }
        let slots = index.units.entry(session).or_default();
        if !index.unit_positions.contains_key(&(entity, None))
            && !index.unit_positions.contains_key(&(entity, Some(0)))
        {
            for slot in Vec::<Option<usize>>::from(EventSlots(&event.message)) {
                index.unit_positions.insert((entity, slot), slots.len());
                slots.push((entity, slot));
            }
        }
        if source == MaterializationSource::Snapshot && !index.native_bound.contains(&entity) {
            let snap = index.snapshot_events.entry(session).or_default();
            snap.insert(id.clone(), (entity, op.clone()));
        }
        index.entity_keys.insert(entity, (id, op));
    }

    pub(super) fn visibility(&mut self, entity: Entity, retired: bool) {
        if self.retired.get(entity).is_ok() == retired {
            return;
        }
        let Ok(content) = self.existing.get(entity).cloned() else {
            return;
        };
        let mut target = self.commands.entity(entity);
        if retired {
            target.insert((Retired, content));
        } else {
            target.remove::<Retired>().insert(content);
        }
    }
}
