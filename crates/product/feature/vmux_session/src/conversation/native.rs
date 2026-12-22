use std::collections::HashSet;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::session::Message;
use vmux_ecs::Order;

use super::NativeAlias;
use super::history_index::{NativeBatch, NativeBatchAnchoring};
use super::index::{EventIndex, SessionHistory};
use super::materializer::EventMaterializer;
use super::types::{FileSources, NativeFinished, NativeItem, NativeReceived, Reconciliation};
use crate::history::{Applied, Committed, Read};

pub(super) struct NativePlugin;

impl Plugin for NativePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(begin)
            .add_observer(apply)
            .add_observer(finish);
    }
}

fn begin(
    request: On<NativeReceived>,
    history: SessionHistory,
    files: FileSources,
    windows: Query<&crate::history::Window>,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    let mut index = history.index(&HashSet::from([request.read.session.clone()]), true);
    let Some(session) = index.session(&request.read.session) else {
        return;
    };
    if let Some(page) = request.page
        && !windows.get(session).is_ok_and(|window| {
            window.generation == page.generation
                && window.request_id == page.request_id
                && window.loading
                && window.before == Some(page.before)
        })
    {
        committed.write(Committed {
            operation: request.operation,
            result: Ok(false),
        });
        return;
    }
    let file = if let Some(facts) = &request.file {
        let Some(prepared) = files.prepare(session, &request.read, facts) else {
            commands.entity(request.operation).insert(Applied);
            committed.write(Committed {
                operation: request.operation,
                result: Err("history file generation exhausted".into()),
            });
            return;
        };
        Some(prepared)
    } else {
        None
    };
    if let Some(page) = request.page
        && file
            .as_ref()
            .is_none_or(|(_, state)| state.generation != page.generation)
    {
        committed.write(Committed {
            operation: request.operation,
            result: Ok(false),
        });
        return;
    }
    let mut entries = Vec::with_capacity(request.entries.len());
    for (position, (external, message)) in request.entries.iter().enumerate() {
        let identity = if let Some(external) = external {
            Some((NativeAlias::external(), external.clone()))
        } else if let (Some(facts), Some((_, state))) = (&request.file, &file) {
            let (offset, subrecord) = facts.positions[position];
            Some((
                NativeAlias::file(state.generation, offset, subrecord),
                "file".into(),
            ))
        } else {
            None
        };
        entries.push((identity, message));
    }
    if !index.admits(session, &request.read, &entries) {
        commands.entity(request.operation).insert(Applied);
        committed.write(Committed {
            operation: request.operation,
            result: Err("history sequence exhausted".into()),
        });
        return;
    }
    let timestamp = if entries.iter().any(|(id, _)| id.is_some()) {
        request.updated_at.max(0) as u64
    } else {
        vmux_ecs::UnixMillis::now().0.max(0) as u64
    };
    let mut batch = NativeBatch {
        file,
        before: request.file.as_ref().and_then(|file| file.before),
        page: request.page,
        timestamp,
        original: index.events.values().copied().collect(),
        page_limit: None,
        right_anchor: None,
        incoming: Vec::new(),
    };
    batch.anchor(&mut index, session, &request.read);
    commands
        .entity(request.operation)
        .insert((Reconciliation { index }, batch));
    for (identity, message) in entries {
        commands.trigger(NativeItem {
            operation: request.operation,
            identity,
            message: message.clone(),
        });
    }
    commands.trigger(NativeFinished {
        operation: request.operation,
    });
}

fn apply(
    request: On<NativeItem>,
    mut batches: Query<(&ChildOf, &Read, &mut Reconciliation, &mut NativeBatch)>,
    mut writer: EventMaterializer,
) {
    let Ok((parent, read, mut reconciliation, mut batch)) = batches.get_mut(request.operation)
    else {
        return;
    };
    let index = &mut reconciliation.index;
    let bindings = writer.native(
        index,
        read,
        request.identity.as_ref(),
        &request.message,
        batch.timestamp,
        &mut batch.page_limit,
    );
    if batch.page.is_none() {
        return;
    }
    let session = parent.parent();
    for (entity, _, _) in bindings {
        if batch.incoming.last() != Some(&entity) {
            batch.incoming.push(entity);
        }
        if matches!(request.message, Message::User { .. }) {
            index.latest_users.insert(
                session,
                (
                    index.event_order[&entity],
                    index.identities[&entity].event_id.clone(),
                ),
            );
        }
    }
}

