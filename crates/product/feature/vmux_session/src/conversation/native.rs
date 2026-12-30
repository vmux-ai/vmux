use std::collections::HashSet;
use std::mem;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::session::Message;
use vmux_ecs::{Order, UnixMillis};

use super::history_index::{NativeBatch, NativeCommit, NativePageOrder, PageOrderPlugin};
use super::index::{EventIndex, SessionHistory};
use super::materializer::EventMaterializer;
use super::types::{
    EventSlotCount, FileHistory, NativeFinished, NativeItem, NativeReceived, Reconciliation,
};
use super::{NativeAlias, NativeFileAlias};
use crate::history::{Applied, Boundary, Committed, Page, Read, Window};
use crate::{ProviderKind, ProviderSessionId};

pub(super) struct NativePlugin;

impl Plugin for NativePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PageOrderPlugin)
            .add_observer(begin)
            .add_observer(admit)
            .add_observer(anchor)
            .add_observer(apply)
            .add_observer(finish)
            .add_observer(commit);
    }
}

#[derive(EntityEvent)]
struct NativeAdmit {
    #[event_target]
    operation: Entity,
    session: Entity,
    read: Read,
    entries: Vec<(Option<String>, Message)>,
    updated_at: i64,
    file: Option<(Option<Entity>, FileHistory)>,
    positions: Option<Vec<(u64, usize)>>,
    before: Option<Boundary>,
    page: Option<Page>,
}

