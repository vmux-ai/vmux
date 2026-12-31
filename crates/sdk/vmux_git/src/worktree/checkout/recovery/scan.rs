use super::super::io::{
    self, BlockingResultData as ResultData, BlockingResultDataItem as ResultDataItem,
    BlockingResultFilter as ResultFilter, DirectoryPathsOutcome, ReadFileOutcome,
};
use super::{
    JournalFile, NativeJob, Pending, Record, RecoverCheckouts, Recovery, RecoveryPhase,
    RepositoryDirectory, StartNativeIo, Unreadable,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, Operation, OperationState};

pub(super) struct RecoveryScanPlugin;

impl Plugin for RecoveryScanPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (accept, repositories, journals, read)
                .chain()
                .in_set(RecoveryPhase::Scan),
        );
    }
}

fn accept(
    mut requests: MessageReader<RecoverCheckouts>,
    operations: Query<&OperationState, (With<Operation>, Without<Recovery>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !operations
            .get(request.operation)
            .is_ok_and(|state| *state == OperationState::Pending)
        {
            continue;
        }
        commands.entity(request.operation).insert((
            Recovery,
            Pending,
            Cwd(request.managed_root.clone()),
            OperationState::Running,
        ));
    }
}

fn repositories(
    operations: Query<(Entity, &Cwd, Option<&NativeJob>), (With<Recovery>, With<Pending>)>,
    completed: Query<ResultData<DirectoryPathsOutcome>, ResultFilter<DirectoryPathsOutcome>>,
    mut commands: Commands,
) {
    for (operation, root, job) in &operations {
        let Some(job) = job else {
            commands.queue(StartNativeIo(
                operation,
                operation,
                io::DirectoryPaths(root.0.clone()),
                false,
            ));
            continue;
        };
        let Ok(ResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        let result = match (outcome, failed) {
            (Some(io::DirectoryPathsOutcome(result)), _) => result.as_ref().map_err(Clone::clone),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        match result {
            Ok(Some(paths)) => {
                for path in paths {
                    commands.spawn((
                        Name::new("Checkout journal repository directory"),
                        RepositoryDirectory,
                        Cwd(path.join(".leases")),
                        Pending,
                        ChildOf(operation),
                    ));
                }
            }
            Ok(None) => {}
            Err(error) => {
                commands.entity(operation).insert(Unreadable(error));
            }
        }
        commands.entity(job.0).try_despawn();
        commands.entity(operation).remove::<(NativeJob, Pending)>();
    }
}

fn journals(
    directories: Query<
        (Entity, &Cwd, &ChildOf, Option<&NativeJob>),
        (With<RepositoryDirectory>, With<Pending>),
    >,
    completed: Query<ResultData<DirectoryPathsOutcome>, ResultFilter<DirectoryPathsOutcome>>,
    mut commands: Commands,
) {
    for (directory, cwd, root, job) in &directories {
        let Some(job) = job else {
            commands.queue(StartNativeIo(
                root.parent(),
                directory,
                io::DirectoryPaths(cwd.0.clone()),
                false,
            ));
            continue;
        };
        let Ok(ResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        let result = match (outcome, failed) {
            (Some(io::DirectoryPathsOutcome(result)), _) => result.as_ref().map_err(Clone::clone),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        match result {
            Ok(Some(paths)) => {
                for path in paths {
                    if path.extension().is_none_or(|extension| extension != "json") {
                        continue;
                    }
                    commands.spawn((
                        Name::new("Persisted checkout journal"),
                        JournalFile,
                        Cwd(path.clone()),
                        Pending,
                        ChildOf(root.parent()),
                    ));
                }
            }
            Ok(None) => {}
            Err(error) => {
                commands
                    .entity(directory)
                    .insert(Unreadable(error))
                    .remove::<(NativeJob, Pending)>();
                commands.entity(job.0).try_despawn();
                continue;
            }
        }
        commands.entity(job.0).try_despawn();
        commands.entity(directory).try_despawn();
    }
}

fn read(
    files: Query<(Entity, &Cwd, &ChildOf, Option<&NativeJob>), (With<JournalFile>, With<Pending>)>,
    completed: Query<ResultData<ReadFileOutcome>, ResultFilter<ReadFileOutcome>>,
    mut commands: Commands,
) {
    for (file, cwd, root, job) in &files {
        let Some(job) = job else {
            commands.queue(StartNativeIo(
                root.parent(),
                file,
                io::ReadFile {
                    path: cwd.0.clone(),
                    max_bytes: 1_048_576,
                },
                false,
            ));
            continue;
        };
        let Ok(ResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        let record = match (outcome, failed) {
            (Some(io::ReadFileOutcome(Ok(bytes))), _) if bytes.len() <= 1_048_576 => {
                serde_json::from_slice::<Record>(bytes).map_err(|error| error.to_string())
            }
            (Some(io::ReadFileOutcome(Ok(_))), _) => {
                Err("checkout journal exceeds the read limit".to_string())
            }
            (Some(io::ReadFileOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        match record {
            Ok(record)
                if record.repository.is_absolute()
                    && record.common_dir.is_absolute()
                    && record.path.is_absolute()
                    && !record.branch.is_empty()
                    && !record.branch.starts_with('-') =>
            {
                commands.entity(file).insert(record);
            }
            Ok(_) => {
                commands.entity(file).insert(Unreadable(
                    "checkout journal contains invalid paths or branch".into(),
                ));
            }
            Err(error) => {
                commands.entity(file).insert(Unreadable(error));
            }
        }
        commands.entity(job.0).try_despawn();
        commands.entity(file).remove::<(NativeJob, Pending)>();
    }
}
