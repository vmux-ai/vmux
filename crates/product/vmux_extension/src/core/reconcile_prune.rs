use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{Pin, Revision};

use crate::snapshot::ExtEntry;

use super::model::{
    Association, Enabled, Grants, HostPermissions, Icon, Installed, OptionalHostPermissions,
    OptionalPermissions, Permissions, Popup, ProfileId, PublicKey, SourceHash, Version,
};

pub(super) struct ReconcilePrunePlugin;

impl Plugin for ReconcilePrunePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(reconcile_associations)
            .add_observer(prune_packages);
    }
}

#[derive(Event)]
pub(super) struct ReconcileAssociations {
    pub(super) entity: Entity,
    pub(super) entry: ExtEntry,
    pub(super) previous: Option<ExtEntry>,
    pub(super) revision: Revision,
}

#[derive(Event)]
pub(super) struct PrunePackages {
    pub(super) existing: HashMap<String, (Entity, Revision, bool, bool)>,
    pub(super) retained: HashSet<Entity>,
}

fn reconcile_associations(
    trigger: On<ReconcileAssociations>,
    associations: Query<
        (
            Entity,
            &ProfileId,
            &ChildOf,
            Option<&Revision>,
            Has<Installed>,
        ),
        With<Association>,
    >,
    mut commands: Commands,
) {
    let event = trigger.event();
    let entity = event.entity;
    let entry = &event.entry;
    let previous = event.previous.as_ref();
    let revision = event.revision;
    let mut profiles = HashMap::new();
    for (association, profile, parent, rev, committed) in &associations {
        if parent.parent() == entity {
            profiles.insert(
                profile.0.clone(),
                (association, rev.copied().unwrap_or_default(), committed),
            );
        }
    }
    for (profile, enabled) in &entry.profile_enabled {
        let pinned = entry.profile_pinned.get(profile).copied().unwrap_or(false);
        let grants = entry
            .approved_grants
            .get(profile)
            .cloned()
            .unwrap_or_default();
        let changed = previous.is_none_or(|previous| {
            !previous.profile_enabled.contains_key(profile)
                || previous
                    .profile_enabled
                    .get(profile)
                    .copied()
                    .unwrap_or(false)
                    != *enabled
                || previous
                    .profile_pinned
                    .get(profile)
                    .copied()
                    .unwrap_or(false)
                    != pinned
                || previous
                    .approved_grants
                    .get(profile)
                    .cloned()
                    .unwrap_or_default()
                    != grants
        });
        let (association, previous_revision, _) = profiles.remove(profile).unwrap_or_else(|| {
            let id = commands
                .spawn((Association, ProfileId(profile.clone()), ChildOf(entity)))
                .id();
            (id, revision, false)
        });
        let rev = if changed { revision } else { previous_revision };
        let mut assoc = commands.entity(association);
        assoc.insert((Installed, Grants(grants), rev));
        if *enabled {
            assoc.insert(Enabled);
        } else {
            assoc.remove::<Enabled>();
        }
        if pinned {
            assoc.insert(Pin);
        } else {
            assoc.remove::<Pin>();
        }
    }
    for (entity, _, committed) in profiles.values() {
        if *committed {
            commands.entity(*entity).despawn();
        }
    }
}

fn prune_packages(
    trigger: On<PrunePackages>,
    associations: Query<
        (
            Entity,
            &ProfileId,
            &ChildOf,
            Option<&Revision>,
            Has<Installed>,
        ),
        With<Association>,
    >,
    mut commands: Commands,
) {
    let event = trigger.event();
    for (entity, _, committed, installing) in event.existing.values() {
        if !event.retained.contains(entity) && *committed {
            if *installing {
                commands.entity(*entity).remove::<(
                    Name,
                    Version,
                    Popup,
                    Icon,
                    Permissions,
                    OptionalPermissions,
                    HostPermissions,
                    OptionalHostPermissions,
                    SourceHash,
                    PublicKey,
                )>();
                for (association, _, parent, _, committed) in &associations {
                    if parent.parent() == *entity && committed {
                        commands.entity(association).despawn();
                    }
                }
            } else {
                commands.entity(*entity).despawn();
            }
        }
    }
}
