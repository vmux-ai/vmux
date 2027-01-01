use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};
use std::task::Waker;
use std::thread;
use std::time::Duration;

use crate::storage::VaultStorage;
use crate::storage::keys::{NativeKeyAccess, port};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_ecs::time::{DeadlinePlugin, DeadlineReached, Debounce};
use vmux_ecs::watch::{FileWatch, FileWatchBatch, FileWatchPlugin, FileWatchSet};
use vmux_ecs::{Active, Generation, JobWake, SequenceCounter, TaskPoll};
use vmux_path::{DirectoryTreeCreated, PathIdentity};

use crate::state::{
    VaultOperationKind, VaultRepository, VaultSnapshot, VaultStatusSnapshot, VaultSyncRequest,
};

use super::{
    PendingVaultOperation, ReadyVaultOperation, RuntimePlugin, RuntimeSet, VaultAutoSync,
    VaultOperationContext, VaultOperationSpec, VaultOperationTag, VaultOperationTask,
    VaultRecoveryState, VaultRegistry, VaultScanTask,
};

struct VaultAutoSyncDebounce;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RuntimeStep {
    Watch,
    Scan,
    AutoSync,
}

impl Plugin for RuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FileWatchPlugin,
            DeadlinePlugin::<VaultAutoSyncDebounce>::default(),
        ))
        .add_observer(on_auto_sync_debounce)
        .configure_sets(
            Update,
            (RuntimeStep::Watch, RuntimeStep::Scan, RuntimeStep::AutoSync)
                .chain()
                .in_set(RuntimeSet),
        )
        .add_systems(Startup, (start_watch, spawn).chain())
        .add_systems(
            Update,
            (
                drain_watch
                    .after(FileWatchSet::Receive)
                    .in_set(RuntimeStep::Watch),
                (
                    start_scan,
                    launch_scan.run_if(any_with_component::<PendingVaultScan>),
                    drain_scan.run_if(any_with_component::<VaultScanTask>),
                )
                    .chain()
                    .in_set(RuntimeStep::Scan),
                queue_auto_sync.in_set(RuntimeStep::AutoSync),
            ),
        );
    }
}

fn on_auto_sync_debounce(
    trigger: On<DeadlineReached<VaultAutoSyncDebounce>>,
    mut registries: Query<&mut VaultAutoSync>,
) {
    if let Ok(mut auto_sync) = registries.get_mut(trigger.entity) {
        auto_sync.requested = true;
    }
}

fn start_watch(world: &mut World) {
    if world.contains_non_send::<VaultWatch>() {
        return;
    }
    let wake = (world.get_resource::<JobWake>()).map(|wake: &JobWake| wake.0.clone());
    world.insert_non_send(VaultWatch::from(wake));
}

struct VaultWatch {
    remote_rx: mpsc::Receiver<()>,
}

impl VaultWatch {
    const AUTO_SYNC_DELAY: Duration = Duration::from_secs(2);
    const REMOTE_SYNC_INTERVAL: Duration = Duration::from_secs(30);
}

impl From<Option<Waker>> for VaultWatch {
    fn from(watch_wake: Option<Waker>) -> Self {
        let (remote_tx, remote_rx) = mpsc::channel();
        if let Err(error) = thread::Builder::new()
            .name("vmux-vault-remote-sync".to_string())
            .spawn(move || {
                loop {
                    thread::sleep(Self::REMOTE_SYNC_INTERVAL);
                    if remote_tx.send(()).is_err() {
                        return;
                    }
                    if let Some(wake) = &watch_wake {
                        wake.wake_by_ref();
                    }
                }
            })
        {
            tracing::warn!("Vault remote-sync worker init failed: {error}");
        }
        Self { remote_rx }
    }
}

fn spawn(mut commands: Commands) {
    let storage = VaultStorage::default();
    let _ = DirectoryTreeCreated::try_from(storage.root.as_path());
    commands.spawn((
        vmux_ecs::Cwd(storage.root.clone()),
        FileWatch::recursive(storage.root.clone()),
        super::key::RepositoryDirectory(storage.repository.clone()),
        super::key::AcceptedStorage(storage),
        super::key::KeyNamespace(NativeKeyAccess::default()),
        Generation::<super::key::VaultNamespace>::default(),
        super::key::KeyAdmission::default(),
        Name::new("Vault"),
        VaultRegistry::default(),
        SequenceCounter::<VaultOperationTag>::default(),
        VaultAutoSync::default(),
        VaultRecoveryState::default(),
    ));
}

