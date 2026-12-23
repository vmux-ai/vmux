use std::fs::OpenOptions;
use std::io::{self, Read};
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::event::FileDirEntry;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use crate::platform::{EditorPlatform, Host};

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

type PendingInspect<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Inspect, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<InspectOutcome>>,
    ),
>;

type PendingDirectory<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Directory, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<DirectoryOutcome>>,
    ),
>;

type PendingBytes<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Bytes, &'static OperationState),
    (With<Operation>, Without<BlockingTaskRunning<BytesOutcome>>),
>;

fn submit_inspect(pending: PendingInspect, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        if submit.spawn(entity, Lane::Short, move || {
            InspectOutcome(std::fs::metadata(path))
        }) {
            commands
                .entity(entity)
                .try_remove::<Inspect>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_directory(pending: PendingDirectory, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> io::Result<Vec<FileDirEntry>> {
                let directory = std::fs::read_dir(&path)?;
                let mut entries = Vec::new();
                for entry in directory {
                    let Ok(entry) = entry else {
                        continue;
                    };
                    let entry_path = entry.path();
                    let is_dir = match entry.file_type() {
                        Ok(kind) if kind.is_dir() => true,
                        Ok(kind) if kind.is_symlink() => {
                            std::fs::metadata(&entry_path).is_ok_and(|metadata| metadata.is_dir())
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

fn submit_bytes(pending: PendingBytes, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        let maximum = request.maximum;
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> io::Result<Vec<u8>> {
                let mut options = OpenOptions::new();
                options.read(true);
                Host::apply_nonblock(&mut options);
                let file = options.open(&path)?;
                if !file.metadata()?.file_type().is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "not a regular file",
                    ));
                }
                let mut bytes = Vec::new();
                file.take(maximum.saturating_add(1))
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 > maximum {
                    return Err(io::Error::other(format!(
                        "file too large (max {maximum} bytes)"
                    )));
                }
                Ok(bytes)
            })();
            BytesOutcome(result)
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
                Operation::bundle("test.bytes").unwrap(),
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
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            FileJobsPlugin,
        ));
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe");
        let cname = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
        let err = run_bytes(&mut app, fifo, 1024).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        let target = dir.path().join("target.txt");
        std::fs::write(&target, b"ok").unwrap();
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(run_bytes(&mut app, link, 1024).unwrap(), b"ok");
    }
}
