use std::collections::{HashMap, HashSet};
use std::mem;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_api::session::Message;
use vmux_ecs::Order;

use super::FileHistory;
use super::index::{EventIndex, SessionHistory};
use super::types::{Reconciliation, RecordedSequence};
use crate::history::{Committed, Page};
use crate::{ProviderSessionKey, SessionId};

impl SessionHistory<'_, '_> {
    pub(super) fn include_sessions(
        &self,
        requested: &HashSet<SessionId>,
        reconcile: bool,
        index: &mut EventIndex,
    ) {
        for (session, id, children, kind, provider) in &self.sessions {
            if !requested.contains(id) || self.identities.identities.entity(id) != Ok(Some(session))
            {
                continue;
            }
            index.sessions.insert(id.clone(), session);
            if let (Some(kind), Some(provider)) = (kind, provider) {
                let key = ProviderSessionKey::from_components(kind, provider);
                index.sources.insert(session, key);
            }
            for child in children.into_iter().flat_map(|c| c.iter()) {
                let Ok((entity, identity, message, ts, from_snap, order, kind, provider)) =
                    self.existing.get(child)
                else {
                    continue;
                };
                index
                    .events
                    .insert((session, identity.event_id.clone()), entity);
                if let Some(op) = identity.client_op_id.clone() {
                    index.operations.insert((session, op), entity);
                }
                let keys = (identity.event_id.clone(), identity.client_op_id.clone());
                index.entity_keys.insert(entity, keys.clone());
                index.timestamps.insert(entity, *ts);
                index.identities.insert(entity, identity.clone());
                index.event_owners.insert(entity, session);
                if let (Some(kind), Some(provider)) = (kind, provider) {
                    let key = ProviderSessionKey::from_components(kind, provider);
                    index.origins.insert(entity, key);
                }
                if reconcile {
                    let slots = index.units.entry(session).or_default();
                    match &message.0 {
                        Message::Assistant { blocks } => {
                            slots.extend((0..blocks.len()).map(|s| (entity, Some(s))));
                        }
                        _ => slots.push((entity, None)),
                    }
                }
                let _ = RecordedSequence::from((&mut *index, session, identity, &message.0, order));
                if from_snap {
                    index
                        .snapshot_events
                        .entry(session)
                        .or_default()
                        .insert(keys.0, (entity, keys.1));
                }
            }
        }
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct NativeBatch {
    pub(super) file: Option<(Option<Entity>, FileHistory)>,
    pub(super) before: Option<crate::history::Boundary>,
    pub(super) page: Option<Page>,
    pub(super) timestamp: u64,
    pub(super) original: HashSet<Entity>,
    pub(super) page_limit: Option<usize>,
    pub(super) right_anchor: Option<Entity>,
    pub(super) incoming: Vec<Entity>,
}

pub(super) struct PageOrderPlugin;

impl Plugin for PageOrderPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(prepare_page_ranks)
            .add_observer(order_page);
    }
}

#[derive(EntityEvent)]
pub(super) struct NativePageOrder {
    #[event_target]
    pub(super) operation: Entity,
    pub(super) rebuild: bool,
}

#[derive(EntityEvent)]
struct NativeAnchorOrder {
    #[event_target]
    operation: Entity,
    rebuild: bool,
    ordered: Vec<Entity>,
    ranks: HashMap<Entity, u32>,
    changes: Vec<(Entity, Order)>,
}

#[derive(EntityEvent)]
pub(super) struct NativeCommit {
    #[event_target]
    pub(super) operation: Entity,
    pub(super) orders: Vec<(Entity, Order)>,
}

