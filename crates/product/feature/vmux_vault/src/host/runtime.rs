use std::sync::mpsc;
use std::task::Waker;
use std::time::Duration;

use crate::storage::VaultStorage;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_ecs::watch::{FileWatch, FileWatchEvent, FileWatchPlugin};
use vmux_ecs::{Generation, JobWake, SequenceCounter, TaskPoll};
use vmux_path::PathIdentity;

use super::process::ActiveVaultOperation;
use crate::state::{VaultOperationKind, VaultRepository, VaultSnapshot, VaultSyncRequest};

use super::{
    PendingVaultOperation, ReadyVaultOperation, RuntimePlugin, RuntimeSet, VaultAutoSync,
    VaultOperationContext, VaultOperationRequest, VaultOperationTag, VaultOperationTask,
    VaultRecoveryState, VaultRegistry, VaultScanTask,
};

impl Plugin for RuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FileWatchPlugin)
            .add_systems(Startup, (start_watch, spawn).chain())
            .add_systems(
                Update,
                (
                    drain_watch,
                    start_scan,
                    launch_scan.run_if(any_with_component::<VaultScanRequest>),
                    drain_scan.run_if(any_with_component::<VaultScanTask>),
                    queue_auto_sync,
                )
                    .chain()
                    .in_set(RuntimeSet),
            );
    }
}

fn start_watch(world: &mut World) {
    if world.contains_non_send::<VaultWatch>() {
        return;
    }
    let wake = (world.get_resource::<JobWake>()).map(|wake: &JobWake| wake.0.clone());
    world.insert_non_send(VaultWatch::new(wake));
}

struct VaultWatch {
    debounce_tx: mpsc::Sender<()>,
    ready_rx: mpsc::Receiver<()>,
    remote_rx: mpsc::Receiver<()>,
}

impl VaultWatch {
    const AUTO_SYNC_DELAY: Duration = Duration::from_secs(2);
    const REMOTE_SYNC_INTERVAL: Duration = Duration::from_secs(30);

