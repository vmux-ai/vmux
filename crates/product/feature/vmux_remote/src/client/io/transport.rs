use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::task::Poll;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use serde::Serialize;
use tokio::task::JoinHandle;
use vmux_ecs::{JobWake, OperationRetained, OperationState, TokioRuntime};
use vmux_path::{AtomicFile, BoundedFile, FileCodecError, FileLock};

use super::quic::QuicSession;
use super::rpc::ApiError;
use super::{ConnectionHandle, StreamHandle};
use crate::client::credentials::Credentials;
use crate::client::{CollectSet, SubmitSet};

const MAX_CREDENTIALS_BYTES: u64 = 64 * 1024;

pub(super) struct IoTransportPlugin;

impl BevyPlugin for IoTransportPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                collect_load_credentials,
                collect_persist_credentials,
                collect_remove_credentials,
                collect_open_connection,
                collect_close_connection,
                collect_reset_connection,
            )
                .in_set(CollectSet),
        )
        .add_systems(
            PreUpdate,
            (
                submit_load_credentials,
                submit_persist_credentials,
                submit_remove_credentials,
                submit_open_connection,
                submit_close_connection,
                submit_reset_connection,
            )
                .in_set(SubmitSet),
        );
    }
}

struct CredentialsLock(File);

impl CredentialsLock {
    fn acquire(path: &Path) -> Result<Self, String> {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("pairing");
        let file = FileLock::open_regular(parent.join(format!(".{name}.lock")))
            .map_err(|error| error.to_string())?;
        FileLock::lock_exclusive(&file).map_err(|error| error.to_string())?;
        Ok(Self(file))
    }

    fn write_ron<T: Serialize>(&self, path: &Path, value: &T) -> Result<(), String> {
        let _ = &self.0;
        AtomicFile::write_encoded_private(path, value, |value| {
            ron::ser::to_string_pretty(
                value,
                ron::ser::PrettyConfig::new()
                    .struct_names(false)
                    .separate_tuple_members(true),
            )
            .map(|body| format!("{body}\n"))
        })
        .map_err(|error| error.to_string())
    }
}

#[derive(Component)]
pub(crate) struct LoadCredentialsJob {
    pub(crate) path: Option<PathBuf>,
}

#[derive(Component)]
pub(crate) struct LoadCredentialsReceipt(pub(crate) Result<Option<Credentials>, String>);

#[derive(Component)]
struct LoadCredentialsTask(JoinHandle<Result<Option<Credentials>, String>>);

#[derive(Component)]
pub(crate) struct PersistCredentialsJob {
    pub(crate) path: Option<PathBuf>,
    pub(crate) credentials: Credentials,
}

#[derive(Component)]
pub(crate) struct PersistCredentialsReceipt(pub(crate) Result<(), String>);

#[derive(Component)]
struct PersistCredentialsTask(JoinHandle<Result<(), String>>);

#[derive(Component)]
pub(crate) struct RemoveCredentialsJob {
    pub(crate) path: Option<PathBuf>,
}

#[derive(Component)]
pub(crate) struct RemoveCredentialsReceipt(pub(crate) Result<(), String>);

#[derive(Component)]
struct RemoveCredentialsTask(JoinHandle<Result<(), String>>);

#[derive(Component)]
pub(crate) struct OpenConnectionJob {
    pub(crate) credentials: Credentials,
}

#[derive(Component)]
pub(crate) struct OpenConnectionReceipt(pub(crate) Result<ConnectionHandle, ApiError>);

#[derive(Component)]
struct OpenConnectionTask(JoinHandle<Result<ConnectionHandle, ApiError>>);

#[derive(Component)]
pub(crate) struct CloseConnectionJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct CloseConnectionReceipt;

#[derive(Component)]
struct CloseConnectionTask(JoinHandle<()>);

#[derive(Component)]
pub(crate) struct ResetConnectionJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct ResetConnectionReceipt;

#[derive(Component)]
struct ResetConnectionTask(JoinHandle<()>);