fn prepare_page_ranks(
    request: On<NativePageOrder>,
    batches: Query<(&Reconciliation, &NativeBatch)>,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    let op = request.operation;
    let Ok((reconciliation, batch)) = batches.get(op) else {
        return;
    };
    let index = &reconciliation.index;
    let mut ordered: Vec<_> = batch.original.iter().copied().collect();
    ordered.sort_by_key(|entity| index.event_order[entity]);
    let (mut ranks, mut changes, mut pending) = (HashMap::new(), Vec::new(), Vec::new());
    for entity in &ordered {
        let (plain, order) = index.event_order[entity];
        if !request.rebuild && !plain {
            ranks.insert(*entity, order as u32);
        } else {
            pending.push(*entity);
        }
    }
    let mut failed = false;
    if !pending.is_empty() {
        let base = ranks
            .values()
            .copied()
            .max()
            .map_or(u32::MAX / 4, |v| v.saturating_add(1).max(u32::MAX / 4));
        let step = u64::from(u32::MAX - base) / (pending.len() as u64 + 1) / 2;
        failed = step == 0;
        for (pos, entity) in pending.into_iter().enumerate() {
            let Ok(rank) = u32::try_from(u64::from(base) + (pos as u64 + 1) * step) else {
                failed = true;
                break;
            };
            if failed {
                break;
            }
            ranks.insert(entity, rank);
            changes.push((entity, Order(rank)));
        }
    }
    if !failed {
        commands.trigger(NativeAnchorOrder {
            operation: op,
            rebuild: request.rebuild,
            ordered,
            ranks,
            changes,
        });
    } else if !request.rebuild {
        commands.trigger(NativePageOrder {
            operation: op,
            rebuild: true,
        });
    } else {
        commands
            .entity(op)
            .remove::<(Reconciliation, NativeBatch)>();
        committed.write(Committed {
            operation: op,
            result: Err("history order exhausted".into()),
        });
    }
}

fn order_page(
    mut request: On<NativeAnchorOrder>,
    batches: Query<&NativeBatch>,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    let op = request.operation;
    let Ok(batch) = batches.get(op) else {
        return;
    };
    let event = request.event_mut();
    let ordered = &event.ordered;
    let ranks = &event.ranks;
    let changes = &mut event.changes;
    let mut failed = false;
    let (mut new, mut seen, mut previous) = (Vec::new(), HashSet::new(), None);
    for anchor in batch.incoming.iter().copied().chain(batch.right_anchor) {
        if !batch.original.contains(&anchor) {
            if seen.insert(anchor) {
                new.push(anchor);
            }
            continue;
        }
        if !new.is_empty() {
            let left = previous.and_then(|e| ranks.get(&e).copied()).or_else(|| {
                let pos = ordered.iter().position(|e| *e == anchor)?.checked_sub(1)?;
                ranks.get(&ordered[pos]).copied()
            });
            let Some(start) = ranks
                .get(&anchor)
                .and_then(|&next| next.checked_sub(new.len() as u32))
                .filter(|&start| left.is_none_or(|left| start > left))
            else {
                failed = true;
                break;
            };
            for (pos, entity) in new.drain(..).enumerate() {
                changes.push((entity, Order(start + pos as u32)));
            }
        }
        previous = Some(anchor);
    }
    if !failed && !new.is_empty() && batch.right_anchor.is_none() {
        let len = new.len() as u32;
        let bound = if previous.is_some() {
            ranks.values().copied().max()
        } else {
            ranks.values().copied().min()
        }
        .unwrap_or(u32::MAX / 2);
        let start = if previous.is_some() {
            bound.checked_add(1)
        } else {
            bound.checked_sub(len)
        };
        if let Some(start) = start.filter(|s| s.checked_add(len).is_some()) {
            for (pos, entity) in new.drain(..).enumerate() {
                changes.push((entity, Order(start + pos as u32)));
            }
        }
    }
    if !failed && new.is_empty() {
        commands.trigger(NativeCommit {
            operation: op,
            orders: mem::take(changes),
        });
    } else if !event.rebuild {
        commands.trigger(NativePageOrder {
            operation: op,
            rebuild: true,
        });
    } else {
        commands
            .entity(op)
            .remove::<(Reconciliation, NativeBatch)>();
        committed.write(Committed {
            operation: op,
            result: Err("history order exhausted".into()),
        });
    }
}