    fn new(watch_wake: Option<Waker>) -> Self {
        let debounce_wake = watch_wake.clone();
        let remote_wake = watch_wake;
        let (debounce_tx, debounce_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (remote_tx, remote_rx) = mpsc::channel();
        if let Err(error) = std::thread::Builder::new()
            .name("vmux-vault-auto-sync".to_string())
            .spawn(move || {
                loop {
                    if debounce_rx.recv().is_err() {
                        return;
                    }
                    loop {
                        match debounce_rx.recv_timeout(Self::AUTO_SYNC_DELAY) {
                            Ok(()) => {}
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                if ready_tx.send(()).is_ok()
                                    && let Some(wake) = &debounce_wake
                                {
                                    wake.wake_by_ref();
                                }
                                break;
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            })
        {
            tracing::warn!("Vault auto-sync worker init failed: {error}");
        }
        if let Err(error) = std::thread::Builder::new()
            .name("vmux-vault-remote-sync".to_string())
            .spawn(move || {
                loop {
                    std::thread::sleep(Self::REMOTE_SYNC_INTERVAL);
                    if remote_tx.send(()).is_err() {
                        return;
                    }
                    if let Some(wake) = &remote_wake {
                        wake.wake_by_ref();
                    }
                }
            })
        {
            tracing::warn!("Vault remote-sync worker init failed: {error}");
        }
        Self {
            debounce_tx,
            ready_rx,
            remote_rx,
        }
    }

    fn requests_sync(storage: &VaultStorage, event: &FileWatchEvent) -> bool {
        if event.error.is_some() {
            return false;
        }
        let resolved_root = std::path::PathBuf::from(PathIdentity::resolve(storage.root()));
        if event.need_rescan {
            return event.paths.is_empty()
                || event.paths.iter().any(|path| {
                    resolved_root.starts_with(path)
                        || path.starts_with(&resolved_root)
                        || storage.manages(path)
                });
        }
        event.paths.iter().any(|path| {
            storage.manages(path)
                || path
                    .strip_prefix(&resolved_root)
                    .ok()
                    .is_some_and(|relative| storage.manages(&storage.root().join(relative)))
        })
    }
}

fn spawn(mut commands: Commands) {
    let storage = VaultStorage::current();
    let _ = std::fs::create_dir_all(storage.root());
    commands.spawn((
        vmux_ecs::Cwd(storage.root().to_path_buf()),
        FileWatch::recursive(storage.root().to_path_buf()),
        super::key::RepositoryDirectory(storage.repository().to_path_buf()),
        super::key::AcceptedStorage(storage),
        super::key::KeyNamespace(crate::storage::keys::NativeKeyAccess::current()),
        Generation::<super::key::VaultNamespace>::default(),
        super::key::KeyAdmission::default(),
        Name::new("Vault"),
        VaultRegistry::default(),
        SequenceCounter::<VaultOperationTag>::default(),
        VaultAutoSync::default(),
        VaultRecoveryState::default(),
    ));
}

type BusyVaultWork<'w, 's> = Query<
    'w,
    's,
    (),
    Or<(
        With<VaultScanTask>,
        With<VaultScanRequest>,
        With<VaultOperationTask>,
        With<ActiveVaultOperation>,
        With<ReadyVaultOperation>,
        With<PendingVaultOperation>,
    )>,
>;

fn start_scan(
    mut registries: Query<
        (
            Entity,
            &mut VaultRegistry,
            &Generation<super::key::VaultNamespace>,
            &super::key::AcceptedStorage,
        ),
        With<super::key::KeyNamespace>,
    >,
    mut ports: super::key::KeyPortAllocator,
    busy: BusyVaultWork,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((namespace, mut state, namespace_generation, storage)) = registries.single_mut() else {
        return;
    };
    if !state.dirty || !busy.is_empty() {
        return;
    }
    let entity = commands
        .spawn((
            vmux_ecs::Operation::bundle("vault.scan").unwrap().running(),
            vmux_ecs::OperationRetained,
            vmux_ecs::OperationTarget::new(namespace),
            vmux_ecs::OperationTargetRevision(namespace_generation.value),
        ))
        .id();
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    let Some((keys, ingress)) = ports.open(namespace, namespace_generation.value, entity, wake)
    else {
        return;
    };
    commands.entity(entity).insert((
        keys,
        ingress,
        super::key::AcceptedStorage(storage.0.clone()),
        super::key::KeyCanceled(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            false,
        ))),
        super::key::KeyPermissions {
            load: false,
            observe: true,
            create: false,
            store: false,
        },
        VaultScanRequest {
            generation: state.generation,
            load_repositories: state.load_repositories,
            previous: state.snapshot.clone(),
        },
    ));
    commands
        .entity(namespace)
        .remove::<super::VaultStatusProjection>();
    state.dirty = false;
    state.loaded = false;
    state.load_repositories = false;
}

#[derive(Component)]
struct VaultScanRequest {
    generation: u64,
    load_repositories: bool,
    previous: VaultSnapshot,
}

fn launch_scan(
    requests: Query<
        (
            Entity,
            &VaultScanRequest,
            &super::key::KeyPort,
            &super::key::AcceptedStorage,
        ),
        Added<VaultScanRequest>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, keys, storage) in &requests {
        let keys = keys.clone();
        let storage = storage.0.clone();
        let generation = request.generation;
        let load_repositories = request.load_repositories;
        let previous = request.previous.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let result = VaultSnapshot::scan(&storage, &keys, load_repositories, previous);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        commands
            .entity(entity)
            .remove::<VaultScanRequest>()
            .insert(VaultScanTask { generation, task });
    }
}

fn drain_scan(
    mut scans: Query<(
        Entity,
        &vmux_ecs::OperationTarget,
        &vmux_ecs::OperationTargetRevision,
        &mut VaultScanTask,
    )>,
    mut registries: Query<(
        &mut VaultRegistry,
        &mut VaultAutoSync,
        &Generation<super::key::VaultNamespace>,
    )>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, target, accepted, mut scan) in &mut scans {
        let Some((snapshot, status)) = TaskPoll(wake.as_deref()).poll(&mut scan.task) else {
            continue;
        };
        commands.entity(entity).despawn();
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
        let Ok((mut state, mut auto_sync, namespace_generation)) =
            registries.get_mut(target.entity())
        else {
            continue;
        };
        if accepted.0 != namespace_generation.value {
            continue;
        }
        if scan.generation != state.generation {
            state.dirty = true;
            continue;
        }
        commands
            .entity(target.entity())
            .insert(super::key::KeyManifest(snapshot.vault_id.clone()));
        state.snapshot = snapshot;
        state.dirty = false;
        state.loaded = true;
        state.revision = state.revision.wrapping_add(1);
        commands
            .entity(target.entity())
            .insert(super::VaultStatusProjection(status.snapshot()));
        if !state.snapshot.github_owner.is_empty()
            && (!state.snapshot.initialized || state.snapshot.remote.is_empty())
            && !state.snapshot.repositories_loaded
        {
            state.dirty = true;
            state.load_repositories = true;
            state.generation = state.generation.wrapping_add(1);
        }
        if !auto_sync.initial_scan_complete {
            auto_sync.requested = state.snapshot.initialized
                && state.snapshot.unlocked
                && !state.snapshot.remote.is_empty()
                && (state.snapshot.dirty > 0
                    || state.snapshot.ahead > 0
                    || state.snapshot.behind > 0);
            auto_sync.initial_scan_complete = true;
        }
    }
}

