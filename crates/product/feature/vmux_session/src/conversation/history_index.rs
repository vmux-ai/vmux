use std::collections::HashSet;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::Message;
use vmux_ecs::{EntityTarget, IdentityIndex};

use super::index::{EventIndex, SessionHistory};
use super::{FileHistory, NativeFileAlias};
use crate::history::{Applied, Page, Read};
use crate::{ProviderKind, ProviderSessionId, ProviderSessionKey, RunState, Session, SessionId};

impl SessionHistory<'_, '_> {
    pub(super) fn include_sessions(
        &self,
        requested: &HashSet<SessionId>,
        reconcile: bool,
        index: &mut EventIndex,
    ) {
        for (session, id, children, kind, provider) in &self.sessions {
            if !requested.contains(id)
                || vmux_ecs::IdentityIndexOps(&self.identities).entity(id) != Ok(Some(session))
            {
                continue;
            }
            index.sessions.insert(id.clone(), session);
            if let (Some(kind), Some(provider)) = (kind, provider) {
                index
                    .sources
                    .insert(session, ProviderSessionKey::from_components(kind, provider));
            }
            for child in children.into_iter().flat_map(|children| children.iter()) {
                let Ok((
                    entity,
                    identity,
                    message,
                    timestamp,
                    from_snapshot,
                    order,
                    kind,
                    provider,
                )) = self.existing.get(child)
                else {
                    continue;
                };
                index
                    .events
                    .insert((session, identity.event_id.clone()), entity);
                if let Some(client_op_id) = identity.client_op_id.clone() {
                    index.operations.insert((session, client_op_id), entity);
                }
                index.entity_keys.insert(
                    entity,
                    (identity.event_id.clone(), identity.client_op_id.clone()),
                );
                index.timestamps.insert(entity, *timestamp);
                index.identities.insert(entity, identity.clone());
                index.event_owners.insert(entity, session);
                if let (Some(kind), Some(provider)) = (kind, provider) {
                    index
                        .origins
                        .insert(entity, ProviderSessionKey::from_components(kind, provider));
                }
                if reconcile {
                    let slots = index.units.entry(session).or_default();
                    match &message.0 {
                        Message::Assistant { blocks } => {
                            for slot in 0..blocks.len() {
                                slots.push((entity, Some(slot)));
                            }
                        }
                        _ => slots.push((entity, None)),
                    }
                }
                index.record_sequence(session, identity, &message.0, order);
                if from_snapshot {
                    index.snapshot_events.entry(session).or_default().insert(
                        identity.event_id.clone(),
                        (entity, identity.client_op_id.clone()),
                    );
                }
            }
        }
    }
}

#[derive(Component)]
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

pub(super) struct NativeBatchMut<'a>(pub(super) &'a mut NativeBatch);

impl NativeBatchMut<'_> {
    pub(super) fn anchor(&mut self, index: &mut EventIndex, session: Entity, read: &Read) {
        let (Some(page), Some((_, state))) = (self.0.page, &self.0.file) else {
            return;
        };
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
            if generation != state.generation
                || position < (page.before.byte, page.before.message)
                || first.is_some_and(|first| first < position)
            {
                continue;
            }
            for (entity, _, slot) in bindings {
                if let Some(position_in_units) = index.unit_positions.get(&(*entity, *slot))
                    && (first != Some(position)
                        || self
                            .0
                            .page_limit
                            .is_none_or(|limit| *position_in_units < limit))
                {
                    first = Some(position);
                    self.0.page_limit = Some(*position_in_units);
                    self.0.right_anchor = Some(*entity);
                }
            }
        }
        self.0.page_limit = Some(
            self.0
                .page_limit
                .unwrap_or_else(|| index.units.get(&session).map_or(0, Vec::len)),
        );
        index.native_positions.insert(session, 0);
        index.latest_users.remove(&session);
    }
}

#[derive(SystemParam)]
pub(super) struct AcceptedReads<'w, 's> {
    pub(super) reads: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static Read,
            Has<Applied>,
            Option<&'static Page>,
        ),
    >,
    sessions: Query<
        'w,
        's,
        (
            &'static SessionId,
            &'static ProviderKind,
            &'static ProviderSessionId,
            &'static EntityTarget<Read>,
            Option<&'static RunState>,
        ),
        With<Session>,
    >,
    identities: Res<'w, IdentityIndex<SessionId, Session>>,
}

impl AcceptedReads<'_, '_> {
    pub(super) fn read(&self, operation: Entity) -> Option<(Entity, Read, Option<Page>)> {
        let (parent, read, applied, page) = self.reads.get(operation).ok()?;
        if applied {
            return None;
        }
        let entity = parent.parent();
        let (id, kind, provider, pending, state) = self.sessions.get(entity).ok()?;
        if vmux_ecs::IdentityIndexOps(&self.identities).entity(id) != Ok(Some(entity))
            || id != &read.session
            || kind != &read.source.kind
            || provider != &read.source.id
            || vmux_ecs::EntityTargetOps(*pending).entity() != operation
        {
            return None;
        }
        if read.failed && !matches!(state, Some(RunState::Errored)) {
            return None;
        }
        Some((entity, read.clone(), page.copied()))
    }
}