fn begin(
    mut request: On<NativeReceived>,
    history: SessionHistory,
    files: Query<(
        Entity,
        &ChildOf,
        &ProviderKind,
        &ProviderSessionId,
        &FileHistory,
    )>,
    windows: Query<&Window>,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    let index = history.index(&HashSet::from([request.read.session.clone()]), true);
    let Some(session) = index.sessions.get(&request.read.session).copied() else {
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
        let existing = files.iter().find(|(_, parent, kind, provider, _)| {
            parent.parent() == session
                && *kind == &request.read.source.kind
                && *provider == &request.read.source.id
        });
        let (entity, generation, cursor) = match existing {
            Some((entity, _, _, _, history)) => {
                let retained = history.identity == facts.identity
                    && facts.length >= history.length
                    && facts.prefix.starts_with(&history.prefix);
                let Some(generation) = (if retained {
                    Some(history.generation)
                } else {
                    history.generation.checked_add(1)
                }) else {
                    commands.entity(request.operation).insert(Applied);
                    committed.write(Committed {
                        operation: request.operation,
                        result: Err("history file generation exhausted".into()),
                    });
                    return;
                };
                let cursor = if retained {
                    history.cursor.max(facts.cursor)
                } else {
                    facts.cursor
                };
                (Some(entity), generation, cursor)
            }
            None => (None, 1, facts.cursor),
        };
        Some((
            entity,
            FileHistory {
                identity: facts.identity.clone(),
                prefix: facts.prefix.clone(),
                length: facts.length,
                cursor,
                generation,
            },
        ))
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
    let operation = request.operation;
    let read = request.read.clone();
    let updated_at = request.updated_at;
    let page = request.page;
    let positions = request.file.as_ref().map(|file| file.positions.clone());
    let before = request.file.as_ref().and_then(|file| file.before);
    let entries = mem::take(&mut request.event_mut().entries);
    commands.entity(operation).insert(Reconciliation { index });
    commands.trigger(NativeAdmit {
        operation,
        session,
        read,
        entries,
        updated_at,
        file,
        positions,
        before,
        page,
    });
}

fn admit(
    mut request: On<NativeAdmit>,
    reconciliations: Query<&Reconciliation>,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    let operation = request.operation;
    let Ok(reconciliation) = reconciliations.get(operation) else {
        return;
    };
    let mut entries = Vec::with_capacity(request.entries.len());
    for (position, (external, message)) in request.entries.iter().enumerate() {
        let identity = if let Some(external) = external {
            Some((NativeAlias { file: None }, external.clone()))
        } else if let (Some(positions), Some((_, state))) = (&request.positions, &request.file) {
            let (offset, subrecord) = positions[position];
            Some((
                NativeAlias {
                    file: Some(NativeFileAlias {
                        generation: state.generation,
                        offset,
                        subrecord,
                    }),
                },
                "file".into(),
            ))
        } else {
            None
        };
        entries.push((identity, message));
    }
    let (mut required, mut added) = (0u64, HashSet::new());
    for (id, message) in &entries {
        if let Some(id) = id {
            let key = (
                request.session,
                request.read.source.clone(),
                id.0,
                id.1.clone(),
            );
            if let Some(bs) = reconciliation.index.native_aliases.get(&key) {
                let covered = bs.iter().filter_map(|b| b.1).max().map_or(0, |l| l + 1);
                let spread = bs.first().is_some_and(|f| bs.iter().any(|b| b.0 != f.0));
                if spread && EventSlotCount::from(*message).0 > covered {
                    required = required.saturating_add(1);
                }
                continue;
            } else if !added.insert(id) {
                continue;
            }
        }
        required = required.saturating_add(1);
    }
    let latest = reconciliation
        .index
        .latest_sequences
        .get(&request.session)
        .copied()
        .unwrap_or(0);
    if latest.checked_add(required).is_none() {
        commands
            .entity(operation)
            .remove::<Reconciliation>()
            .insert(Applied);
        committed.write(Committed {
            operation,
            result: Err("history sequence exhausted".into()),
        });
        return;
    }
    let timestamp = if entries.iter().any(|(id, _)| id.is_some()) {
        request.updated_at.max(0) as u64
    } else {
        UnixMillis::now().0.max(0) as u64
    };
    let items: Vec<_> = entries
        .into_iter()
        .map(|(identity, message)| (identity, message.clone()))
        .collect();
    let before = request.before;
    let page = request.page;
    let file = request.event_mut().file.take();
    let batch = NativeBatch {
        file,
        before,
        page,
        timestamp,
        original: reconciliation.index.events.values().copied().collect(),
        page_limit: None,
        right_anchor: None,
        incoming: Vec::new(),
    };
    commands.entity(operation).insert(batch);
    for (identity, message) in items {
        commands.trigger(NativeItem {
            operation,
            identity,
            message,
        });
    }
    commands.trigger(NativeFinished { operation });
}

fn anchor(
    trigger: On<Add<NativeBatch>>,
    mut batches: Query<(&ChildOf, &Read, &mut Reconciliation, &mut NativeBatch)>,
) {
    let Ok((parent, read, mut reconciliation, mut batch)) = batches.get_mut(trigger.entity) else {
        return;
    };
    let (Some(page), Some((_, state))) = (batch.page, &batch.file) else {
        return;
    };
    let state_generation = state.generation;
    let session = parent.parent();
    let index = &mut reconciliation.index;
    let mut first = None;
    for ((owner, source, alias, _), bindings) in &index.native_aliases {
        if *owner != session || source != &read.source {
            continue;
        }
        let Some(NativeFileAlias {
            generation,
            offset,
            subrecord,
        }) = alias.file
        else {
            continue;
        };
        let position = (offset, subrecord);
        if generation != state_generation
            || position < (page.before.byte, page.before.message)
            || first.is_some_and(|first| first < position)
        {
            continue;
        }
        for (entity, _, slot) in bindings {
            if let Some(position_in_units) = index.unit_positions.get(&(*entity, *slot))
                && (first != Some(position)
                    || batch
                        .page_limit
                        .is_none_or(|limit| *position_in_units < limit))
            {
                first = Some(position);
                batch.page_limit = Some(*position_in_units);
                batch.right_anchor = Some(*entity);
            }
        }
    }
    batch.page_limit = Some(
        batch
            .page_limit
            .unwrap_or_else(|| index.units.get(&session).map_or(0, Vec::len)),
    );
    index.native_positions.insert(session, 0);
    index.latest_users.remove(&session);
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

fn finish(request: On<NativeFinished>, batches: Query<&NativeBatch>, mut commands: Commands) {
    let Ok(batch) = batches.get(request.operation) else {
        return;
    };
    if batch.page.is_some()
        && batch
            .incoming
            .iter()
            .any(|entity| !batch.original.contains(entity))
    {
        commands.trigger(NativePageOrder {
            operation: request.operation,
            rebuild: false,
        });
    } else {
        commands.trigger(NativeCommit {
            operation: request.operation,
            orders: Vec::new(),
        });
    }
}

fn commit(
    request: On<NativeCommit>,
    mut batches: Query<(&ChildOf, &Read, &mut NativeBatch)>,
    windows: Query<&Window>,
    orders: Query<&Order>,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    let Ok((parent, read, mut batch)) = batches.get_mut(request.operation) else {
        return;
    };
    for &(entity, order) in &request.orders {
        if orders.get(entity).ok() != Some(&order) {
            commands.entity(entity).insert(order);
        }
    }
    let session = parent.parent();
    if let Some((entity, state)) = batch.file.take() {
        let previous = if entity.is_some() {
            windows.get(session).ok().cloned()
        } else {
            None
        };
        commands.entity(session).insert(Window::observe(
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
        let Some(session) = index.sessions.get(&read.session).copied() else {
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
