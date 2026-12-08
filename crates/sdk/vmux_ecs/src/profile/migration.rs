use std::path::PathBuf;

use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::prelude::{Commands, Query, *};
use bevy_ecs::schedule::ScheduleLabel;
use vmux_profile::{NativeRelocation, Product, ProfilePaths, SessionEnvironment};

use prune::{PruneNode, PrunePlugin, PruneSettled, PruneWaitingChildren};
use relocation::{
    RelocationMergingChildren, RelocationOrder, RelocationPending, RelocationPlugin,
    RelocationSettled, RelocationTask,
};

mod prune;
mod relocation;

pub(super) struct MigrationPlugin;

impl Plugin for MigrationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((RelocationPlugin, PrunePlugin))
            .configure_sets(
                ProfileMigrationStep,
                (
                    MigrationStepSet::Admit,
                    MigrationStepSet::Relocate,
                    MigrationStepSet::Prune,
                    MigrationStepSet::Settle,
                )
                    .chain(),
            )
            .add_systems(
                PreStartup,
                (seed_default, drive).chain().in_set(MigrationBarrierSet),
            )
            .add_systems(
                ProfileMigrationStep,
                (admit_core_roots, expand_legacy_profiles)
                    .chain()
                    .in_set(MigrationStepSet::Admit),
            )
            .add_systems(
                ProfileMigrationStep,
                settle.in_set(MigrationStepSet::Settle),
            );
    }
}

#[crate::system_set]
pub(super) struct MigrationBarrierSet;

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct ProfileMigrationStep;

#[crate::system_set]
enum MigrationStepSet {
    Admit,
    Relocate,
    Prune,
    Settle,
}

#[derive(Component, Clone, Debug)]
pub struct ProfileMigrationSpec {
    pub home: PathBuf,
    pub data: PathBuf,
    pub managed_data: PathBuf,
    pub disabled: bool,
}

impl ProfileMigrationSpec {
    pub fn current() -> Self {
        let paths = ProfilePaths::current();
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        Self {
            home,
            data: paths.shared_data(),
            managed_data: paths.application_data(),
            disabled: SessionEnvironment::is_test()
                || std::env::var_os("VMUX_DATA_DIR").is_some_and(|value| !value.is_empty()),
        }
    }
}

pub(super) struct ProfileMigrationSpecOps<'a>(pub(super) &'a ProfileMigrationSpec);

impl ProfileMigrationSpecOps<'_> {
    pub(super) fn config(&self) -> PathBuf {
        self.0.home.join(Product::config_name())
    }

    pub(super) fn spaces(&self) -> PathBuf {
        self.0.data.join("spaces")
    }

    fn recording(&self, profile: &str) -> PathBuf {
        self.0.data.join("profiles").join(profile).join("recording")
    }
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ProfileMigrationComplete;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MigrationRefusal {
    pub path: PathBuf,
    pub operation: &'static str,
    pub message: String,
}

#[derive(Component)]
struct MigrationPending;

#[derive(Component)]
struct MigratingCoreRoots;

#[derive(Component)]
struct MigratingLegacyProfiles;

#[derive(Component)]
struct PruningLegacyProfiles;

#[derive(Component)]
struct PruningSpaces;

#[derive(Component)]
struct MigrationOwner(Entity);

fn seed_default(existing: Query<Entity, With<ProfileMigrationSpec>>, mut commands: Commands) {
    if !existing.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("Profile migration"),
        ProfileMigrationSpec::current(),
        MigrationPending,
    ));
}

