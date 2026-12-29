use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Component, Entity, IntoScheduleConfigs, Query, With, Without};

use crate::storage::relocation::{DirectoryChildren, PrunedEmptyDir};
use crate::{EntryObservation, Product};

use super::relocation::{RelocationSettled, RelocationTask};
use super::{
    MigratingLegacyProfiles, MigrationOwner, MigrationRefusal, MigrationSpec, MigrationStepSet,
    ProfileMigrationStep, PruningLegacyProfiles, PruningSpaces,
};

pub(super) struct PrunePlugin;

impl Plugin for PrunePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            ProfileMigrationStep,
            (admit_spaces, discover_spaces, execute)
                .chain()
                .in_set(MigrationStepSet::Prune),
        );
    }
}

#[derive(Component)]
pub(super) struct PruneNode(PathBuf);

#[derive(Component)]
struct PruneParent(Entity);

#[derive(Component)]
struct PruneScanning;

#[derive(Component)]
pub(super) struct PruneWaitingChildren;

#[derive(Component)]
pub(super) struct PruneSettled;

fn admit_spaces(
    legacy_roots: Query<(Entity, &MigrationSpec), With<MigratingLegacyProfiles>>,
    pruning_legacy: Query<(Entity, &MigrationSpec), With<PruningLegacyProfiles>>,
    active_relocations: Query<&MigrationOwner, (With<RelocationTask>, Without<RelocationSettled>)>,
    active_prunes: Query<&MigrationOwner, (With<PruneNode>, Without<PruneSettled>)>,
    mut commands: Commands,
) {
    for (root, spec) in &legacy_roots {
        if active_relocations.iter().any(|owner| owner.0 == root) {
            continue;
        }
        commands
            .entity(root)
            .remove::<MigratingLegacyProfiles>()
            .insert(PruningLegacyProfiles);
        let legacy_profiles = spec.home.join(Product::config_name()).join("profiles");
        match EntryObservation::try_from(legacy_profiles.as_path()) {
            Ok(obs) if obs.exists && obs.is_dir && !obs.is_symlink => {
                commands.spawn((
                    MigrationOwner(root),
                    PruneNode(legacy_profiles),
                    PruneWaitingChildren,
                ));
            }
            Ok(_) => {}
            Err(error) => {
                commands.spawn((
                    MigrationOwner(root),
                    MigrationRefusal {
                        path: legacy_profiles,
                        operation: "observe_legacy_profiles_prune",
                        message: error.to_string(),
                    },
                ));
            }
        }
    }
    for (root, spec) in &pruning_legacy {
        if active_prunes.iter().any(|owner| owner.0 == root) {
            continue;
        }
        commands
            .entity(root)
            .remove::<PruningLegacyProfiles>()
            .insert(PruningSpaces);
        let spaces = spec.data.join("spaces");
        match EntryObservation::try_from(spaces.as_path()) {
            Ok(obs) if obs.exists && obs.is_dir && !obs.is_symlink => {
                commands.spawn((MigrationOwner(root), PruneNode(spaces), PruneScanning));
            }
            Ok(_) => {}
            Err(error) => {
                commands.spawn((
                    MigrationOwner(root),
                    MigrationRefusal {
                        path: spaces,
                        operation: "observe_spaces_prune",
                        message: error.to_string(),
                    },
                ));
            }
        }
    }
}

fn discover_spaces(
    nodes: Query<(Entity, &MigrationOwner, &PruneNode), With<PruneScanning>>,
    mut commands: Commands,
) {
    for (entity, owner, node) in &nodes {
        commands.entity(entity).remove::<PruneScanning>();
        let observed = match EntryObservation::try_from(node.0.as_path()) {
            Ok(observation) => observation,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: node.0.clone(),
                        operation: "observe_prune_directory",
                        message: error.to_string(),
                    },
                ));
                commands.entity(entity).insert(PruneSettled);
                continue;
            }
        };
        if !(observed.exists && observed.is_dir && !observed.is_symlink) {
            commands.entity(entity).insert(PruneSettled);
            continue;
        }
        let children = match DirectoryChildren::try_from(node.0.as_path()) {
            Ok(children) => children.0,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: node.0.clone(),
                        operation: "read_prune_directory",
                        message: error.to_string(),
                    },
                ));
                commands.entity(entity).insert(PruneSettled);
                continue;
            }
        };
        for child in children {
            if !(child.is_dir && !child.is_symlink) {
                continue;
            }
            commands.spawn((
                MigrationOwner(owner.0),
                PruneParent(entity),
                PruneNode(node.0.join(child.name)),
                PruneScanning,
            ));
        }
        commands.entity(entity).insert(PruneWaitingChildren);
    }
}

fn execute(
    nodes: Query<(Entity, &MigrationOwner, &PruneNode), With<PruneWaitingChildren>>,
    unsettled_children: Query<&PruneParent, (With<PruneNode>, Without<PruneSettled>)>,
    mut commands: Commands,
) {
    for (entity, owner, node) in &nodes {
        if unsettled_children.iter().any(|link| link.0 == entity) {
            continue;
        }
        commands
            .entity(entity)
            .remove::<PruneWaitingChildren>()
            .insert(PruneSettled);
        let observed = match EntryObservation::try_from(node.0.as_path()) {
            Ok(observation) => observation,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: node.0.clone(),
                        operation: "reobserve_prune_directory",
                        message: error.to_string(),
                    },
                ));
                continue;
            }
        };
        if !(observed.exists && observed.is_dir && !observed.is_symlink) {
            continue;
        }
        let is_empty = match DirectoryChildren::try_from(node.0.as_path()) {
            Ok(children) => children.0.is_empty(),
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: node.0.clone(),
                        operation: "check_prune_empty",
                        message: error.to_string(),
                    },
                ));
                continue;
            }
        };
        if is_empty && let Err(error) = PrunedEmptyDir::try_from(node.0.as_path()) {
            commands.spawn((
                MigrationOwner(owner.0),
                MigrationRefusal {
                    path: node.0.clone(),
                    operation: "remove_empty_directory",
                    message: error.to_string(),
                },
            ));
        }
    }
}