fn drain_watch(
    watcher: Option<NonSendMut<VaultWatch>>,
    mut registry: Query<(
        &mut VaultRegistry,
        &mut VaultAutoSync,
        Option<&super::key::AcceptedStorage>,
    )>,
    mut events: MessageReader<FileWatchEvent>,
) {
    let Ok((mut state, mut auto_sync, accepted)) = registry.single_mut() else {
        events.clear();
        return;
    };
    if let Some(watcher) = watcher.as_deref()
        && watcher.remote_rx.try_iter().next().is_some()
    {
        auto_sync.requested = true;
        auto_sync.remote_check = true;
    }
    let storage = accepted
        .map(|accepted| accepted.0.clone())
        .unwrap_or_else(VaultStorage::current);
    let mut changed = false;
    for event in events.read() {
        changed |= VaultWatch::requests_sync(&storage, event);
    }
    if !changed {
        if let Some(watcher) = watcher.as_deref()
            && watcher.ready_rx.try_iter().next().is_some()
        {
            auto_sync.requested = true;
        }
        return;
    }
    state.dirty = true;
    state.generation = state.generation.wrapping_add(1);
    auto_sync.requested = false;
    auto_sync.remote_check = false;
    if let Some(watcher) = watcher.as_deref() {
        let _ = watcher.ready_rx.try_iter().count();
        let _ = watcher.debounce_tx.send(());
    }
}

fn queue_auto_sync(
    mut registry: Query<(
        &VaultRegistry,
        &mut VaultAutoSync,
        &mut SequenceCounter<VaultOperationTag>,
    )>,
    scans: Query<(), With<VaultScanTask>>,
    tasks: Query<
        (),
        (
            Or<(With<VaultOperationTask>, With<ActiveVaultOperation>)>,
            With<VaultOperationRequest<VaultSyncRequest>>,
        ),
    >,
    ready: Query<
        (),
        (
            With<ReadyVaultOperation>,
            With<VaultOperationRequest<VaultSyncRequest>>,
        ),
    >,
    pending: Query<
        (),
        (
            With<PendingVaultOperation>,
            With<VaultOperationRequest<VaultSyncRequest>>,
        ),
    >,
    mut commands: Commands,
) {
    let Ok((state, mut auto_sync, mut sequence)) = registry.single_mut() else {
        return;
    };
    if !auto_sync.requested || state.dirty || !state.loaded || !scans.is_empty() {
        return;
    }
    let vault = &state.snapshot;
    let sync_needed =
        auto_sync.remote_check || vault.dirty > 0 || vault.ahead > 0 || vault.behind > 0;
    if !vault.initialized || !vault.unlocked || vault.remote.is_empty() || !sync_needed {
        auto_sync.requested = false;
        auto_sync.remote_check = false;
        return;
    }
    if !tasks.is_empty() || !ready.is_empty() || !pending.is_empty() {
        auto_sync.requested = false;
        auto_sync.remote_check = false;
        return;
    }
    commands.spawn((
        PendingVaultOperation,
        VaultOperationContext {
            operation_id: {
                let c = &mut sequence;
                let value = c.next;
                c.next = c.next.saturating_add(1);
                value
            },
            webview: None,
            kind: VaultOperationKind::Sync,
        },
        VaultOperationRequest::new(VaultSyncRequest),
    ));
    auto_sync.requested = false;
    auto_sync.remote_check = false;
}

