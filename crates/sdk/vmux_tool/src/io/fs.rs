use std::ffi::OsString;
use std::fs::{File, FileType};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, OperationPolicy, OperationState};
use vmux_job::{CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskSpawned};
use vmux_path::{DirectoryEntries as FsDirectoryEntries, DirectoryTreeCreated};

use super::{CleanupIoData, CleanupIoFilter, PendingIoData, PendingIoFilter};
use crate::storage::IoFs;

pub(super) struct FsIoPlugin;

impl Plugin for FsIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<ReadFileOutcome>::default(),
            WorkerTaskPlugin::<ReadDirectoryOutcome>::default(),
            WorkerTaskPlugin::<WriteFileOutcome>::default(),
            WorkerTaskPlugin::<InspectLinkOutcome>::default(),
            WorkerTaskPlugin::<FindExecutableOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_read_file,
                submit_read_directory,
                submit_write_file,
                submit_inspect_link,
                submit_find_executable,
            )
                .in_set(JobSet::Submit),
        )
        .add_systems(
            PostUpdate,
            (
                cleanup_request::<ReadFile>,
                cleanup_request::<ReadDirectory>,
                cleanup_request::<WriteFile>,
                cleanup_request::<InspectLink>,
                cleanup_request::<FindExecutable>,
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
pub struct ReadFile {
    pub path: PathBuf,
    pub limit: usize,
}

#[derive(Component)]
pub struct ReadFileOutcome(pub Result<FileBytes, String>);

fn submit_read_file(
    pending: Query<PendingIoData<ReadFile>, PendingIoFilter<ReadFileOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<ReadFile>();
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
                    if cancel.is_canceled() {
                        return Err("file read canceled".into());
                    }
                    let mut file = match File::try_from(IoFs {
                        path: job.path.clone(),
                        nofollow: false,
                    }) {
                        Ok(file) => file,
                        Err(error) if error.kind() == ErrorKind::NotFound => {
                            return Ok(FileBytes(None));
                        }
                        Err(error) => return Err(error.to_string()),
                    };
                    let metadata = file.metadata().map_err(|error| error.to_string())?;
                    if !metadata.is_file() {
                        return Err(format!(
                            "file is not a regular file: {}",
                            job.path.display()
                        ));
                    }
                    let limit = job.limit.min(64 * 1024 * 1024);
                    if metadata.len() > limit as u64 {
                        return Err(format!(
                            "file exceeds {limit} bytes: {}",
                            job.path.display()
                        ));
                    }
                    let mut bytes = Vec::new();
                    let mut buffer = [0; 65536];
                    loop {
                        if cancel.is_canceled() {
                            return Err("file read canceled".into());
                        }
                        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
                        if read == 0 {
                            break;
                        }
                        if bytes.len().saturating_add(read) > limit {
                            return Err(format!(
                                "file exceeds {limit} bytes: {}",
                                job.path.display()
                            ));
                        }
                        bytes.extend_from_slice(&buffer[..read]);
                    }
                    Ok(FileBytes(Some(bytes)))
                })();
                ReadFileOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<ReadFile>()
                .try_insert(OperationState::Running);
        }
    }
}

pub struct FileBytes(pub Option<Vec<u8>>);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct ReadDirectory {
    pub path: PathBuf,
    pub limit: usize,
}

#[derive(Component)]
pub struct ReadDirectoryOutcome(pub Result<DirectoryEntries, String>);