fn finish(
    request: On<NativeFinished>,
    mut batches: Query<(&ChildOf, &Read, &Reconciliation, &mut NativeBatch)>,
    windows: Query<&crate::history::Window>,
    orders: Query<&Order>,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    let Ok((parent, read, reconciliation, mut batch)) = batches.get_mut(request.operation) else {
        return;
    };
    let session = parent.parent();
    if batch.page.is_some()
        && batch
            .incoming
            .iter()
            .any(|entity| !batch.original.contains(entity))
    {
        let Some(changes) =
            reconciliation
                .index
                .page_order(&batch.original, &batch.incoming, batch.right_anchor)
        else {
            commands
                .entity(request.operation)
                .remove::<(Reconciliation, NativeBatch)>();
            committed.write(Committed {
                operation: request.operation,
                result: Err("history order exhausted".into()),
            });
            return;
        };
        for (entity, order) in changes {
            if orders.get(entity).ok() != Some(&order) {
                commands.entity(entity).insert(order);
            }
        }
    }
    if let Some((entity, state)) = batch.file.take() {
        let previous = if entity.is_some() {
            windows.get(session).ok().cloned()
        } else {
            None
        };
        commands
            .entity(session)
            .insert(crate::history::Window::observe(
                previous,
                state.generation,
                batch.before,
                batch.page,
            ));
        if let Some(entity) = entity {
            commands.entity(entity).insert(state);
        } else {
            commands.spawn((
                state,
                read.source.kind.clone(),
                read.source.id.clone(),
                ChildOf(session),
            ));
        }
    }
    commands
        .entity(request.operation)
        .insert(Applied)
        .remove::<(Reconciliation, NativeBatch)>();
    committed.write(Committed {
        operation: request.operation,
        result: Ok(true),
    });
}

impl EventMaterializer<'_, '_> {
    fn native(
        &mut self,
        index: &mut EventIndex,
        read: &Read,
        identity: Option<&(NativeAlias, String)>,
        message: &Message,
        created_at: u64,
        page_limit: &mut Option<usize>,
    ) -> Vec<(Entity, Option<usize>, Option<usize>)> {
        let Some(session) = index.session(&read.session) else {
            return Vec::new();
        };
        let key = identity.map(|(alias, id)| (session, read.source.clone(), *alias, id.clone()));
        let mut bindings = key
            .as_ref()
            .and_then(|key| index.native_aliases.get(key))
            .cloned()
            .unwrap_or_default();
        let previous = bindings.clone();
        if bindings.is_empty() && identity.is_some() {
            let after = index
                .native_positions
                .get(&session)
                .copied()
                .unwrap_or_default();
            let before =
                (*page_limit).unwrap_or_else(|| index.units.get(&session).map_or(0, Vec::len));
            if let Some((found, next)) = self.match_units(
                index,
                (session, Some(&read.source), after..before, true),
                message,
            ) {
                bindings = found;
                index.native_positions.insert(session, next);
            }
        }
        if bindings.is_empty()
            && let Some(before) = *page_limit
        {
            let after = index
                .native_positions
                .get(&session)
                .copied()
                .unwrap_or_default();
            if let Some((spliced, next_before)) =
                self.splice_page(index, session, after, before, message)
            {
                bindings = spliced;
                *page_limit = Some(next_before);
            }
        }
        if bindings.is_empty() {
            bindings = self.append_native_event(index, session, read, message, created_at);
        } else {
            self.resize(index, &mut bindings, message, true);
            self.patch(index, &mut bindings, message);
        }
        self.bind_native_units(index, session, read, key, &previous, &bindings, *page_limit);
        bindings
    }
}
