use std::fs::Metadata as FsMetadata;
use std::io;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_contract::event::{FileDirEntry, FileEncoding};
use vmux_ecs::{Operation, OperationState, OperationTarget};
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, JobSet, JobWake, Lane,
};

use vmux_path::{BoundedFile, DirectoryEntries};

use super::editor::FileView;
use super::file_lifecycle::LoadFailure;
use crate::encoding::DecodedText;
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
pub(crate) struct InspectOutcome(pub io::Result<FsMetadata>);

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

#[derive(Component)]
pub(super) struct Load;

#[derive(Component)]
pub(super) struct Source(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Encoding(pub(super) FileEncoding);

#[derive(Component)]
pub(super) struct Heavy;

#[derive(Component)]
pub(super) struct Metadata(pub(super) Result<FsMetadata, String>);

#[derive(Component)]
pub(super) struct Missing;

#[derive(Component)]
pub(super) struct ReadText;

#[derive(Component)]
pub(super) struct Text(pub(super) DecodedText);

#[derive(Message)]
pub(super) struct Failed(
    pub(super) Entity,
    pub(super) LoadFailure,
    pub(super) String,
    pub(super) bool,
);

#[derive(QueryData)]
pub(super) struct LoadOperation {
    pub(super) source: &'static Source,
    pub(super) target: &'static OperationTarget,
    pub(super) encoding: Option<&'static Encoding>,
    pub(super) state: &'static OperationState,
}

#[derive(Component)]
pub(super) struct FileLoadTask {
    pub(super) operation: Entity,
}

#[derive(QueryData)]
pub(super) struct LoadView {
    pub(super) view: &'static FileView,
    pub(super) task: &'static FileLoadTask,
}

pub(super) struct ActiveLoad<'a>(pub(super) Option<(Entity, &'a Path, Option<FileEncoding>)>);

impl<'a>
    From<(
        Entity,
        &'a Query<'_, '_, LoadOperation, With<Load>>,
        &'a Query<'_, '_, LoadView>,
    )> for ActiveLoad<'a>
{
    fn from(
        (operation, operations, views): (
            Entity,
            &'a Query<'_, '_, LoadOperation, With<Load>>,
            &'a Query<'_, '_, LoadView>,
        ),
    ) -> Self {
        let Ok(row) = operations.get(operation) else {
            return Self(None);
        };
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            return Self(None);
        }
        let Ok(view) = views.get(row.target.entity()) else {
            return Self(None);
        };
        if view.task.operation != operation || view.view.path != row.source.0 {
            return Self(None);
        }
        Self(Some((
            row.target.entity(),
            &row.source.0,
            row.encoding.map(|e| e.0),
        )))
    }
}

#[derive(QueryData)]
pub(super) struct OutcomeRow<O: Component> {
    pub(super) job: Entity,
    pub(super) outcome: Option<&'static O>,
    pub(super) failed: Option<&'static BlockingTaskFailed<O>>,
    pub(super) parent: &'static ChildOf,
}

fn submit_inspect(
    pending: Populated<
        (Entity, &Inspect, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<InspectOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                InspectOutcome(FileMetadata::try_from(path.as_path()).map(|metadata| metadata.0))
            },
        ))
        .0
        {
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
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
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
            },
        ))
        .0
        {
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
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        let maximum = request.maximum;
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| BytesOutcome(BoundedFile::read_following_symlinks(&path, maximum)),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Bytes>()
                .try_insert(OperationState::Running);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::os::unix::fs::symlink;
    use std::thread;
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
            thread::sleep(Duration::from_millis(2));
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
        let dir = vmux_test::TempDir::new("vmux-ed-file-jobs").unwrap();
        let fifo = dir.join("pipe");
        let cname = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
        let err = run_bytes(&mut app, fifo, 1024).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        let target = dir.write_file("target.txt", b"ok").unwrap();
        let link = dir.join("link.txt");
        symlink(&target, &link).unwrap();
        assert_eq!(run_bytes(&mut app, link, 1024).unwrap(), b"ok");
    }
}
