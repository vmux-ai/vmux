use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use uuid::Uuid;
use vmux_ecs::Uuid as Id;

use super::{Busy, Conflict, Context, Outbound, RemoteProfile, SyncPhase};
use crate::mutations::Target;
use crate::sync::Origin;

pub(super) struct ProjectionPlugin;

impl bevy_app::Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, publish.in_set(SyncPhase::Project));
    }
}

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

fn publish(
    projection: SyncProjection,
    roots: Query<(Entity, Has<vmux_contract::account::ProfileSyncAvailable>), With<crate::Root>>,
    accounts: Query<&ChildOf, With<crate::Account>>,
    profiles: Query<
        (
            Entity,
            &Id,
            &crate::Owner,
            Option<&vmux_contract::account::ProfileSyncActivity>,
        ),
        (With<crate::Profile>, Without<crate::mutations::Proposal>),
    >,
    remotes: Query<
        (
            Entity,
            &ChildOf,
            &Id,
            Has<vmux_contract::account::RemoteProfileVisible>,
        ),
        With<RemoteProfile>,
    >,
    mut commands: Commands,
) {
    for (root, has_available) in &roots {
        let available = projection.available(root);
        if available && !has_available {
            commands
                .entity(root)
                .insert(vmux_contract::account::ProfileSyncAvailable);
        } else if !available && has_available {
            commands
                .entity(root)
                .remove::<vmux_contract::account::ProfileSyncAvailable>();
        }
    }
    for (entity, parent, id, has_visible) in &remotes {
        let visible = projection.visible(parent.parent(), &id.0);
        if visible && !has_visible {
            commands
                .entity(entity)
                .insert(vmux_contract::account::RemoteProfileVisible);
        } else if !visible && has_visible {
            commands
                .entity(entity)
                .remove::<vmux_contract::account::RemoteProfileVisible>();
        }
    }
    for (entity, id, owner, existing) in &profiles {
        let root = accounts.get(owner.0).ok().map(ChildOf::parent);
        let next = root
            .zip(id.0.parse::<Uuid>().ok())
            .map(|(root, profile_id)| {
                let (pending, active, _) = projection.activity(root, profile_id);
                let conflict = projection.conflict(root, profile_id).map(
                    |(id, remote_revision, remote_deleted, remote_name)| {
                        vmux_contract::account::ProfileSyncConflict {
                            id,
                            remote_revision,
                            remote_deleted,
                            remote_name,
                        }
                    },
                );
                vmux_contract::account::ProfileSyncActivity {
                    pending,
                    active,
                    conflict,
                }
            })
            .unwrap_or_default();
        if existing.is_some_and(|current| *current == next) {
            continue;
        }
        commands.entity(entity).insert(next);
    }
}