fn start_scan(
    mut registries: Query<
        (
            Entity,
            &mut VaultRegistry,
            &Generation<super::key::VaultNamespace>,
            &super::key::AcceptedStorage,
            &mut super::key::KeyAdmission,
        ),
        With<super::key::KeyNamespace>,
    >,
    job_wake: Option<Res<JobWake>>,
    busy: Query<
        (),
        Or<(
            With<VaultScanTask>,
            With<PendingVaultScan>,
            With<VaultOperationTask>,
            (With<VaultOperationContext>, With<Active>),
            With<ReadyVaultOperation>,
            With<PendingVaultOperation>,
        )>,
    >,
    mut commands: Commands,
) {
    let Ok((namespace, mut state, namespace_generation, storage, mut admission)) =
        registries.single_mut()
    else {
        return;
    };
    if !state.dirty || !busy.is_empty() {
        return;
    }
    let entity = commands
        .spawn((
            vmux_ecs::OperationBundle::named("vault.scan").running(),
            vmux_ecs::OperationRetained,
            vmux_ecs::OperationTarget::new(namespace),
            vmux_ecs::OperationTargetRevision(namespace_generation.value),
        ))
        .id();
    admission.0 = admission.0.wrapping_add(1).max(1);
    let wake = job_wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    let port_io = super::key::KeyPortIo::from((
        super::key::KeyOrigin {
            operation: entity,
            namespace,
            generation: namespace_generation.value,
            admission: admission.0,
        },
        wake,
    ));
    commands.entity(entity).insert((
        port_io,
        super::key::AcceptedStorage(storage.0.clone()),
        super::key::KeyCanceled(Arc::new(AtomicBool::new(false))),
        super::key::KeyPermissions {
            load: false,
            observe: true,
            create: false,
            store: false,
        },
        PendingVaultScan {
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
struct PendingVaultScan {
    generation: u64,
    load_repositories: bool,
    previous: VaultSnapshot,
}

fn launch_scan(
    requests: Populated<
        (
            Entity,
            &PendingVaultScan,
            &super::key::KeyPort,
            &super::key::AcceptedStorage,
        ),
        Added<PendingVaultScan>,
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
            let observation_keys = port::KeyObservation::from(&keys);
            let status =
                crate::storage::VaultStatus::from((&storage, &observation_keys, load_repositories));
            let observation = status.clone();
            let remote = Option::<String>::from(&status).unwrap_or_default();
            let mut snapshot = VaultSnapshot {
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
            if let Some(wake) = wake {
                wake.wake();
            }
            (snapshot, observation)
        });
        commands
            .entity(entity)
            .remove::<PendingVaultScan>()
            .insert(VaultScanTask { generation, task });
    }
}

fn drain_scan(
    mut scans: Populated<(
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
            .insert(super::VaultStatusProjection(VaultStatusSnapshot::from(
                &status,
            )));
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
        Entity,
        &mut VaultRegistry,
        &mut VaultAutoSync,
        Option<&super::key::AcceptedStorage>,
    )>,
    mut batches: MessageReader<FileWatchBatch>,
    mut commands: Commands,
) {
    let Ok((entity, mut state, mut auto_sync, accepted)) = registry.single_mut() else {
        batches.clear();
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
        .unwrap_or_default();
    let resolved_root = PathBuf::from(PathIdentity::resolve(storage.root.as_path()));
    let is_managed = |path: &Path| {
        path.strip_prefix(storage.root.as_path())
            .ok()
            .is_some_and(|relative| {
                !relative.as_os_str().is_empty()
                    && !bool::from(crate::storage::ManagedPath {
                        path: relative,
                        include_suffixes: true,
                    })
            })
    };
    let mut changed = false;
    for batch in batches.read() {
        if batch.watcher != entity {
            continue;
        }
        changed |= batch.need_rescan
            || batch.overflow
            || batch.changes.iter().any(|(path, _)| {
                is_managed(path)
                    || path
                        .strip_prefix(&resolved_root)
                        .ok()
                        .is_some_and(|relative| is_managed(&storage.root.join(relative)))
            });
    }
    if !changed {
        return;
    }
    state.dirty = true;
    state.generation = state.generation.wrapping_add(1);
    auto_sync.requested = false;
    auto_sync.remote_check = false;
    commands
        .entity(entity)
        .insert(Debounce::<VaultAutoSyncDebounce>::from(
            VaultWatch::AUTO_SYNC_DELAY,
        ));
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
            Or<(With<VaultOperationTask>, With<Active>)>,
            With<VaultOperationSpec<VaultSyncRequest>>,
        ),
    >,
    ready: Query<
        (),
        (
            With<ReadyVaultOperation>,
            With<VaultOperationSpec<VaultSyncRequest>>,
        ),
    >,
    pending: Query<
        (),
        (
            With<PendingVaultOperation>,
            With<VaultOperationSpec<VaultSyncRequest>>,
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
        VaultOperationSpec(VaultSyncRequest),
    ));
    auto_sync.requested = false;
    auto_sync.remote_check = false;
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use vmux_ecs::time::TimePlugin;
    use vmux_ecs::time::{Clock, ClockAdvanced};
    use vmux_ecs::watch::{FileWatchEvent, FileWatchEventKind};
    use vmux_test::{Driver, JobWake as TestJobWake};

    use super::*;
    use crate::host::key::VaultNamespace;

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
        let storage = VaultStorage::default();
        let root = storage.root.clone();
        let clock = Clock::from((Instant::now(), 1_700_000_000_000));
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((
                TimePlugin,
                FileWatchPlugin,
                DeadlinePlugin::<VaultAutoSyncDebounce>::default(),
            ))
            .add_observer(on_auto_sync_debounce)
            .add_systems(Update, drain_watch.after(FileWatchSet::Receive));
        let vault = app
            .world_mut()
            .spawn((
                FileWatch::recursive(&root),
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
        assert!(!app.world().get::<VaultAutoSync>(vault).unwrap().requested);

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

        let _ = ClockAdvanced::from((&*clock, VaultWatch::AUTO_SYNC_DELAY));
        app.update();
        assert!(app.world().get::<VaultAutoSync>(vault).unwrap().requested);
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

    #[test]
    fn drain_scan_wakes_job_loop_on_completion() {
        IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let (wake, wakes) = TestJobWake::channel(8);
        let mut app = App::new();
        app.insert_resource(wake).add_systems(Update, drain_scan);
        let namespace = app
            .world_mut()
            .spawn((
                VaultRegistry {
                    dirty: false,
                    generation: 2,
                    ..Default::default()
                },
                VaultAutoSync::default(),
                Generation::<VaultNamespace>::default(),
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

        Driver(&mut app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get_entity(scan).is_err()
            })
            .unwrap();

        assert!(app.world().get::<VaultRegistry>(namespace).unwrap().dirty);
        assert!(wakes.try_recv().is_ok());
    }
}
