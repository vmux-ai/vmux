use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Revision;

use super::model::{
    Association, HostPermissions, Icon, Id, Installed, Installing, OptionalHostPermissions,
    OptionalPermissions, Package, Permissions, Popup, ProfileId, PublicKey, Root, Scope,
    SourceHash, Version,
};
use super::{Catalog, Reconcile};

#[derive(SystemParam)]
pub(super) struct Reconciler<'w, 's> {
    pub(super) roots: Query<'w, 's, (&'static Root, &'static Scope)>,
    pub(super) catalog: Catalog<'w, 's>,
    pub(super) packages: Query<
        'w,
        's,
        (
            Entity,
            &'static Id,
            &'static ChildOf,
            &'static Revision,
            Has<Version>,
            Option<&'static Installing>,
        ),
        With<Package>,
    >,
    pub(super) associations: Query<
        'w,
        's,
        (
            Entity,
            &'static ProfileId,
            &'static ChildOf,
            Option<&'static Revision>,
            Has<Installed>,
        ),
        With<Association>,
    >,
    pub(super) commands: Commands<'w, 's>,
}

impl Reconciler<'_, '_> {
    pub(super) fn apply(&mut self, update: &Reconcile) {
        if !self
            .roots
            .get(update.ticket.owner)
            .is_ok_and(|(root, scope)| {
                root.0 == update.ticket.directory && scope.0 == update.ticket
            })
        {
            return;
        }
        let before = self
            .catalog
            .snapshot(update.ticket.owner)
            .unwrap_or_default();
        let mut existing = HashMap::new();
        for (entity, id, parent, revision, committed, installing) in &self.packages {
            if parent.parent() == update.ticket.owner {
                existing.insert(
                    id.0.clone(),
                    (entity, *revision, committed, installing.is_some()),
                );
            }
        }
        let mut retained = HashSet::new();
        for entry in &update.snapshot.entries {
            let previous = before
                .entries
                .iter()
                .find(|previous| previous.id == entry.id);
            let (entity, revision) = match existing.get(&entry.id) {
                Some((entity, revision, _, _)) => (
                    *entity,
                    if previous == Some(entry) {
                        *revision
                    } else {
                        update.revision
                    },
                ),
                None => (
                    self.commands
                        .spawn((Package, Id(entry.id.clone()), ChildOf(update.ticket.owner)))
                        .id(),
                    update.revision,
                ),
            };
            retained.insert(entity);
            self.commands.entity(entity).insert((
                Name::new(if entry.name.is_empty() {
                    entry.id.clone()
                } else {
                    entry.name.clone()
                }),
                Version(entry.version.clone()),
                Popup(entry.popup.clone()),
                Icon(entry.icon.clone()),
                Permissions(entry.permissions.clone()),
                OptionalPermissions(entry.optional_permissions.clone()),
                HostPermissions(entry.host_permissions.clone()),
                OptionalHostPermissions(entry.optional_host_permissions.clone()),
                SourceHash(entry.source_hash.clone()),
                PublicKey(entry.public_key_b64.clone()),
                revision,
            ));
            self.reconcile_associations(entity, entry, previous, update.revision);
        }
        self.prune_packages(&existing, &retained);
    }
}