impl VaultSnapshot {
    fn scan(
        storage: &VaultStorage,
        keys: &super::key::KeyPort,
        load_repositories: bool,
        previous: Self,
    ) -> (Self, crate::storage::VaultStatus) {
        let keys = crate::storage::keys::port::KeyPortIo(keys).observation();
        let status = if load_repositories {
            crate::storage::VaultStatus::current_with_repositories(storage, &keys)
        } else {
            crate::storage::VaultStatus::current(storage, &keys)
        };
        let observation = status.clone();
        let remote = status.sanitized_remote().unwrap_or_default();
        let mut snapshot = Self {
            root: status.root.to_string_lossy().into_owned(),
            initialized: status.initialized,
            encrypted: status.encrypted,
            unlocked: status.unlocked,
            vault_id: status.vault_id,
            cipher: status.cipher,
            recovery_enabled: status.recovery_enabled,
            remote,
            branch: status.branch,
            tracked_count: status.tracked_count,
            dirty: status.dirty,
            pending_paths: status.pending_paths,
            ahead: status.ahead,
            behind: status.behind,
            sync_failed: previous.sync_failed,
            github_owner: status.github_owner,
            github_owners: status.github_owners,
            repositories: status
                .repositories
                .into_iter()
                .map(|repository| VaultRepository {
                    name: repository.name,
                    url: repository.url,
                    private: repository.private,
                    empty: repository.empty,
                })
                .collect(),
            repositories_loaded: load_repositories,
            error: status.error,
        };
        if !load_repositories && (!snapshot.initialized || snapshot.remote.is_empty()) {
            snapshot.github_owner = previous.github_owner;
            snapshot.github_owners = previous.github_owners;
            snapshot.repositories = previous.repositories;
            snapshot.repositories_loaded = previous.repositories_loaded;
            if snapshot.error.is_empty() {
                snapshot.error = previous.error;
            }
        }
        (snapshot, observation)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use vmux_ecs::watch::FileWatchEventKind;

    use super::*;

    struct VaultAutoSyncScenario;

    impl VaultAutoSyncScenario {
        fn pending_targets(vault: VaultSnapshot, remote_check: bool) -> Vec<Option<Entity>> {
            let mut app = App::new();
            app.add_systems(Update, queue_auto_sync);
            let registry = app
                .world_mut()
                .spawn((
                    VaultRegistry::default(),
                    VaultAutoSync::default(),
                    SequenceCounter::<VaultOperationTag>::default(),
                ))
                .id();
            {
                let mut state = app.world_mut().get_mut::<VaultRegistry>(registry).unwrap();
                state.dirty = false;
                state.loaded = true;
                state.snapshot = vault;
            }
            {
                let mut auto_sync = app.world_mut().get_mut::<VaultAutoSync>(registry).unwrap();
                auto_sync.requested = true;
                auto_sync.remote_check = remote_check;
            }

            app.update();

            let world = app.world_mut();
            let mut query =
                world.query_filtered::<&VaultOperationContext, With<PendingVaultOperation>>();
            query
                .iter(world)
                .map(|operation| operation.webview)
                .collect()
        }
    }

    #[test]
    fn vault_notifications_queue_only_managed_changes() {
        let storage = VaultStorage::current();
        let root = storage.root().to_path_buf();
        let mut app = App::new();
        app.add_message::<FileWatchEvent>()
            .add_systems(Update, drain_watch);
        let vault = app
            .world_mut()
            .spawn((
                VaultRegistry {
                    dirty: false,
                    generation: 1,
                    ..Default::default()
                },
                VaultAutoSync::default(),
                super::super::key::AcceptedStorage(storage),
            ))
            .id();

        for path in [
            "projects/repo/target/debug/object.o",
            "workspace/repo/file.rs",
            "profiles/personal/store.ron",
            ".git/index.lock",
            "knowledge/.DS_Store",
        ] {
            app.world_mut().write_message(FileWatchEvent::changed(
                vec![root.join(path)],
                FileWatchEventKind::Modified,
            ));
        }
        app.world_mut()
            .write_message(FileWatchEvent::error("transient error"));
        app.update();
        let registry = app.world().get::<VaultRegistry>(vault).unwrap();
        assert!(!registry.dirty);
        assert_eq!(registry.generation, 1);

        app.world_mut().write_message(FileWatchEvent::changed(
            vec![root.join("knowledge/note.md")],
            FileWatchEventKind::Modified,
        ));
        app.update();
        let registry = app.world().get::<VaultRegistry>(vault).unwrap();
        assert!(registry.dirty);
        assert_eq!(registry.generation, 2);

        app.world_mut()
            .get_mut::<VaultRegistry>(vault)
            .unwrap()
            .dirty = false;
        app.world_mut().write_message(FileWatchEvent::changed(
            vec![
                root.join("projects/import/note.md"),
                root.join("knowledge/imported.md"),
            ],
            FileWatchEventKind::Renamed,
        ));
        app.update();
        let registry = app.world().get::<VaultRegistry>(vault).unwrap();
        assert!(registry.dirty);
        assert_eq!(registry.generation, 3);
    }

    #[test]
    fn automatic_backup_creates_only_needed_pending_operations() {
        let connected = VaultSnapshot {
            initialized: true,
            unlocked: true,
            remote: "https://example.com/vault.git".to_string(),
            dirty: 1,
            ..Default::default()
        };
        assert_eq!(
            VaultAutoSyncScenario::pending_targets(connected.clone(), false),
            [None]
        );
        assert_eq!(
            VaultAutoSyncScenario::pending_targets(
                VaultSnapshot {
                    unlocked: false,
                    ..connected.clone()
                },
                false
            ),
            []
        );
        assert_eq!(
            VaultAutoSyncScenario::pending_targets(
                VaultSnapshot {
                    dirty: 0,
                    ahead: 1,
                    ..connected.clone()
                },
                false
            ),
            [None]
        );
        assert_eq!(
            VaultAutoSyncScenario::pending_targets(
                VaultSnapshot {
                    dirty: 0,
                    ..connected.clone()
                },
                false
            ),
            []
        );
        assert_eq!(
            VaultAutoSyncScenario::pending_targets(
                VaultSnapshot {
                    dirty: 0,
                    ..connected
                },
                true,
            ),
            [None]
        );
    }

    struct CounterWake(std::sync::atomic::AtomicUsize);

    impl std::task::Wake for CounterWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    #[test]
    fn drain_scan_wakes_job_loop_on_completion() {
        IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let counter = Arc::new(CounterWake(std::sync::atomic::AtomicUsize::new(0)));
        let mut app = App::new();
        app.insert_resource(JobWake(Waker::from(counter.clone())))
            .add_systems(Update, drain_scan);
        let namespace = app
            .world_mut()
            .spawn((
                VaultRegistry {
                    dirty: false,
                    generation: 2,
                    ..Default::default()
                },
                VaultAutoSync::default(),
                Generation::<crate::host::key::VaultNamespace>::default(),
            ))
            .id();
        let task = IoTaskPool::get().spawn(async {
            (
                VaultSnapshot::default(),
                crate::storage::VaultStatus::default(),
            )
        });
        let scan = app
            .world_mut()
            .spawn((
                vmux_ecs::OperationTarget::new(namespace),
                vmux_ecs::OperationTargetRevision(0),
                VaultScanTask {
                    generation: 1,
                    task,
                },
            ))
            .id();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.world().get_entity(scan).is_ok() {
            app.update();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        assert!(app.world().get::<VaultRegistry>(namespace).unwrap().dirty);
        assert!(counter.0.load(std::sync::atomic::Ordering::Relaxed) > 0);
    }
}
