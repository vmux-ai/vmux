use std::io;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Component, Entity, IntoScheduleConfigs, Query, With, Without};
use vmux_profile::{DirectoryChild, EntryObservation, NativeRelocation};

use super::relocation::{RelocationSettled, RelocationTask};
use super::{
    MigratingLegacyProfiles, MigrationOwner, MigrationRefusal, MigrationStepSet,
    ProfileMigrationSpec, ProfileMigrationStep, PruningLegacyProfiles, PruningSpaces,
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

struct PruneNodeOps<'a>(&'a PruneNode);

impl PruneNodeOps<'_> {
    fn observe(&self) -> io::Result<EntryObservation> {
        NativeRelocation::observe(&self.0.0)
    }

    fn read_children(&self) -> io::Result<Vec<DirectoryChild>> {
        NativeRelocation::read_directory_entries(&self.0.0)
    }

    fn remove_empty(&self) -> io::Result<()> {
        NativeRelocation::remove_empty_directory(&self.0.0)
    }

    fn path(&self) -> &Path {
        &self.0.0
    }
}

#[derive(Component)]
struct PruneParent(Entity);

#[derive(Component)]
struct PruneScanning;

#[derive(Component)]
pub(super) struct PruneWaitingChildren;

#[derive(Component)]
pub(super) struct PruneSettled;

fn admit_spaces(
    legacy_roots: Query<(Entity, &ProfileMigrationSpec), With<MigratingLegacyProfiles>>,
    pruning_legacy: Query<(Entity, &ProfileMigrationSpec), With<PruningLegacyProfiles>>,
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
        let legacy_profiles = super::ProfileMigrationSpecOps(spec)
            .config()
            .join("profiles");
        match NativeRelocation::observe(&legacy_profiles) {
            Ok(obs) if obs.is_directory() => {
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
        let spaces = super::ProfileMigrationSpecOps(spec).spaces();
        match NativeRelocation::observe(&spaces) {
            Ok(obs) if obs.is_directory() => {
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
        let observed = match PruneNodeOps(node).observe() {
            Ok(observation) => observation,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: PruneNodeOps(node).path().to_path_buf(),
                        operation: "observe_prune_directory",
                        message: error.to_string(),
                    },
                ));
                commands.entity(entity).insert(PruneSettled);
                continue;
            }
        };
        if !observed.is_directory() {
            commands.entity(entity).insert(PruneSettled);
            continue;
        }
        let children = match PruneNodeOps(node).read_children() {
            Ok(children) => children,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: PruneNodeOps(node).path().to_path_buf(),
                        operation: "read_prune_directory",
                        message: error.to_string(),
                    },
                ));
                commands.entity(entity).insert(PruneSettled);
                continue;
            }
        };
        for child in children {
            if !child.is_directory() {
                continue;
            }
            commands.spawn((
                MigrationOwner(owner.0),
                PruneParent(entity),
                PruneNode(PruneNodeOps(node).path().join(child.name)),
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
        let observed = match PruneNodeOps(node).observe() {
            Ok(observation) => observation,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: PruneNodeOps(node).path().to_path_buf(),
                        operation: "reobserve_prune_directory",
                        message: error.to_string(),
                    },
                ));
                continue;
            }
        };
        if !observed.is_directory() {
            continue;
        }
        let is_empty = match PruneNodeOps(node).read_children() {
            Ok(children) => children.is_empty(),
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: PruneNodeOps(node).path().to_path_buf(),
                        operation: "check_prune_empty",
                        message: error.to_string(),
                    },
                ));
                continue;
            }
        };
        if is_empty && let Err(error) = PruneNodeOps(node).remove_empty() {
            commands.spawn((
                MigrationOwner(owner.0),
                MigrationRefusal {
                    path: PruneNodeOps(node).path().to_path_buf(),
                    operation: "remove_empty_directory",
                    message: error.to_string(),
                },
            ));
        }
    }
}
