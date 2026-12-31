use std::collections::HashSet;
use std::slice;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::session::{ConversationEvent as SerializedEvent, ConversationHistory, EventId};

use super::index::{EventIndex, SessionHistory};
use super::materializer::EventMaterializer;
use super::types::{
    EventSlots, MaterializationSource, Reconciliation, ReplayAlias, SnapshotBatch,
    SnapshotFinished, SnapshotItem, SourceBlock, TargetBlock,
};
use super::{ConversationAppendReceived, MessageDelivery, OperationReceived, SnapshotReceived};

pub(super) struct SnapshotPlugin;

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(begin)
            .add_observer(replay)
            .add_observer(finish)
            .add_observer(append)
            .add_observer(operation);
    }
}

fn begin(request: On<SnapshotReceived>, history: SessionHistory, mut commands: Commands) {
    let mut index = history.index(&HashSet::from([request.session.clone()]), true);
    let Some(session) = index.sessions.get(&request.session).copied() else {
        return;
    };
    let stale = index.snapshot_events.remove(&session).unwrap_or_default();
    let operation = commands
        .spawn((
            vmux_ecs::OperationBundle::named("conversation.snapshot").running(),
            Reconciliation { index },
            SnapshotBatch { stale },
            ChildOf(session),
        ))
        .id();
    let now = vmux_ecs::UnixMillis::now().0.max(0) as u64;
    for event in Vec::<SerializedEvent>::from(ConversationHistory(
        &request.session,
        now,
        &request.messages,
    )) {
        commands.trigger(SnapshotItem {
            operation,
            event: Some(event),
        });
    }
    commands.trigger(SnapshotFinished { operation });
}

fn replay(
    mut request: On<SnapshotItem>,
    mut batches: Query<(&mut Reconciliation, &mut SnapshotBatch)>,
    mut writer: EventMaterializer,
) {
    let Some(event) = request.event_mut().event.take() else {
        return;
    };
    let Ok((mut reconciliation, mut snapshot)) = batches.get_mut(request.operation) else {
        return;
    };
    for id in writer.replay(&mut reconciliation.index, event) {
        snapshot.stale.remove(&id);
    }
}

fn finish(request: On<SnapshotFinished>, batches: Query<&SnapshotBatch>, mut commands: Commands) {
    let Ok(snapshot) = batches.get(request.operation) else {
        return;
    };
    for (entity, _) in snapshot.stale.values() {
        commands.entity(*entity).try_despawn();
    }
    commands.entity(request.operation).despawn();
}

fn append(
    request: On<ConversationAppendReceived>,
    mut state: ParamSet<(SessionHistory, EventMaterializer)>,
) {
    let mut index = state
        .p0()
        .index(&HashSet::from([request.session.clone()]), false);
    if !index.sessions.contains_key(&request.session) {
        return;
    }
    for message in &request.messages {
        state
            .p1()
            .append(&mut index, &request.session, slice::from_ref(message));
    }
}

fn operation(
    request: On<OperationReceived>,
    mut state: ParamSet<(SessionHistory, EventMaterializer)>,
) {
    let mut index = state
        .p0()
        .index(&HashSet::from([request.0.session_id.clone()]), false);
    let _ = state.p1().apply(
        &mut index,
        request.0.clone(),
        MessageDelivery::Committed,
        MaterializationSource::Operation,
    );
}

impl EventMaterializer<'_, '_> {
    fn replay(&mut self, index: &mut EventIndex, event: SerializedEvent) -> Vec<EventId> {
        let Some(session) = index.sessions.get(&event.session_id).copied() else {
            return Vec::new();
        };
        let source = index.sources.get(&session).cloned();
        let key = (session, source.clone(), event.event_id.clone());
        let mut bindings = index.replay_aliases.get(&key).cloned().unwrap_or_default();
        let previous = bindings.clone();
        if bindings.is_empty() {
            let after = index
                .replay_positions
                .get(&session)
                .copied()
                .unwrap_or_default();
            if let Some((found, next)) = self.match_units(
                index,
                (
                    session,
                    source.as_ref(),
                    after..index.units.get(&session).map_or(0, Vec::len),
                    false,
                ),
                &event.message,
            ) {
                bindings = found;
                index.replay_positions.insert(session, next);
            }
        }
        if bindings.is_empty() {
            let Some(entity) = self.apply(
                index,
                event.clone(),
                MessageDelivery::Committed,
                MaterializationSource::Snapshot,
            ) else {
                return Vec::new();
            };
            for slot in Vec::<Option<usize>>::from(EventSlots(&event.message)) {
                bindings.push((entity, slot, slot));
            }
        } else {
            self.resize(index, &mut bindings, &event.message, false);
            self.patch(index, &mut bindings, &event.message);
        }
        let cursor = index.replay_positions.entry(session).or_default();
        for (entity, _, target) in &bindings {
            if let Some(position) = index.unit_positions.get(&(*entity, *target)) {
                *cursor = (*cursor).max(position + 1);
            }
        }
        if previous != bindings || !index.replay_aliases.contains_key(&key) {
            for (alias, parent, record, kind, provider) in &self.replay_records {
                let matches_source = match (&source, kind, provider) {
                    (Some(source), Some(kind), Some(provider)) => {
                        kind == &source.kind && provider == &source.id
                    }
                    (None, None, None) => true,
                    _ => false,
                };
                if record.0 == key.2
                    && matches_source
                    && index.event_owners.get(&parent.parent()) == Some(&session)
                {
                    self.commands.entity(alias).despawn();
                }
            }
            for (entity, source_slot, target_slot) in &bindings {
                let mut alias = self
                    .commands
                    .spawn((ReplayAlias(event.event_id.clone()), ChildOf(*entity)));
                if let Some(source) = &source {
                    alias.insert((source.kind.clone(), source.id.clone()));
                }
                if let Some(slot) = source_slot {
                    alias.insert(SourceBlock(*slot));
                }
                if let Some(slot) = target_slot {
                    alias.insert(TargetBlock(*slot));
                }
            }
            index.replay_aliases.insert(key, bindings.clone());
        }
        let mut ids = Vec::new();
        for (entity, _, _) in bindings {
            let id = index.identities[&entity].event_id.clone();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }
}
