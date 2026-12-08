use std::io;
use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Component, Entity, IntoScheduleConfigs, Query, With, Without};
use vmux_profile::{DirectoryChild, EntryObservation, NativeRelocation};

use super::{MigrationOwner, MigrationRefusal, MigrationStepSet, ProfileMigrationStep};

pub(super) struct RelocationPlugin;

impl Plugin for RelocationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            ProfileMigrationStep,
            (select_next, observe, execute, settle_parents)
                .chain()
                .in_set(MigrationStepSet::Relocate),
        );
    }
}

#[derive(Component)]
pub(super) struct RelocationTask {
    pub(super) source: PathBuf,
    pub(super) target: PathBuf,
}

struct RelocationTaskOps<'a>(&'a RelocationTask);

impl RelocationTaskOps<'_> {
    fn observe_source(&self) -> io::Result<EntryObservation> {
        NativeRelocation::observe(&self.0.source)
    }

    fn observe_target(&self) -> io::Result<EntryObservation> {
        NativeRelocation::observe(&self.0.target)
    }

    fn read_source_children(&self) -> io::Result<Vec<DirectoryChild>> {
        NativeRelocation::read_directory_entries(&self.0.source)
    }

    fn relocate(&self) -> io::Result<()> {
        NativeRelocation::ensure_parent(&self.0.target)?;
        NativeRelocation::relocate_no_replace(&self.0.source, &self.0.target)
    }

    fn prune_source(&self) -> io::Result<()> {
        NativeRelocation::remove_empty_directory(&self.0.source)
    }
}

#[derive(Component)]
struct RelocationParent(Entity);

#[derive(Component, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RelocationOrder(pub(super) Vec<usize>);

#[derive(Component)]
pub(super) struct RelocationPending;

#[derive(Component)]
struct RelocationSelected;

#[derive(Component)]
struct RelocationObserved {
    source: EntryObservation,
    target: EntryObservation,
}

#[derive(Component)]
pub(super) struct RelocationMergingChildren;

#[derive(Component)]
pub(super) struct RelocationSettled;

#[allow(clippy::type_complexity)]
fn select_next(
    selected: Query<Entity, With<RelocationSelected>>,
    pending: Query<(Entity, &RelocationOrder), (With<RelocationTask>, With<RelocationPending>)>,
    mut commands: Commands,
) {
    if !selected.is_empty() {
        return;
    }
    let mut next: Option<(Entity, &RelocationOrder)> = None;
    for (entity, order) in &pending {
        if next.is_none_or(|(_, best)| order < best) {
            next = Some((entity, order));
        }
    }
    if let Some((entity, _)) = next {
        commands
            .entity(entity)
            .remove::<RelocationPending>()
            .insert(RelocationSelected);
    }
}

#[allow(clippy::type_complexity)]
fn observe(
    tasks: Query<
        (Entity, &MigrationOwner, &RelocationTask),
        (With<RelocationSelected>, Without<RelocationObserved>),
    >,
    mut commands: Commands,
) {
    for (entity, owner, task) in &tasks {
        let source = match RelocationTaskOps(task).observe_source() {
            Ok(observation) => observation,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: task.source.clone(),
                        operation: "observe_source",
                        message: error.to_string(),
                    },
                ));
                commands
                    .entity(entity)
                    .remove::<RelocationSelected>()
                    .insert(RelocationSettled);
                continue;
            }
        };
        if source.is_missing() {
            commands
                .entity(entity)
                .remove::<RelocationSelected>()
                .insert(RelocationSettled);
            continue;
        }
        let target = match RelocationTaskOps(task).observe_target() {
            Ok(observation) => observation,
            Err(error) => {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: task.target.clone(),
                        operation: "observe_target",
                        message: error.to_string(),
                    },
                ));
                commands
                    .entity(entity)
                    .remove::<RelocationSelected>()
                    .insert(RelocationSettled);
                continue;
            }
        };
        commands
            .entity(entity)
            .insert(RelocationObserved { source, target });
    }
}

fn execute(
    tasks: Query<
        (
            Entity,
            &MigrationOwner,
            &RelocationTask,
            &RelocationOrder,
            &RelocationObserved,
        ),
        With<RelocationSelected>,
    >,
    mut commands: Commands,
) {
    for (entity, owner, task, order, observed) in &tasks {
        commands
            .entity(entity)
            .remove::<(RelocationSelected, RelocationObserved)>();
        if observed.target.is_missing() {
            if let Err(error) = RelocationTaskOps(task).relocate() {
                commands.spawn((
                    MigrationOwner(owner.0),
                    MigrationRefusal {
                        path: task.source.clone(),
                        operation: "relocate_no_replace",
                        message: error.to_string(),
                    },
                ));
            }
            commands.entity(entity).insert(RelocationSettled);
            continue;
        }
        if observed.source.is_directory() && observed.target.is_directory() {
            let children = match RelocationTaskOps(task).read_source_children() {
                Ok(children) => children,
                Err(error) => {
                    commands.spawn((
                        MigrationOwner(owner.0),
                        MigrationRefusal {
                            path: task.source.clone(),
                            operation: "read_source_children",
                            message: error.to_string(),
                        },
                    ));
                    commands.entity(entity).insert(RelocationSettled);
                    continue;
                }
            };
            for (index, child) in children.into_iter().enumerate() {
                let mut child_order = order.0.clone();
                child_order.push(index);
                commands.spawn((
                    MigrationOwner(owner.0),
                    RelocationParent(entity),
                    RelocationTask {
                        source: task.source.join(&child.name),
                        target: task.target.join(&child.name),
                    },
                    RelocationOrder(child_order),
                    RelocationPending,
                ));
            }
            commands.entity(entity).insert(RelocationMergingChildren);
            continue;
        }
        commands.spawn((
            MigrationOwner(owner.0),
            MigrationRefusal {
                path: task.target.clone(),
                operation: "preserve_occupied_target",
                message: "target already exists and cannot be merged".to_string(),
            },
        ));
        commands.entity(entity).insert(RelocationSettled);
    }
}

fn settle_parents(
    parents: Query<(Entity, &MigrationOwner, &RelocationTask), With<RelocationMergingChildren>>,
    unsettled_children: Query<
        &RelocationParent,
        (With<RelocationTask>, Without<RelocationSettled>),
    >,
    mut commands: Commands,
) {
    for (parent, owner, task) in &parents {
        if unsettled_children.iter().any(|link| link.0 == parent) {
            continue;
        }
        if let Err(error) = RelocationTaskOps(task).prune_source() {
            commands.spawn((
                MigrationOwner(owner.0),
                MigrationRefusal {
                    path: task.source.clone(),
                    operation: "prune_merged_source",
                    message: error.to_string(),
                },
            ));
        }
        commands
            .entity(parent)
            .remove::<RelocationMergingChildren>()
            .insert(RelocationSettled);
    }
}