fn submit_load_credentials(
    jobs: Query<(Entity, &LoadCredentialsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let path = job.path.clone();
        let task = StreamHandle::spawn_blocking_io(&runtime, wake.as_deref(), move || {
            let Some(path) = path.as_deref() else {
                return Ok(None);
            };
            if let Some(parsed) =
                BoundedFile::read_optional_decoded_str(path, MAX_CREDENTIALS_BYTES, |raw| {
                    ron::from_str::<Credentials>(raw)
                })
                .map_err(|error| error.to_string())?
            {
                return Ok(Some(parsed));
            }
            if path.extension().and_then(|ext| ext.to_str()) != Some("ron") {
                return Ok(None);
            }
            let lock = CredentialsLock::acquire(path)?;
            if let Some(parsed) =
                BoundedFile::read_optional_decoded_str(path, MAX_CREDENTIALS_BYTES, |raw| {
                    ron::from_str::<Credentials>(raw)
                })
                .map_err(|error| error.to_string())?
            {
                return Ok(Some(parsed));
            }
            let legacy = path.with_extension("json");
            let parsed = match BoundedFile::read_optional_decoded_str(
                &legacy,
                MAX_CREDENTIALS_BYTES,
                |raw| serde_json::from_str::<Credentials>(raw),
            ) {
                Ok(Some(parsed)) => parsed,
                Ok(None) => return Ok(None),
                Err(FileCodecError::Io(error)) => return Err(error.to_string()),
                Err(FileCodecError::Decode(error) | FileCodecError::Encode(error)) => {
                    tracing::warn!(
                        "failed to migrate legacy pairing file {}: {error}; leaving untouched",
                        legacy.display()
                    );
                    return Ok(None);
                }
            };
            if lock.write_ron(path, &parsed).is_ok() {
                let mut backup = legacy.as_os_str().to_os_string();
                backup.push(".migrated");
                let _ = std::fs::rename(&legacy, Path::new(&backup));
            }
            Ok(Some(parsed))
        });
        commands
            .entity(entity)
            .remove::<LoadCredentialsJob>()
            .insert(LoadCredentialsTask(task));
    }
}

fn collect_load_credentials(
    mut tasks: Query<(Entity, &mut LoadCredentialsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<LoadCredentialsTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<LoadCredentialsTask>()
            .insert(LoadCredentialsReceipt(result));
    }
}

fn submit_persist_credentials(
    jobs: Query<(Entity, &PersistCredentialsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let path = job.path.clone();
        let credentials = job.credentials.clone();
        let task = StreamHandle::spawn_blocking_io(&runtime, wake.as_deref(), move || {
            let path = path
                .as_deref()
                .ok_or_else(|| "credentials path unavailable".to_string())?;
            let lock = CredentialsLock::acquire(path)?;
            lock.write_ron(path, &credentials)
        });
        commands
            .entity(entity)
            .remove::<PersistCredentialsJob>()
            .insert(PersistCredentialsTask(task));
    }
}

fn collect_persist_credentials(
    mut tasks: Query<(Entity, &mut PersistCredentialsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<PersistCredentialsTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<PersistCredentialsTask>()
            .insert(PersistCredentialsReceipt(result));
    }
}

fn submit_remove_credentials(
    jobs: Query<(Entity, &RemoveCredentialsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let path = job.path.clone();
        let task = StreamHandle::spawn_blocking_io(&runtime, wake.as_deref(), move || {
            let Some(path) = path.as_deref() else {
                return Ok(());
            };
            let _lock = CredentialsLock::acquire(path)?;
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        });
        commands
            .entity(entity)
            .remove::<RemoveCredentialsJob>()
            .insert(RemoveCredentialsTask(task));
    }
}

fn collect_remove_credentials(
    mut tasks: Query<(Entity, &mut RemoveCredentialsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<RemoveCredentialsTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<RemoveCredentialsTask>()
            .insert(RemoveCredentialsReceipt(result));
    }
}

fn submit_open_connection(
    jobs: Query<(Entity, &OpenConnectionJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let credentials = job.credentials.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let session = QuicSession::new(credentials)?;
            Ok(ConnectionHandle::live(session))
        });
        commands
            .entity(entity)
            .remove::<OpenConnectionJob>()
            .insert(OpenConnectionTask(task));
    }
}

fn collect_open_connection(
    mut tasks: Query<(Entity, &mut OpenConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<OpenConnectionTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<OpenConnectionTask>()
            .insert(OpenConnectionReceipt(result));
    }
}

fn submit_close_connection(
    jobs: Query<(Entity, &CloseConnectionJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        handle.seal();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            if let Some(session) = handle.session {
                session.close_and_drain().await;
            }
        });
        commands
            .entity(entity)
            .remove::<CloseConnectionJob>()
            .insert(CloseConnectionTask(task));
    }
}

fn collect_close_connection(
    mut tasks: Query<(Entity, &mut CloseConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(())) => {}
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<CloseConnectionTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        }
        commands
            .entity(entity)
            .remove::<CloseConnectionTask>()
            .insert(CloseConnectionReceipt);
    }
}

fn submit_reset_connection(
    jobs: Query<(Entity, &ResetConnectionJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            if let Some(session) = handle.session {
                session.reset().await;
            }
        });
        commands
            .entity(entity)
            .remove::<ResetConnectionJob>()
            .insert(ResetConnectionTask(task));
    }
}

