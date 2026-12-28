use std::io;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_contract::event::FileDirEntry;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use vmux_path::{BoundedFile, DirectoryEntries};

use crate::platform::FileMetadata;

pub(super) struct FileJobsPlugin;

impl Plugin for FileJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<InspectOutcome>::default(),
            BlockingTaskPlugin::<DirectoryOutcome>::default(),
            BlockingTaskPlugin::<BytesOutcome>::default(),
        ))
        .add_systems(
            Update,
            (submit_inspect, submit_directory, submit_bytes).in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone)]
pub(crate) struct Inspect {
    pub path: PathBuf,
}

#[derive(Component)]
pub(crate) struct InspectOutcome(pub io::Result<std::fs::Metadata>);

#[derive(Component, Clone)]
pub(crate) struct Directory {
    pub path: PathBuf,
}

#[derive(Component)]
pub(crate) struct DirectoryOutcome(pub io::Result<Vec<FileDirEntry>>);

#[derive(Component, Clone)]
pub(crate) struct Bytes {
    pub path: PathBuf,
    pub maximum: u64,
}

#[derive(Component)]
pub(crate) struct BytesOutcome(pub io::Result<Vec<u8>>);

fn submit_inspect(
    pending: Populated<
        (Entity, &Inspect, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<InspectOutcome>>,
        ),
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        if submit.spawn(entity, Lane::Short, move || {
            InspectOutcome(FileMetadata::try_from(path.as_path()).map(|metadata| metadata.0))
        }) {
            commands
                .entity(entity)
                .try_remove::<Inspect>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_directory(
    pending: Populated<
        (Entity, &Directory, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DirectoryOutcome>>,
        ),
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> io::Result<Vec<FileDirEntry>> {
                let directory = DirectoryEntries::try_from(path.as_path())?.0;
                let mut entries = Vec::new();
                for entry in directory {
                    let Ok(entry) = entry else {
                        continue;
                    };
                    let entry_path = entry.path();
                    let is_dir = match entry.file_type() {
                        Ok(kind) if kind.is_dir() => true,
                        Ok(kind) if kind.is_symlink() => {
                            FileMetadata::try_from(entry_path.as_path())
                                .is_ok_and(|metadata| metadata.0.is_dir())
                        }
                        _ => false,
                    };
                    entries.push(FileDirEntry {
                        name: entry.file_name().to_string_lossy().into_owned(),
                        path: entry_path.to_string_lossy().into_owned(),
                        is_dir,
                    });
                }
                Ok(entries)
            })();
            DirectoryOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<Directory>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_bytes(
    pending: Populated<
        (Entity, &Bytes, &OperationState),
        (With<Operation>, Without<BlockingTaskRunning<BytesOutcome>>),
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        let maximum = request.maximum;
        if submit.spawn(entity, Lane::Short, move || {
            BytesOutcome(BoundedFile::read_following_symlinks(&path, maximum))
        }) {
            commands
                .entity(entity)
                .try_remove::<Bytes>()
                .try_insert(OperationState::Running);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn run_bytes(app: &mut App, path: PathBuf, maximum: u64) -> io::Result<Vec<u8>> {
        let entity = app
            .world_mut()
            .spawn((
                vmux_ecs::OperationBundle::try_new("test.bytes").unwrap(),
                Bytes { path, maximum },
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if let Some(outcome) = app.world_mut().entity_mut(entity).take::<BytesOutcome>() {
                app.world_mut().despawn(entity);
                return outcome.0;
            }
            assert!(Instant::now() < deadline, "bytes job did not finish");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn bytes_job_rejects_fifo_without_blocking_and_follows_regular_symlinks() {
        let mut app = App::new();
        app.add_plugins((
            vmux_test::TestCorePlugins,
            vmux_job::JobsPlugin,
            FileJobsPlugin,
        ));
        let dir = vmux_test::TestTempDir::new("vmux-ed-file-jobs").unwrap();
        let fifo = dir.join("pipe");
        let cname = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
        let err = run_bytes(&mut app, fifo, 1024).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        let target = dir.write_file("target.txt", b"ok").unwrap();
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(run_bytes(&mut app, link, 1024).unwrap(), b"ok");
    }
}
