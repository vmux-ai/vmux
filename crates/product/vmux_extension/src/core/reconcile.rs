use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::Revision;

use super::model::{
    ExtensionSchedule, HostPermissions, Icon, Id, Installing, OptionalHostPermissions,
    OptionalPermissions, Package, Permissions, Popup, PublicKey, Root, Scope, SourceHash, Version,
};
use super::reconcile_prune::{PrunePackages, ReconcileAssociations, ReconcilePrunePlugin};
use super::{CatalogSnapshot, Reconcile, ResolvePhase};

pub(super) struct ReconcilePlugin;

impl Plugin for ReconcilePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ReconcilePrunePlugin)
            .add_systems(ExtensionSchedule, reconcile.in_set(ResolvePhase::Reconcile));
    }
}

fn reconcile(
    mut updates: PopulatedMessageReader<Reconcile>,
    roots: Query<(&Root, &Scope, Option<&CatalogSnapshot>)>,
    packages: Query<
        (
            Entity,
            &Id,
            &ChildOf,
            &Revision,
            Has<Version>,
            Option<&Installing>,
        ),
        With<Package>,
    >,
    mut commands: Commands,
) {
    for update in updates.read() {
        let Ok((root, scope, snapshot)) = roots.get(update.ticket.owner) else {
            continue;
        };
        if root.0 != update.ticket.directory || scope.0 != update.ticket {
            continue;
        }
        let before = snapshot
            .and_then(|snap| snap.index.as_ref().ok())
            .cloned()
            .unwrap_or_default();
        let mut existing = HashMap::new();
        for (entity, id, parent, revision, committed, installing) in &packages {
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
                .find(|previous| previous.id == entry.id)
                .cloned();
            let (entity, revision) = match existing.get(&entry.id) {
                Some((entity, revision, _, _)) => (
                    *entity,
                    if previous.as_ref() == Some(entry) {
                        *revision
                    } else {
                        update.revision
                    },
                ),
                None => (
                    commands
                        .spawn((Package, Id(entry.id.clone()), ChildOf(update.ticket.owner)))
                        .id(),
                    update.revision,
                ),
            };
            retained.insert(entity);
            commands.entity(entity).insert((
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
            commands.trigger(ReconcileAssociations {
                entity,
                entry: entry.clone(),
                previous,
                revision: update.revision,
            });
        }
        commands.trigger(PrunePackages { existing, retained });
    }
}
