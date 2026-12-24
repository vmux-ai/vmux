use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliResult;
use vmux_path::AtomicFile;

use super::{
    GeneratedFiles, ScaffoldDirsReady, ScaffoldError, ScaffoldFailure, ScaffoldPlanned,
    ScaffoldRequest, ScaffoldSet, ScaffoldTarget, ScaffoldWritten, TargetDir,
};
use crate::fs_jobs::CreateDirAll;

pub(super) struct ExecutePlugin;

impl Plugin for ExecutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (prepare_dirs, write_files)
                .chain()
                .in_set(ScaffoldSet::Write),
        );
    }
}

type PendingDirPrep<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<ScaffoldRequest>,
        With<ScaffoldPlanned>,
        Without<ScaffoldDirsReady>,
        Without<CliResult>,
    ),
>;

type PendingWrites<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<ScaffoldRequest>,
        With<ScaffoldDirsReady>,
        Without<ScaffoldWritten>,
        Without<CliResult>,
    ),
>;

fn prepare_dirs(
    requests: PendingDirPrep<'_, '_>,
    targets: Query<(&ChildOf, &TargetDir, &GeneratedFiles), With<ScaffoldTarget>>,
    mut commands: Commands,
) {
    for entity in &requests {
        let Some((_, target_dir, files)) = targets
            .iter()
            .find(|(parent, _, _)| parent.parent() == entity)
        else {
            continue;
        };
        let mut failed = CreateDirAll::try_from(target_dir.0.clone())
            .err()
            .map(|error| ScaffoldError::Io {
                path: target_dir.0.clone(),
                detail: error.to_string(),
            });
        if failed.is_none() {
            for file in &files.0 {
                let destination = target_dir.0.join(&file.relative);
                if let Some(parent) = destination.parent()
                    && let Err(error) = CreateDirAll::try_from(parent.to_path_buf())
                {
                    failed = Some(ScaffoldError::Io {
                        path: parent.to_path_buf(),
                        detail: error.to_string(),
                    });
                    break;
                }
            }
        }
        if let Some(failure) = failed {
            let message = failure.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(failure), CliResult(Err(message))));
        } else {
            commands.entity(entity).insert(ScaffoldDirsReady);
        }
    }
}

fn write_files(
    requests: PendingWrites<'_, '_>,
    targets: Query<(&ChildOf, &TargetDir, &GeneratedFiles), With<ScaffoldTarget>>,
    mut commands: Commands,
) {
    for entity in &requests {
        let Some((_, target_dir, files)) = targets
            .iter()
            .find(|(parent, _, _)| parent.parent() == entity)
        else {
            continue;
        };
        let mut failed = None;
        for file in &files.0 {
            let destination = target_dir.0.join(&file.relative);
            if let Err(error) = AtomicFile::write(&destination, file.contents.as_bytes()) {
                failed = Some(ScaffoldError::Io {
                    path: destination,
                    detail: error.to_string(),
                });
                break;
            }
        }
        if let Some(failure) = failed {
            let message = failure.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(failure), CliResult(Err(message))));
        } else {
            commands.entity(entity).insert(ScaffoldWritten);
        }
    }
}
