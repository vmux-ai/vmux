use std::env;
use std::error::Error;
use std::fmt;
use std::fs::{File, Metadata};
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::time::SystemTime;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, OperationPolicy, OperationState};
use vmux_job::{CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskSpawned};
use vmux_path::{CreatedNewFile, DirectoryTreeCreated, FileRemoved};

use super::links::{PathChanged, PathReceipt};
use super::{CleanupIoData, CleanupIoFilter, PendingIoData, PendingIoFilter};
use crate::platform::{DeviceInode, ExclusiveMove};
use crate::storage::IoFs;

pub(super) struct FilesIoPlugin;

impl Plugin for FilesIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<ObservePathOutcome>::default(),
            WorkerTaskPlugin::<MovePathOutcome>::default(),
            WorkerTaskPlugin::<CopyFileOutcome>::default(),
            WorkerTaskPlugin::<CreateDirectoryOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_observe_path,
                submit_move_path,
                submit_copy,
                submit_create_directory,
            )
                .in_set(JobSet::Submit),
        )
        .add_systems(
            PostUpdate,
            (
                cleanup_request::<ObservePath>,
                cleanup_request::<MovePath>,
                cleanup_request::<CopyFile>,
                cleanup_request::<CreateDirectory>,
            )
                .in_set(JobSet::Cleanup),
        );
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

fn cleanup_request<In: Component>(
    requests: Query<CleanupIoData, CleanupIoFilter<In>>,
    mut commands: Commands,
) {
    for row in &requests {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<In>();
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct ObservePath {
    pub path: PathBuf,
}

#[derive(Component)]
pub struct ObservePathOutcome(pub Result<PathFacts, String>);

fn submit_observe_path(
    pending: Query<PendingIoData<ObservePath>, PendingIoFilter<ObservePathOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<ObservePath>();
            continue;
        }
        if row.policy == Some(&OperationPolicy::SerializePerTarget) && !row.admitted {
            continue;
        }
        let entity = row.entity;
        let job = row.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if bool::from(&cancel) {
                        return Err("path observation canceled".into());
                    }
                    let path = if job.path.is_absolute() {
                        job.path
                    } else {
                        env::current_dir()
                            .map_err(|error| error.to_string())?
                            .join(job.path)
                    };
                    let metadata = match path.symlink_metadata() {
                        Ok(metadata) => Some(metadata),
                        Err(error) if error.kind() == ErrorKind::NotFound => None,
                        Err(error) => return Err(error.to_string()),
                    };
                    Ok(PathFacts {
                        path: vmux_path::PathIdentity::resolve(path)
                            .as_path()
                            .to_path_buf(),
                        metadata,
                    })
                })();
                ObservePathOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<ObservePath>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Clone)]
pub struct PathFacts {
    pub path: PathBuf,
    pub metadata: Option<Metadata>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileIdentityError {
    Platform(String),
    Io(String),
}

impl fmt::Display for FileIdentityError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Platform(detail) | Self::Io(detail) => formatter.write_str(detail),
        }
    }
}

impl Error for FileIdentityError {}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileIdentity {
    device: u64,
    inode: u64,
    revision: Option<(u64, SystemTime)>,
}

impl TryFrom<&Metadata> for FileIdentity {
    type Error = FileIdentityError;

    fn try_from(metadata: &Metadata) -> Result<Self, Self::Error> {
        let (device, inode) = DeviceInode::try_from(metadata)
            .map_err(FileIdentityError::Platform)?
            .0;
        let revision = if metadata.is_file() {
            Some((
                metadata.len(),
                metadata
                    .modified()
                    .map_err(|error| FileIdentityError::Io(error.to_string()))?,
            ))
        } else {
            None
        };
        Ok(Self {
            device,
            inode,
            revision,
        })
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct MovePath {
    pub source: PathBuf,
    pub target: PathBuf,
    pub expected: FileIdentity,
    pub receipt: PathReceipt,
}

#[derive(Component)]
pub struct MovePathOutcome(pub Result<PathChanged, String>);

fn submit_move_path(
    pending: Query<PendingIoData<MovePath>, PendingIoFilter<MovePathOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<MovePath>();
            continue;
        }
        if row.policy == Some(&OperationPolicy::SerializePerTarget) && !row.admitted {
            continue;
        }
        let entity = row.entity;
        let job = row.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if bool::from(&cancel) {
                        return Err("path move canceled".into());
                    }
                    if !job.source.is_absolute() || !job.target.is_absolute() {
                        return Err("move paths must be absolute".into());
                    }
                    let metadata = job
                        .source
                        .symlink_metadata()
                        .map_err(|error| error.to_string())?;
                    if !FileIdentity::try_from(&metadata)
                        .is_ok_and(|observed| observed == job.expected)
                    {
                        return Err(format!("move source changed: {}", job.source.display()));
                    }
                    let parent = job.target.parent().ok_or("move target has no parent")?;
                    DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
                    if bool::from(&cancel) {
                        return Err("path move canceled".into());
                    }
                    let _ = ExclusiveMove::try_from((job.source.as_path(), job.target.as_path()))?;
                    Ok(PathChanged::from(&job.receipt))
                })();
                MovePathOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<MovePath>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct CopyFile {
    pub source: PathBuf,
    pub target: PathBuf,
    pub expected: FileIdentity,
}