fn collect_reset_connection(
    mut tasks: Query<(Entity, &mut ResetConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(())) => {}
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ResetConnectionTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        }
        commands
            .entity(entity)
            .remove::<ResetConnectionTask>()
            .insert(ResetConnectionReceipt);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use vmux_ecs::TokioRuntimePlugin;
    use vmux_transport::{ClientCredential, DeviceId};

    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.configure_sets(PreUpdate, (CollectSet, SubmitSet).chain())
            .add_plugins((TokioRuntimePlugin::default(), IoTransportPlugin));
        app
    }

    fn wait_component<T: Component>(app: &mut App, entity: Entity) -> &T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if app.world().get::<T>(entity).is_some() {
                return app.world().get::<T>(entity).unwrap();
            }
            assert!(Instant::now() < deadline, "credentials job timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn credential_write_and_remove_failures_are_observable() {
        let dir = tempfile::tempdir().unwrap();
        let directory_target = dir.path().join("as-dir");
        std::fs::create_dir_all(&directory_target).unwrap();
        let credentials = Credentials {
            base_url: "https://mac.example.ts.net".to_string(),
            relay_token: "relay".to_string(),
            credential: Some(ClientCredential::Device("device-tok".to_string())),
            client_id: DeviceId::new("phone-1"),
            fingerprint: "abcd".to_string(),
            device: "mac-1".to_string(),
        };

        let mut app = test_app();
        let save_entity = app
            .world_mut()
            .spawn(PersistCredentialsJob {
                path: Some(directory_target.clone()),
                credentials,
            })
            .id();
        assert!(
            wait_component::<PersistCredentialsReceipt>(&mut app, save_entity)
                .0
                .is_err()
        );

        let remove_entity = app
            .world_mut()
            .spawn(RemoveCredentialsJob {
                path: Some(directory_target),
            })
            .id();
        assert!(
            wait_component::<RemoveCredentialsReceipt>(&mut app, remove_entity)
                .0
                .is_err()
        );
    }

    #[test]
    fn legacy_pairing_json_migrates_to_ron_with_backup() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("pairing.json");
        let canonical = dir.path().join("pairing.ron");
        let original = Credentials {
            base_url: "https://mac.example.ts.net".to_string(),
            relay_token: "relay-tok".to_string(),
            credential: Some(ClientCredential::Device("device-tok".to_string())),
            client_id: DeviceId::new("phone-1"),
            fingerprint: "abcd".to_string(),
            device: "mac-1".to_string(),
        };
        std::fs::write(&legacy, serde_json::to_string(&original).unwrap()).unwrap();

        let mut app = test_app();
        let load_entity = app
            .world_mut()
            .spawn(LoadCredentialsJob {
                path: Some(canonical.clone()),
            })
            .id();
        let loaded = wait_component::<LoadCredentialsReceipt>(&mut app, load_entity)
            .0
            .clone()
            .unwrap()
            .unwrap();
        assert_eq!(loaded, original);
        assert!(canonical.is_file());
        assert!(!legacy.exists());
        assert!(dir.path().join("pairing.json.migrated").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn load_rejects_symlinks_fifos_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app();

        let missing = app
            .world_mut()
            .spawn(LoadCredentialsJob {
                path: Some(dir.path().join("missing")),
            })
            .id();
        assert_eq!(
            wait_component::<LoadCredentialsReceipt>(&mut app, missing).0,
            Ok(None)
        );

        let big = dir.path().join("big.json");
        std::fs::write(&big, "x".repeat(64 * 1024 + 16)).unwrap();
        let big_entity = app
            .world_mut()
            .spawn(LoadCredentialsJob { path: Some(big) })
            .id();
        assert!(
            wait_component::<LoadCredentialsReceipt>(&mut app, big_entity)
                .0
                .is_err()
        );

        let secret = dir.path().join("secret.json");
        std::fs::write(&secret, "{}").unwrap();
        let link = dir.path().join("link.json");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        let link_entity = app
            .world_mut()
            .spawn(LoadCredentialsJob { path: Some(link) })
            .id();
        assert!(
            wait_component::<LoadCredentialsReceipt>(&mut app, link_entity)
                .0
                .is_err()
        );

        let fifo = dir.path().join("pipe.json");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let fifo_entity = app
            .world_mut()
            .spawn(LoadCredentialsJob { path: Some(fifo) })
            .id();
        assert!(
            wait_component::<LoadCredentialsReceipt>(&mut app, fifo_entity)
                .0
                .is_err()
        );
    }
}