fn submit_read_directory(
    pending: Query<PendingIoData<ReadDirectory>, PendingIoFilter<ReadDirectoryOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<ReadDirectory>();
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
                    let directory = match FsDirectoryEntries::try_from(job.path.as_path()) {
                        Ok(directory) => directory.0,
                        Err(error) if error.kind() == ErrorKind::NotFound => {
                            return Ok(DirectoryEntries {
                                exists: false,
                                is_directory: false,
                                entries: Vec::new(),
                            });
                        }
                        Err(error) if error.kind() == ErrorKind::NotADirectory => {
                            return Ok(DirectoryEntries {
                                exists: true,
                                is_directory: false,
                                entries: Vec::new(),
                            });
                        }
                        Err(error) => return Err(error.to_string()),
                    };
                    let limit = job.limit.clamp(1, 100_000);
                    let mut entries = Vec::new();
                    for entry in directory {
                        if cancel.is_canceled() {
                            return Err("directory read canceled".into());
                        }
                        if entries.len() == limit {
                            return Err(format!(
                                "directory exceeds {limit} entries: {}",
                                job.path.display()
                            ));
                        }
                        let entry = entry.map_err(|error| error.to_string())?;
                        entries.push(DirectoryEntry {
                            path: entry.path(),
                            name: entry.file_name(),
                            file_type: DirectoryEntryType::from(
                                entry.file_type().map_err(|error| error.to_string())?,
                            ),
                        });
                    }
                    Ok(DirectoryEntries {
                        exists: true,
                        is_directory: true,
                        entries,
                    })
                })();
                ReadDirectoryOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<ReadDirectory>()
                .try_insert(OperationState::Running);
        }
    }
}

