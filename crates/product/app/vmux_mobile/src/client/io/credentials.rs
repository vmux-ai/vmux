use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate, Update};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::message::{MessageWriter, PopulatedMessageReader};
use bevy_ecs::name::Name;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, If, Populated, Query, Res, Single};
use serde::{Deserialize, Serialize};
use vmux_ecs::{AsyncRuntime, JobWake, OperationRetained, OperationState};
use vmux_path::{BoundedRegular, EntryRenamed, FileCodecError, FileRemoved};
use vmux_store::{
    DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentReloadRequest,
    DocumentSaved, DocumentStoreConfig, DocumentStoreSet, DocumentWriteMode,
};

use super::PendingIoTask;
use crate::client::credentials::Credentials;
use crate::client::{CollectSet, SubmitSet};

const MAX_CREDENTIALS_BYTES: u64 = 64 * 1024;

#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
struct CredentialsDocument(Credentials);

#[derive(Component, Default)]
struct ActiveCredentialsIo {
    load: Option<PendingLoad>,
    save: Option<PendingSave>,
}

struct PendingLoad {
    entity: Entity,
    path: PathBuf,
}

struct PendingSave {
    entity: Entity,
    path: PathBuf,
    legacy_backup: Option<(PathBuf, Credentials)>,
}

#[derive(Component)]
struct LegacyReadTask {
    canonical: PathBuf,
    legacy: PathBuf,
    task: PendingIoTask<LoadCredentialsJob, Result<Option<Credentials>, String>>,
}

#[derive(Component)]
struct LegacyBackupTask {
    credentials: Credentials,
    task: PendingIoTask<PersistCredentialsJob, ()>,
}

pub(super) struct CredentialsIoPlugin;

impl BevyPlugin for CredentialsIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DocumentPlugin::<CredentialsDocument>::new(
            DocumentStoreConfig {
                format: DocumentFormat::Ron,
                pretty: true,
                trailing_newline: true,
                max_bytes: MAX_CREDENTIALS_BYTES,
                write_mode: DocumentWriteMode::Private,
                recover_corrupt: false,
                auto_load: false,
                auto_save_on_change: false,
                ..Default::default()
            },
        ))
        .add_systems(PreUpdate, collect_remove.in_set(CollectSet))
        .add_systems(PreUpdate, submit_remove.in_set(SubmitSet))
        .add_systems(
            Update,
            (collect_loads, collect_saves, collect_legacy, submit_store)
                .chain()
                .after(DocumentStoreSet::Collect)
                .before(DocumentStoreSet::Sync),
        );
        let world = app.world_mut();
        if world
            .query::<&ActiveCredentialsIo>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Active credentials IO"),
                ActiveCredentialsIo::default(),
            ));
        }
    }
}

#[derive(Component)]
pub(crate) struct LoadCredentialsJob {
    pub(crate) path: Option<PathBuf>,
}

#[derive(Component)]
pub(crate) struct LoadCredentialsReceipt(pub(crate) Result<Option<Credentials>, String>);

#[derive(Component)]
pub(crate) struct PersistCredentialsJob {
    pub(crate) path: Option<PathBuf>,
    pub(crate) credentials: Credentials,
}

#[derive(Component)]
pub(crate) struct PersistCredentialsReceipt(pub(crate) Result<(), String>);

#[derive(Component)]
pub(crate) struct RemoveCredentialsJob {
    pub(crate) path: Option<PathBuf>,
}

#[derive(Component)]
pub(crate) struct RemoveCredentialsReceipt(pub(crate) Result<(), String>);

type RemoveCredentialsTask = PendingIoTask<RemoveCredentialsJob, Result<(), String>>;

fn submit_store(
    loads: Query<(Entity, &LoadCredentialsJob)>,
    persists: Query<(Entity, &PersistCredentialsJob)>,
    If(mut active): If<Single<&mut ActiveCredentialsIo>>,
    If(doc): If<
        Single<(
            &mut DocumentStoreConfig<CredentialsDocument>,
            &mut CredentialsDocument,
        )>,
    >,
    mut reload: MessageWriter<DocumentReloadRequest<CredentialsDocument>>,
    mut flush: MessageWriter<DocumentFlushRequest<CredentialsDocument>>,
    mut commands: Commands,
) {
    let (mut config, mut document) = doc.into_inner();
    for (entity, job) in &loads {
        if job.path.is_none() {
            commands
                .entity(entity)
                .remove::<LoadCredentialsJob>()
                .insert(LoadCredentialsReceipt(Ok(None)));
        }
    }
    for (entity, job) in &persists {
        if job.path.is_none() {
            commands
                .entity(entity)
                .remove::<PersistCredentialsJob>()
                .insert(PersistCredentialsReceipt(Err(
                    "credentials path unavailable".to_string(),
                )));
        }
    }
    if active.load.is_some() || active.save.is_some() {
        return;
    }
    if let Some((entity, path, credentials)) = persists.iter().find_map(|(entity, job)| {
        job.path
            .clone()
            .map(|path| (entity, path, &job.credentials))
    }) {
        config.path = Some(path.clone());
        document.0 = credentials.clone();
        flush.write(DocumentFlushRequest::default());
        active.save = Some(PendingSave {
            entity,
            path,
            legacy_backup: None,
        });
        commands.entity(entity).remove::<PersistCredentialsJob>();
        return;
    }
    if let Some((entity, path)) = loads
        .iter()
        .find_map(|(entity, job)| job.path.clone().map(|path| (entity, path)))
    {
        config.path = Some(path.clone());
        reload.write(DocumentReloadRequest::default());
        active.load = Some(PendingLoad { entity, path });
        commands.entity(entity).remove::<LoadCredentialsJob>();
    }
}

