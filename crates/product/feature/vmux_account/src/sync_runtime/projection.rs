use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use uuid::Uuid;
use vmux_ecs::Uuid as Id;

use super::{Busy, Conflict, Context, Outbound, RemoteProfile};
use crate::mutations::Target;
use crate::sync::Origin;

#[derive(SystemParam)]
pub struct SyncProjection<'w, 's> {
    pending: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static Target,
            &'static Origin,
            Has<Busy>,
            Option<&'static Conflict>,
            &'static Id,
        ),
        With<Outbound>,
    >,
    context: Context<'w, 's>,
    remote: Query<'w, 's, (&'static ChildOf, &'static Id, &'static Origin), With<RemoteProfile>>,
}

impl SyncProjection<'_, '_> {
    pub fn activity(&self, root: Entity, profile: Uuid) -> (bool, bool, bool) {
        let Some((current, _)) = self.context.origin(root) else {
            return (false, false, false);
        };
        let mut pending = false;
        let mut sending = false;
        let mut conflicted = false;
        for (parent, target, origin, busy, conflict, _) in &self.pending {
            if parent.parent() == root && target.0 == profile && *origin == current {
                pending = true;
                sending |= busy;
                conflicted |= conflict.is_some();
            }
        }
        (pending, sending, conflicted)
    }

    pub fn visible(&self, root: Entity, profile: &str) -> bool {
        let Some((current, _)) = self.context.origin(root) else {
            return false;
        };
        self.remote.iter().any(|(parent, id, origin)| {
            parent.parent() == root && id.0 == profile && *origin == current
        })
    }

    pub fn available(&self, root: Entity) -> bool {
        self.context.connection(root).is_some()
    }

    pub fn conflict(
        &self,
        root: Entity,
        profile: Uuid,
    ) -> Option<(Uuid, u64, bool, Option<String>)> {
        let (current, _) = self.context.origin(root)?;
        for (parent, target, origin, _, conflict, id) in &self.pending {
            if parent.parent() != root || target.0 != profile || *origin != current {
                continue;
            }
            let Some(conflict) = conflict else {
                continue;
            };
            let revision = conflict.0.as_ref().map_or(0, |record| record.revision);
            let deleted = conflict.0.as_ref().is_some_and(|record| record.deleted);
            let name = match &conflict.0 {
                Some(record) => super::RemoteProfileRecord(record)
                    .name(current.account)
                    .ok()
                    .flatten(),
                None => None,
            };
            return Some((id.0.parse().ok()?, revision, deleted, name));
        }
        None
    }
}