pub struct DirectoryEntries {
    pub exists: bool,
    pub is_directory: bool,
    pub entries: Vec<DirectoryEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DirectoryEntryType {
    pub is_dir: bool,
    pub is_file: bool,
    pub is_symlink: bool,
}

impl From<FileType> for DirectoryEntryType {
    fn from(value: FileType) -> Self {
        Self {
            is_dir: value.is_dir(),
            is_file: value.is_file(),
            is_symlink: value.is_symlink(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DirectoryEntry {
    pub path: PathBuf,
    pub name: OsString,
    pub file_type: DirectoryEntryType,
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct WriteFile {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

#[derive(Component)]
pub struct WriteFileOutcome(pub Result<(), String>);

fn submit_write_file(
    pending: Query<PendingIoData<WriteFile>, PendingIoFilter<WriteFileOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<WriteFile>();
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
                let result = if cancel.is_canceled() {
                    Err("file write canceled".into())
                } else if job.bytes.len() > 64 * 1024 * 1024 {
                    Err("file write exceeds 67108864 bytes".into())
                } else if let Some(parent) = job.path.parent()
                    && let Err(error) = DirectoryTreeCreated::try_from(parent)
                {
                    Err(error.to_string())
                } else {
                    vmux_path::AtomicFile::write(&job.path, &job.bytes)
                        .map_err(|error| error.to_string())
                };
                WriteFileOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<WriteFile>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct InspectLink {
    pub source: PathBuf,
    pub target: PathBuf,
}

#[derive(Component)]
pub struct InspectLinkOutcome(pub Result<LinkFacts, String>);

fn submit_inspect_link(
    pending: Query<PendingIoData<InspectLink>, PendingIoFilter<InspectLinkOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<InspectLink>();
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
                    if cancel.is_canceled() {
                        return Err("link inspection canceled".into());
                    }
                    let source = vmux_path::PathIdentity::resolve(&job.source)
                        .as_path()
                        .to_path_buf();
                    let metadata = match job.target.symlink_metadata() {
                        Ok(metadata) => Some(metadata),
                        Err(error) if error.kind() == ErrorKind::NotFound => None,
                        Err(error) => return Err(error.to_string()),
                    };
                    let target_type = metadata.as_ref().map(|metadata| metadata.file_type());
                    let target = if target_type.is_some_and(|kind| kind.is_symlink()) {
                        match PathBuf::try_from(&IoFs {
                            path: job.target.clone(),
                            nofollow: false,
                        }) {
                            Ok(path) => {
                                let path = if path.is_absolute() {
                                    path
                                } else {
                                    job.target.parent().unwrap_or(Path::new("/")).join(path)
                                };
                                Some(
                                    vmux_path::PathIdentity::resolve(&path)
                                        .as_path()
                                        .to_path_buf(),
                                )
                            }
                            Err(_) => None,
                        }
                    } else {
                        None
                    };
                    Ok(LinkFacts {
                        source,
                        target_type,
                        target,
                    })
                })();
                InspectLinkOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<InspectLink>()
                .try_insert(OperationState::Running);
        }
    }
}

pub struct LinkFacts {
    pub source: PathBuf,
    pub target_type: Option<FileType>,
    pub target: Option<PathBuf>,
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct FindExecutable {
    pub command: String,
    pub explicit: Option<PathBuf>,
}

#[derive(Component)]
pub struct FindExecutableOutcome(pub Result<ExecutableFacts, String>);

fn submit_find_executable(
    pending: Query<PendingIoData<FindExecutable>, PendingIoFilter<FindExecutableOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<FindExecutable>();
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
                let result = if cancel.is_canceled() {
                    Err("executable lookup canceled".into())
                } else {
                    let path = vmux_path::Executable::find(&job.command)
                        .map(vmux_path::Executable::into_path);
                    let explicit = job
                        .explicit
                        .as_ref()
                        .and_then(|path| path.symlink_metadata().ok())
                        .map(|metadata| metadata.file_type());
                    Ok(ExecutableFacts { path, explicit })
                };
                FindExecutableOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<FindExecutable>()
                .try_insert(OperationState::Running);
        }
    }
}

pub struct ExecutableFacts {
    pub path: Option<PathBuf>,
    pub explicit: Option<FileType>,
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::fs::{self, OpenOptions};
    use std::os::unix::fs::{OpenOptionsExt, symlink};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    fn run_read_file(input: ReadFile) -> Result<FileBytes, String> {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            FsIoPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn((
                vmux_ecs::OperationBundle::try_new("test.read.file")
                    .unwrap()
                    .running(),
                vmux_ecs::OperationRetained,
                input,
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if let Some(outcome) = app.world_mut().entity_mut(entity).take::<ReadFileOutcome>() {
                return outcome.0;
            }
            assert!(Instant::now() < deadline, "file read did not finish");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn regular_file_observation_preserves_bytes_links_absence_and_bounds() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        let bytes = b"{\"key\":\"value\"}\n\0";
        fs::write(&path, bytes).unwrap();
        let link = directory.path().join("linked.json");
        symlink(&path, &link).unwrap();
        for source in [path.clone(), link] {
            let result = run_read_file(ReadFile {
                path: source,
                limit: bytes.len(),
            })
            .unwrap();
            assert_eq!(result.0.as_deref(), Some(bytes.as_slice()));
        }
        let result = run_read_file(ReadFile {
            path: directory.path().join("absent.json"),
            limit: 1024,
        })
        .unwrap();
        assert!(result.0.is_none());
        assert!(
            run_read_file(ReadFile {
                path,
                limit: bytes.len() - 1
            })
            .is_err()
        );
        assert!(
            run_read_file(ReadFile {
                path: directory.path().into(),
                limit: 1024
            })
            .is_err()
        );
    }

    #[test]
    fn file_reads_refuse_a_fifo_without_waiting_for_a_writer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (started, starting) = mpsc::sync_channel(1);
        let (completed, completion) = mpsc::sync_channel(1);
        let input = ReadFile {
            path: path.clone(),
            limit: 1024,
        };
        let reader = thread::spawn(move || {
            started.send(()).unwrap();
            completed.send(run_read_file(input)).unwrap();
        });
        starting.recv_timeout(Duration::from_secs(2)).unwrap();
        let early = completion.recv_timeout(Duration::from_secs(1));
        let returned = early.is_ok();
        let result = match early {
            Ok(result) => result,
            Err(_) => {
                let deadline = Instant::now() + Duration::from_secs(2);
                loop {
                    match OpenOptions::new()
                        .write(true)
                        .custom_flags(libc::O_NONBLOCK)
                        .open(&path)
                    {
                        Ok(writer) => {
                            drop(writer);
                            break;
                        }
                        Err(error)
                            if error.raw_os_error() == Some(libc::ENXIO)
                                && Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("FIFO reader cleanup failed: {error}"),
                    }
                }
                completion.recv_timeout(Duration::from_secs(2)).unwrap()
            }
        };
        reader.join().unwrap();
        assert!(returned, "file observation must not wait for FIFO peers");
        assert!(result.is_err(), "a FIFO is not a configuration file");
    }
}