#[derive(Component)]
pub struct CopyFileOutcome(pub Result<BytesCopied, String>);

fn submit_copy(
    pending: Query<PendingIoData<CopyFile>, PendingIoFilter<CopyFileOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<CopyFile>();
            continue;
        }
        if row.policy == Some(&OperationPolicy::SerializePerTarget) && !row.admitted {
            continue;
        }
        let entity = row.entity;
        let job = row.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |cancel: CancelToken| {
                let result = (|| {
                    if bool::from(&cancel) {
                        return Err("file copy canceled".into());
                    }
                    if !job.source.is_absolute() || !job.target.is_absolute() {
                        return Err("copy paths must be absolute".into());
                    }
                    let mut source = File::try_from(IoFs {
                        path: job.source.clone(),
                        nofollow: true,
                    })
                    .map_err(|error| error.to_string())?;
                    let metadata = source.metadata().map_err(|error| error.to_string())?;
                    if !metadata.is_file()
                        || !FileIdentity::try_from(&metadata)
                            .is_ok_and(|observed| observed == job.expected)
                    {
                        return Err("copy source is not the accepted regular file".into());
                    }
                    if metadata.len() > 8 * 1024 * 1024 * 1024 {
                        return Err("file copy exceeds 8589934592 bytes".into());
                    }
                    let parent = job.target.parent().ok_or("copy target has no parent")?;
                    DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
                    let mut target = CreatedNewFile::try_from(job.target.as_path())
                        .map(|file| file.0)
                        .map_err(|error| error.to_string())?;
                    let mut partial = PartialTarget(Some(job.target.clone()));
                    let mut bytes = 0_u64;
                    let mut buffer = [0; 65536];
                    loop {
                        if bool::from(&cancel) {
                            drop(target);
                            return Err("file copy canceled".into());
                        }
                        let count = source
                            .read(&mut buffer)
                            .map_err(|error| error.to_string())?;
                        if count == 0 {
                            break;
                        }
                        bytes += count as u64;
                        if bytes > 8 * 1024 * 1024 * 1024 {
                            drop(target);
                            return Err("file copy exceeds 8589934592 bytes".into());
                        }
                        if let Err(error) = target.write_all(&buffer[..count]) {
                            drop(target);
                            return Err(error.to_string());
                        }
                    }
                    let final_metadata = source.metadata().map_err(|error| error.to_string())?;
                    if !FileIdentity::try_from(&final_metadata)
                        .is_ok_and(|observed| observed == job.expected)
                    {
                        drop(target);
                        return Err("copy source changed before drain".into());
                    }
                    if let Err(error) = target.set_permissions(metadata.permissions()) {
                        drop(target);
                        return Err(error.to_string());
                    }
                    partial.0 = None;
                    Ok(BytesCopied(bytes))
                })();
                CopyFileOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<CopyFile>()
                .try_insert(OperationState::Running);
        }
    }
}

struct PartialTarget(Option<PathBuf>);

impl Drop for PartialTarget {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = FileRemoved::try_from(path.as_path());
        }
    }
}

#[derive(Component, Clone, Copy)]
pub struct BytesCopied(pub u64);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct CreateDirectory {
    pub path: PathBuf,
}

#[derive(Component)]
pub struct CreateDirectoryOutcome(pub Result<DirectoryCreated, String>);

