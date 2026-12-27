use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::*;
use vmux_ecs::{Pin, Revision};

use crate::snapshot::ExtEntry;

use super::model::{
    Association, Enabled, Grants, HostPermissions, Icon, Installed, OptionalHostPermissions,
    OptionalPermissions, Permissions, Popup, ProfileId, PublicKey, SourceHash, Version,
};
use super::reconcile::Reconciler;

impl Reconciler<'_, '_> {
    pub(super) fn reconcile_associations(
        &mut self,
        entity: Entity,
        entry: &ExtEntry,
        previous: Option<&ExtEntry>,
        revision: Revision,
    ) {
        let mut profiles = HashMap::new();
        for (association, profile, parent, rev, committed) in &self.associations {
            if parent.parent() == entity {
                profiles.insert(
                    profile.0.clone(),
                    (association, rev.copied().unwrap_or_default(), committed),
                );
            }
        }
        for (profile, enabled) in &entry.profile_enabled {
            let changed = previous.is_none_or(|previous| {
                !previous.installed_for(profile)
                    || previous.enabled_for(profile) != *enabled
                    || previous.pinned_for(profile) != entry.pinned_for(profile)
                    || previous.grants_for(profile) != entry.grants_for(profile)
            });
            let (association, previous_revision, _) =
                profiles.remove(profile).unwrap_or_else(|| {
                    let id = self
                        .commands
                        .spawn((Association, ProfileId(profile.clone()), ChildOf(entity)))
                        .id();
                    (id, revision, false)
                });
            let rev = if changed { revision } else { previous_revision };
            let mut assoc = self.commands.entity(association);
            assoc.insert((Installed, Grants(entry.grants_for(profile)), rev));
            if *enabled {
                assoc.insert(Enabled);
            } else {
                assoc.remove::<Enabled>();
            }
            if entry.pinned_for(profile) {
                assoc.insert(Pin);
            } else {
                assoc.remove::<Pin>();
            }
        }
        for (entity, _, committed) in profiles.values() {
            if *committed {
                self.commands.entity(*entity).despawn();
            }
        }
    }

    pub(super) fn prune_packages(
        &mut self,
        existing: &HashMap<String, (Entity, Revision, bool, bool)>,
        retained: &HashSet<Entity>,
    ) {
        for (entity, _, committed, installing) in existing.values() {
            if !retained.contains(entity) && *committed {
                if *installing {
                    self.commands.entity(*entity).remove::<(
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
                    for (association, _, parent, _, committed) in &self.associations {
                        if parent.parent() == *entity && committed {
                            self.commands.entity(association).despawn();
                        }
                    }
                } else {
                    self.commands.entity(*entity).despawn();
                }
            }
        }
    }
}
