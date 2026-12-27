use std::collections::HashSet;

use bevy_ecs::prelude::*;
use vmux_api::session::Message;

use super::FileHistory;
use super::index::{EventIndex, SessionHistory};
use crate::history::Page;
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