fn submit_create_directory(
    pending: Query<PendingIoData<CreateDirectory>, PendingIoFilter<CreateDirectoryOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<CreateDirectory>();
            continue;
        }
        if row.policy == Some(&OperationPolicy::SerializePerTarget) && !row.admitted {
            continue;
        }
        let entity = row.entity;
        let path = row.job.path.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = if bool::from(&cancel) {
                    Err("directory creation canceled".into())
                } else {
                    DirectoryTreeCreated::try_from(path.as_path())
                        .map(|_| DirectoryCreated(path))
                        .map_err(|error| error.to_string())
                };
                CreateDirectoryOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<CreateDirectory>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Clone)]
pub struct DirectoryCreated(pub PathBuf);

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::super::links::PathReceiptStatus;
    use super::*;

    struct Fixture {
        app: App,
        directory: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                vmux_job::JobsPlugin,
                crate::io::ObservationIoPlugin,
            ));
            Self {
                app,
                directory: tempfile::tempdir().unwrap(),
            }
        }

        fn run<In: Component, Out: Component>(&mut self, job: In) -> Out {
            let entity = self
                .app
                .world_mut()
                .spawn((
                    vmux_ecs::OperationBundle::try_new("test.native.file")
                        .unwrap()
                        .running(),
                    vmux_ecs::OperationRetained,
                    job,
                ))
                .id();
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                self.app.update();
                if let Some(result) = self.app.world_mut().entity_mut(entity).take::<Out>() {
                    self.app.world_mut().despawn(entity);
                    return result;
                }
                assert!(Instant::now() < deadline, "native file job did not return");
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn file_copy_preserves_exact_bytes_and_refuses_occupied_targets_and_replaced_sources() {
        let mut fixture = Fixture::new();
        let source = fixture.directory.path().join("source");
        let target = fixture.directory.path().join("target");
        fs::write(&source, [0, 1, 255, 13, 10]).unwrap();
        let identity = FileIdentity::try_from(&source.metadata().unwrap()).unwrap();
        fixture
            .run::<CopyFile, CopyFileOutcome>(CopyFile {
                source: source.clone(),
                target: target.clone(),
                expected: identity,
            })
            .0
            .unwrap();
        assert_eq!(fs::read(&target).unwrap(), [0, 1, 255, 13, 10]);
        assert!(
            fixture
                .run::<CopyFile, CopyFileOutcome>(CopyFile {
                    source: source.clone(),
                    target: target.clone(),
                    expected: identity
                })
                .0
                .is_err()
        );
        fs::rename(&source, fixture.directory.path().join("original")).unwrap();
        fs::write(&source, b"replacement").unwrap();
        let refused = fixture.directory.path().join("refused");
        assert!(
            fixture
                .run::<CopyFile, CopyFileOutcome>(CopyFile {
                    source,
                    target: refused.clone(),
                    expected: identity
                })
                .0
                .is_err()
        );
        assert!(!refused.exists());
        assert_eq!(fs::read(target).unwrap(), [0, 1, 255, 13, 10]);
    }

    #[test]
    fn exclusive_move_preserves_foreign_targets_and_rejects_replaced_sources() {
        let mut fixture = Fixture::new();
        let source = fixture.directory.path().join("source");
        let target = fixture.directory.path().join("target");
        fs::write(&source, b"original").unwrap();
        fs::write(&target, b"foreign").unwrap();
        let identity = FileIdentity::try_from(&source.metadata().unwrap()).unwrap();
        let receipt = PathReceipt::default();
        assert!(
            fixture
                .run::<MovePath, MovePathOutcome>(MovePath {
                    source: source.clone(),
                    target: target.clone(),
                    expected: identity,
                    receipt: receipt.clone()
                })
                .0
                .is_err()
        );
        assert!(!PathReceiptStatus::from(&receipt).changed);
        assert_eq!(fs::read(&target).unwrap(), b"foreign");
        fs::remove_file(&target).unwrap();
        fs::rename(&source, fixture.directory.path().join("held")).unwrap();
        fs::write(&source, b"replacement").unwrap();
        assert!(
            fixture
                .run::<MovePath, MovePathOutcome>(MovePath {
                    source: source.clone(),
                    target: target.clone(),
                    expected: identity,
                    receipt
                })
                .0
                .is_err()
        );
        assert_eq!(fs::read(source).unwrap(), b"replacement");
        assert!(!target.exists());
    }
}