fn drive(world: &mut World) {
    let mut query = world.query_filtered::<Entity, (
        With<ProfileMigrationSpec>,
        Without<MigrationPending>,
        Without<ProfileMigrationComplete>,
    )>();
    let uninitialized: Vec<Entity> = query.iter(world).collect();
    for entity in uninitialized {
        world.entity_mut(entity).insert(MigrationPending);
    }
    let mut last_progress = None;
    let mut stalled = 0u8;
    loop {
        let mut remaining = world.query_filtered::<Entity, (
            With<ProfileMigrationSpec>,
            Without<ProfileMigrationComplete>,
        )>();
        let unfinished: Vec<Entity> = remaining.iter(world).collect();
        if unfinished.is_empty() {
            break;
        }
        world.run_schedule(ProfileMigrationStep);
        let progress = (
            world.entities().len(),
            world
                .query_filtered::<Entity, With<RelocationSettled>>()
                .iter(world)
                .count(),
            world
                .query_filtered::<Entity, With<RelocationMergingChildren>>()
                .iter(world)
                .count(),
            world
                .query_filtered::<Entity, With<PruneSettled>>()
                .iter(world)
                .count(),
            world
                .query_filtered::<Entity, With<PruneWaitingChildren>>()
                .iter(world)
                .count(),
            world
                .query_filtered::<Entity, With<ProfileMigrationComplete>>()
                .iter(world)
                .count(),
        );
        if last_progress == Some(progress) {
            stalled += 1;
            if stalled >= 4 {
                for root in unfinished {
                    let path = world
                        .get::<ProfileMigrationSpec>(root)
                        .map(|spec| spec.data.clone())
                        .unwrap_or_default();
                    world.spawn((
                        MigrationOwner(root),
                        MigrationRefusal {
                            path,
                            operation: "drive_migration_stalled",
                            message: "migration did not make progress".to_string(),
                        },
                    ));
                    world.entity_mut(root).insert(ProfileMigrationComplete);
                }
                break;
            }
        } else {
            stalled = 0;
            last_progress = Some(progress);
        }
    }
}

fn admit_core_roots(
    roots: Query<(Entity, &ProfileMigrationSpec), With<MigrationPending>>,
    mut commands: Commands,
) {
    for (root, spec) in &roots {
        commands.entity(root).remove::<MigrationPending>();
        if spec.disabled {
            commands.entity(root).insert(ProfileMigrationComplete);
            continue;
        }
        let config = ProfileMigrationSpecOps(spec).config();
        let spaces = ProfileMigrationSpecOps(spec).spaces();
        let recording = ProfileMigrationSpecOps(spec).recording("personal");
        let pairs = [
            (config.join("profiles/personal/spaces"), spaces.clone()),
            (config.join("spaces"), spaces),
            (config.join("recording"), recording),
            (config.join("agents"), spec.managed_data.join("agents")),
            (
                config.join("extensions"),
                spec.managed_data.join("extensions"),
            ),
            (config.join("lsp"), spec.managed_data.join("lsp")),
        ];
        for (index, (source, target)) in pairs.into_iter().enumerate() {
            commands.spawn((
                MigrationOwner(root),
                RelocationTask { source, target },
                RelocationOrder(vec![index]),
                RelocationPending,
            ));
        }
        commands.entity(root).insert(MigratingCoreRoots);
    }
}

fn expand_legacy_profiles(
    roots: Query<(Entity, &ProfileMigrationSpec), With<MigratingCoreRoots>>,
    active: Query<&MigrationOwner, (With<RelocationTask>, Without<RelocationSettled>)>,
    mut commands: Commands,
) {
    for (root, spec) in &roots {
        if active.iter().any(|owner| owner.0 == root) {
            continue;
        }
        commands
            .entity(root)
            .remove::<MigratingCoreRoots>()
            .insert(MigratingLegacyProfiles);
        let profiles_dir = ProfileMigrationSpecOps(spec).config().join("profiles");
        let observed = match NativeRelocation::observe(&profiles_dir) {
            Ok(observation) => observation,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(root),
                    MigrationRefusal {
                        path: profiles_dir,
                        operation: "observe_legacy_profiles",
                        message: error.to_string(),
                    },
                ));
                continue;
            }
        };
        if !observed.is_directory() {
            continue;
        }
        let children = match NativeRelocation::read_directory_entries(&profiles_dir) {
            Ok(children) => children,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(root),
                    MigrationRefusal {
                        path: profiles_dir,
                        operation: "read_legacy_profiles",
                        message: error.to_string(),
                    },
                ));
                continue;
            }
        };
        for (index, child) in children.into_iter().enumerate() {
            if !child.is_directory() {
                continue;
            }
            commands.spawn((
                MigrationOwner(root),
                RelocationTask {
                    source: profiles_dir.join(&child.name),
                    target: spec.data.join("profiles").join(&child.name),
                },
                RelocationOrder(vec![100, index]),
                RelocationPending,
            ));
        }
    }
}

fn settle(
    roots: Query<Entity, With<PruningSpaces>>,
    active_prunes: Query<&MigrationOwner, (With<PruneNode>, Without<PruneSettled>)>,
    mut commands: Commands,
) {
    for root in &roots {
        if active_prunes.iter().any(|owner| owner.0 == root) {
            continue;
        }
        commands
            .entity(root)
            .remove::<PruningSpaces>()
            .insert(ProfileMigrationComplete);
    }
}