fn collect_loads(
    mut loaded: PopulatedMessageReader<DocumentLoaded<CredentialsDocument>>,
    If(document): If<Single<&CredentialsDocument>>,
    If(mut active): If<Single<&mut ActiveCredentialsIo>>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut woke = false;
    for event in loaded.read() {
        let Some(pending) = active.load.take_if(|pending| pending.path == event.path) else {
            continue;
        };
        match &event.result {
            Ok(()) if event.existed => {
                commands
                    .entity(pending.entity)
                    .try_insert(LoadCredentialsReceipt(Ok(Some(document.0.clone()))));
                woke = true;
            }
            Ok(()) => {
                if pending.path.extension().and_then(|ext| ext.to_str()) == Some("ron") {
                    let legacy = pending.path.with_extension("json");
                    let legacy_path = legacy.clone();
                    let task = PendingIoTask::<LoadCredentialsJob, _>::from((
                        wake.as_deref(),
                        &*runtime,
                        move || match Option::<String>::try_from(BoundedRegular(
                            legacy_path.as_ref(),
                            MAX_CREDENTIALS_BYTES,
                        ))
                        .map_err(FileCodecError::Io)
                        .and_then(|opt| {
                            opt.map(|text| {
                                let raw: &str = &text;
                                (serde_json::from_str::<Credentials>(raw))
                                    .map_err(FileCodecError::Decode)
                            })
                            .transpose()
                        }) {
                            Ok(parsed) => Ok(parsed),
                            Err(FileCodecError::Io(error)) => Err(error.to_string()),
                            Err(FileCodecError::Decode(error) | FileCodecError::Encode(error)) => {
                                tracing::warn!(
                                    "failed to migrate legacy pairing file {}: {error}; leaving untouched",
                                    legacy_path.display()
                                );
                                Ok(None)
                            }
                        },
                    ));
                    commands.entity(pending.entity).try_insert(LegacyReadTask {
                        canonical: pending.path,
                        legacy,
                        task,
                    });
                } else {
                    commands
                        .entity(pending.entity)
                        .try_insert(LoadCredentialsReceipt(Ok(None)));
                    woke = true;
                }
            }
            Err(error) => {
                commands
                    .entity(pending.entity)
                    .try_insert(LoadCredentialsReceipt(Err(error.to_string())));
                woke = true;
            }
        }
    }
    if woke && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn collect_saves(
    mut saved: PopulatedMessageReader<DocumentSaved<CredentialsDocument>>,
    If(mut active): If<Single<&mut ActiveCredentialsIo>>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut woke = false;
    for event in saved.read() {
        let Some(pending) = active.save.take_if(|pending| pending.path == event.path) else {
            continue;
        };
        if let Some((legacy, credentials)) = pending.legacy_backup {
            if event.result.is_ok() {
                let task = PendingIoTask::<PersistCredentialsJob, _>::from((
                    wake.as_deref(),
                    &*runtime,
                    move || {
                        let mut backup = legacy.as_os_str().to_os_string();
                        backup.push(".migrated");
                        let _ = EntryRenamed::try_from((legacy.as_path(), Path::new(&backup)));
                    },
                ));
                commands
                    .entity(pending.entity)
                    .try_insert(LegacyBackupTask { credentials, task });
            } else {
                commands
                    .entity(pending.entity)
                    .try_insert(LoadCredentialsReceipt(Ok(Some(credentials))));
                woke = true;
            }
        } else {
            let result = event.result.clone().map_err(|error| error.to_string());
            commands
                .entity(pending.entity)
                .try_insert(PersistCredentialsReceipt(result));
            woke = true;
        }
    }
    if woke && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn collect_legacy(
    mut reads: Query<(Entity, &mut LegacyReadTask)>,
    mut backups: Query<(Entity, &mut LegacyBackupTask)>,
    If(mut active): If<Single<&mut ActiveCredentialsIo>>,
    If(doc): If<
        Single<(
            &mut DocumentStoreConfig<CredentialsDocument>,
            &mut CredentialsDocument,
        )>,
    >,
    mut flush: MessageWriter<DocumentFlushRequest<CredentialsDocument>>,
    mut commands: Commands,
) {
    let (mut config, mut document) = doc.into_inner();
    for (entity, mut backup) in &mut backups {
        match backup.task.next() {
            Some(Some(())) => {
                let credentials = backup.credentials.clone();
                commands
                    .entity(entity)
                    .remove::<LegacyBackupTask>()
                    .insert(LoadCredentialsReceipt(Ok(Some(credentials))));
            }
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<LegacyBackupTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
            }
            None => {}
        }
    }
    for (entity, mut read) in &mut reads {
        if active.load.is_some() || active.save.is_some() {
            break;
        }
        let result = match read.task.next() {
            Some(Some(value)) => value,
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<LegacyReadTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        };
        let canonical = read.canonical.clone();
        let legacy = read.legacy.clone();
        commands.entity(entity).remove::<LegacyReadTask>();
        match result {
            Ok(Some(parsed)) => {
                config.path = Some(canonical.clone());
                document.0 = parsed.clone();
                flush.write(DocumentFlushRequest::default());
                active.save = Some(PendingSave {
                    entity,
                    path: canonical,
                    legacy_backup: Some((legacy, parsed)),
                });
            }
            Ok(None) => {
                commands
                    .entity(entity)
                    .insert(LoadCredentialsReceipt(Ok(None)));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(LoadCredentialsReceipt(Err(error)));
            }
        }
    }
}

fn submit_remove(
    jobs: Populated<(Entity, &RemoveCredentialsJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let path = job.path.clone();
        let task = RemoveCredentialsTask::from((wake.as_deref(), &*runtime, move || {
            let Some(path) = path.as_deref() else {
                return Ok(());
            };
            match FileRemoved::try_from(path) {
                Ok(_) => Ok(()),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        }));
        commands
            .entity(entity)
            .remove::<RemoveCredentialsJob>()
            .insert(task);
    }
}

fn collect_remove(
    mut tasks: Populated<(Entity, &mut RemoveCredentialsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match task.next() {
            Some(Some(value)) => value,
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<RemoveCredentialsTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<RemoveCredentialsTask>()
            .insert(RemoveCredentialsReceipt(result));
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs as unix_fs;
    use std::time::Duration;

    use vmux_ecs::AsyncRuntimePlugin;
    use vmux_test::{Driver, TempDir};
    use vmux_transport::{ClientCredential, DeviceId};

    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.configure_sets(PreUpdate, (CollectSet, SubmitSet).chain())
            .add_plugins((AsyncRuntimePlugin::default(), CredentialsIoPlugin));
        app
    }

    fn wait_component<T: Component>(app: &mut App, entity: Entity) -> &T {
        Driver(app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get::<T>(entity).is_some()
            })
            .expect("credentials job timed out");
        app.world().get::<T>(entity).unwrap()
    }

    #[test]
    fn credential_write_and_remove_failures_are_observable() {
        let dir = TempDir::new("vmux-remote-cred-fail").unwrap();
        let directory_target = dir.create_dir("as-dir").unwrap();
        let credentials = Credentials {
            base_url: "https://mac.example.ts.net".to_string(),
            relay_token: "relay".to_string(),
            credential: Some(ClientCredential::Device("device-tok".to_string())),
            client_id: DeviceId::from("phone-1"),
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
        let dir = TempDir::new("vmux-remote-cred-migrate").unwrap();
        let canonical = dir.join("pairing.ron");
        let original = Credentials {
            base_url: "https://mac.example.ts.net".to_string(),
            relay_token: "relay-tok".to_string(),
            credential: Some(ClientCredential::Device("device-tok".to_string())),
            client_id: DeviceId::from("phone-1"),
            fingerprint: "abcd".to_string(),
            device: "mac-1".to_string(),
        };
        let legacy = dir
            .write_file("pairing.json", serde_json::to_string(&original).unwrap())
            .unwrap();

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
        assert!(dir.join("pairing.json.migrated").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn load_rejects_symlinks_fifos_and_oversized_files() {
        let dir = TempDir::new("vmux-remote-cred-reject").unwrap();
        let mut app = test_app();

        let missing = app
            .world_mut()
            .spawn(LoadCredentialsJob {
                path: Some(dir.join("missing")),
            })
            .id();
        assert_eq!(
            wait_component::<LoadCredentialsReceipt>(&mut app, missing).0,
            Ok(None)
        );

        let big = dir
            .write_file("big.json", "x".repeat(64 * 1024 + 16))
            .unwrap();
        let big_entity = app
            .world_mut()
            .spawn(LoadCredentialsJob { path: Some(big) })
            .id();
        assert!(
            wait_component::<LoadCredentialsReceipt>(&mut app, big_entity)
                .0
                .is_err()
        );

        let secret = dir.write_file("secret.json", "{}").unwrap();
        let link = dir.join("link.json");
        unix_fs::symlink(&secret, &link).unwrap();
        let link_entity = app
            .world_mut()
            .spawn(LoadCredentialsJob { path: Some(link) })
            .id();
        assert!(
            wait_component::<LoadCredentialsReceipt>(&mut app, link_entity)
                .0
                .is_err()
        );

        let fifo = dir.join("pipe.json");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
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
