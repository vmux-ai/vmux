use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Component, Entity, IntoScheduleConfigs, Query, With, Without};

use crate::EntryObservation;
use crate::platform::RelocatedNoReplace;
use crate::storage::relocation::{DirectoryChildren, EnsuredParentDir, PrunedEmptyDir};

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

fn observe(
    tasks: Query<
        (Entity, &MigrationOwner, &RelocationTask),
        (With<RelocationSelected>, Without<RelocationObserved>),
    >,
    mut commands: Commands,
) {
    for (entity, owner, task) in &tasks {
        let source = match EntryObservation::try_from(task.source.as_path()) {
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
        if !source.exists {
            commands
                .entity(entity)
                .remove::<RelocationSelected>()
                .insert(RelocationSettled);
            continue;
        }
        let target = match EntryObservation::try_from(task.target.as_path()) {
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
        if !observed.target.exists {
            let result = EnsuredParentDir::try_from(task.target.as_path()).and_then(|_| {
                RelocatedNoReplace::try_from((task.source.as_path(), task.target.as_path()))
            });
            if let Err(error) = result {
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
        if observed.source.exists
            && observed.source.is_dir
            && !observed.source.is_symlink
            && observed.target.exists
            && observed.target.is_dir
            && !observed.target.is_symlink
        {
            let children = match DirectoryChildren::try_from(task.source.as_path()) {
                Ok(children) => children.0,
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
        if let Err(error) = PrunedEmptyDir::try_from(task.source.as_path()) {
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
