use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{AsyncIoTask, TaskError};

use super::io::{Migrated, Paths};
use super::{Idle, LegacyToolsMigration, StoreLease};

pub(super) struct MigrationPlugin;

impl Plugin for MigrationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (cancel, begin, finish)
                .chain()
                .after(crate::ToolTaskSet::Start)
                .before(super::read::ReadSet)
                .before(super::write::WriteSet),
        );
    }
}

#[derive(Component)]
pub(super) struct PendingMigration {
    pub(super) for_write: bool,
}

#[derive(Component)]
pub(super) struct MigrationOutcome(pub(super) Result<(), String>);

#[derive(Component)]
struct Migrating;

fn cancel(
    requests: Query<(Entity, &vmux_ecs::OperationState), (With<PendingMigration>, Idle)>,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if matches!(
            state,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Migrating, PendingMigration, Migrated, TaskError<Migrated>)>()
            .insert(MigrationOutcome(Err(
                "tool storage migration canceled".into()
            )));
    }
}

fn begin(
    requests: Query<
        (Entity, &Paths, &PendingMigration),
        (With<StoreLease>, Without<Migrating>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, paths, request) in &requests {
        let config_dir = paths.config_dir.clone();
        let for_write = request.for_write;
        commands
            .entity(entity)
            .remove::<(MigrationOutcome, Migrated, TaskError<Migrated>)>()
            .insert((
                Migrating,
                AsyncIoTask::spawn(async move {
                    if for_write {
                        LegacyToolsMigration(&config_dir)
                            .migrate_for_write()
                            .map(|()| Migrated)
                            .map_err(|error| error.to_string())
                    } else {
                        LegacyToolsMigration(&config_dir)
                            .migrate()
                            .map(|()| Migrated)
                            .map_err(|error| error.to_string())
                    }
                }),
            ));
    }
}

fn finish(
    requests: Query<
        (Entity, Option<&Migrated>, Option<&TaskError<Migrated>>),
        (With<Migrating>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, migrated, failure) in &requests {
        let result = match (migrated, failure) {
            (_, Some(error)) => Err(error.to_string()),
            (Some(_), None) => Ok(()),
            (None, None) => continue,
        };
        commands
            .entity(entity)
            .remove::<(Migrating, PendingMigration, Migrated, TaskError<Migrated>)>()
            .insert(MigrationOutcome(result));
    }
}
