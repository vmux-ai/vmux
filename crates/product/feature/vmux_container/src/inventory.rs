use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task};
use bevy_cef::prelude::UiEventPlugin;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_ecs::{JobWake, Revision};
use vmux_vm::{Container as DockerContainer, DockerClient, DockerPort, Settings};

use crate::driver::inventory::Cache;
use crate::event::{
    ContainerChangeOperationRequests, ContainerEntry, ContainerInspectRequest, ContainerPort,
};
use crate::host::{ContainerSet, EngineView, Observed};

use self::control::InventoryControlPlugin;
use self::logs::ContainerLogsPlugin;

mod control;
mod logs;

struct InventoryPollDeadline;

pub(crate) struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<InventoryPollDeadline>::default())
            .add_plugins(UiEventPlugin::<ContainerChangeOperationRequests>::default())
            .add_plugins(UiEventPlugin::<(ContainerInspectRequest,)>::default())
            .add_plugins((InventoryControlPlugin, ContainerLogsPlugin))
            .configure_sets(
                Update,
                (InventorySet::Sync, InventorySet::Logs)
                    .chain()
                    .in_set(ContainerSet::Inventory),
            )
            .add_systems(
                Update,
                (begin, poll, begin_save, poll_save)
                    .chain()
                    .in_set(InventorySet::Sync),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InventorySet {
    Sync,
    Logs,
}

#[derive(Component, Default)]
pub(crate) struct Inventory {
    pub(crate) ready: bool,
    pub(crate) error: String,
    pub(crate) revision: Revision,
}

#[derive(Component)]
struct NextPoll(Instant);

#[derive(Component)]
struct SnapshotTask {
    revision: Revision,
    origin: Origin,
    task: Task<io::Result<Vec<DockerContainer>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    Cache,
    Daemon,
}

#[derive(Component)]
struct PendingSave(Vec<DockerContainer>);

#[derive(Component)]
struct SaveTask(Task<io::Result<()>>);

#[derive(Component)]
struct Entry;

#[derive(Component)]
#[component(immutable)]
struct Id(String);

#[derive(Component)]
struct Image(String);

#[derive(Component)]
struct State {
    state: String,
    status: String,
}

#[derive(Component)]
struct Compose {
    project: String,
    service: String,
}

#[derive(Component)]
struct Ports(Vec<DockerPort>);

type Entries<'w, 's> = Query<
    'w,
    's,
    (
        &'static Id,
        &'static Name,
        &'static Image,
        &'static State,
        &'static Compose,
        &'static Ports,
        &'static ChildOf,
    ),
    With<Entry>,
>;

#[derive(SystemParam)]
pub(crate) struct Catalog<'w, 's> {
    entries: Entries<'w, 's>,
}

impl Catalog<'_, '_> {
    pub(crate) fn snapshot(&self, engine: Entity) -> Vec<ContainerEntry> {
        let mut rows = Vec::new();
        for (id, name, image, state, compose, ports, parent) in &self.entries {
            if parent.parent() != engine {
                continue;
            }
            let mut bindings = Vec::new();
            for port in &ports.0 {
                bindings.push(ContainerPort {
                    host: port.host,
                    guest: port.guest,
                    protocol: port.protocol.clone(),
                });
            }
            rows.push(ContainerEntry {
                id: id.0.clone(),
                name: name.as_str().to_string(),
                image: image.0.clone(),
                state: state.state.clone(),
                status: state.status.clone(),
                project: compose.project.clone(),
                service: compose.service.clone(),
                ports: bindings,
            });
        }
        rows.sort_by(|left, right| {
            left.project
                .cmp(&right.project)
                .then_with(|| left.name.cmp(&right.name))
        });
        rows
    }

    fn contains(&self, engine: Entity, id: &str) -> bool {
        self.entries
            .iter()
            .any(|(entry, _, _, _, _, _, parent)| parent.parent() == engine && entry.0 == id)
    }
}

#[derive(Component, Default)]
pub(crate) struct Output {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) error: String,
    pub(crate) ready: bool,
}

type InspectedEngines<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Settings,
        &'static Observed,
        &'static Revision,
        Option<&'static mut Inventory>,
        Option<&'static mut NextPoll>,
        Option<&'static SnapshotTask>,
    ),
    With<EngineView>,
>;

fn begin(
    mut engines: InspectedEngines,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Clock::now);
    for (entity, settings, observed, revision, inventory, next, task) in &mut engines {
        let (Some(mut inventory), Some(next)) = (inventory, next) else {
            let cache = Cache::new(settings);
            let wake = JobWake::optional_waker(wake.as_deref());
            commands.entity(entity).insert((
                Inventory::default(),
                NextPoll(now),
                SnapshotTask {
                    revision: *revision,
                    origin: Origin::Cache,
                    task: IoTaskPool::get().spawn(async move {
                        let result = cache.load();
                        if let Some(wake) = wake {
                            wake.wake();
                        }
                        result
                    }),
                },
            ));
            continue;
        };
        if task.is_some_and(|task| task.origin == Origin::Cache) {
            continue;
        }
        if !observed.0.docker_ready {
            if observed.0.running && observed.0.phase == vmux_vm::Phase::Ready {
                continue;
            }
            inventory.error.clear();
            commands.entity(entity).remove::<SnapshotTask>();
            continue;
        }
        if task.is_some() || now < next.0 {
            continue;
        }
        let socket = vmux_vm::SettingsPaths(settings).socket();
        let wake = JobWake::optional_waker(wake.as_deref());
        commands.entity(entity).insert(SnapshotTask {
            revision: *revision,
            origin: Origin::Daemon,
            task: IoTaskPool::get().spawn(async move {
                let result = DockerClient::new(&socket).list();
                if let Some(wake) = wake {
                    wake.wake();
                }
                result
            }),
        });
    }
}

fn poll(
    mut engines: Query<
        (
            Entity,
            &mut Inventory,
            &mut NextPoll,
            &mut SnapshotTask,
            &Revision,
        ),
        With<EngineView>,
    >,
    entries: Query<(Entity, &Id, &ChildOf), With<Entry>>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Clock::now);
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut inventory, mut next, mut task, revision) in &mut engines {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut task.task), &mut context) else {
            continue;
        };
        commands.entity(entity).remove::<SnapshotTask>();
        if task.origin == Origin::Daemon && task.revision != *revision {
            next.0 = now;
            commands
                .entity(entity)
                .remove::<Deadline<InventoryPollDeadline>>();
            JobWake::wake_if(wake.as_deref());
            continue;
        }
        if task.origin == Origin::Cache {
            next.0 = now;
            commands
                .entity(entity)
                .remove::<Deadline<InventoryPollDeadline>>();
            JobWake::wake_if(wake.as_deref());
        } else {
            let due = now + Duration::from_secs(2);
            next.0 = due;
            if clock.is_some() {
                commands
                    .entity(entity)
                    .insert(Deadline::<InventoryPollDeadline>::at(due));
            }
        }
        let containers = match result {
            Ok(containers) => containers,
            Err(error) => {
                if task.origin == Origin::Cache {
                    if error.kind() != io::ErrorKind::NotFound {
                        warn!(%error, "could not restore container inventory");
                    }
                } else {
                    inventory.error = error.to_string();
                }
                continue;
            }
        };
        inventory.ready = true;
        inventory.error.clear();
        inventory.revision = task.revision;
        if task.origin == Origin::Daemon {
            commands
                .entity(entity)
                .insert(PendingSave(containers.clone()));
        }
        let mut existing = HashMap::new();
        for (entry, id, parent) in &entries {
            if parent.parent() == entity {
                existing.insert(id.0.clone(), entry);
            }
        }
        for container in containers {
            let data = (
                Name::new(container.name),
                Image(container.image),
                State {
                    state: container.state,
                    status: container.status,
                },
                Compose {
                    project: container.project,
                    service: container.service,
                },
                Ports(container.ports),
            );
            match existing.remove(&container.id) {
                Some(entry) => {
                    commands.entity(entry).insert(data);
                }
                None => {
                    commands.spawn((Entry, Id(container.id), ChildOf(entity), data));
                }
            }
        }
        for entry in existing.into_values() {
            commands.entity(entry).despawn();
        }
    }
}

type PendingSaves<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Settings, &'static PendingSave),
    (With<EngineView>, Without<SaveTask>),
>;

fn begin_save(engines: PendingSaves, wake: Option<Res<JobWake>>, mut commands: Commands) {
    for (entity, settings, pending) in &engines {
        let cache = Cache::new(settings);
        let containers = pending.0.clone();
        let wake = JobWake::optional_waker(wake.as_deref());
        commands
            .entity(entity)
            .remove::<PendingSave>()
            .insert(SaveTask(IoTaskPool::get().spawn(async move {
                let result = cache.save(containers);
                if let Some(wake) = wake {
                    wake.wake();
                }
                result
            })));
    }
}

fn poll_save(
    mut engines: Query<(Entity, &mut SaveTask), With<EngineView>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut task) in &mut engines {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut task.0), &mut context) else {
            continue;
        };
        commands.entity(entity).remove::<SaveTask>();
        if let Err(error) = result {
            warn!(%error, "could not cache container inventory");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use vmux_vm::{Phase, Status};

    #[test]
    fn offline_host_restores_saved_containers_and_fresh_inventory_replaces_the_cache() {
        IoTaskPool::get_or_init(|| bevy::tasks::TaskPoolBuilder::new().num_threads(2).build());
        let directory = tempfile::tempdir().unwrap();
        let settings = Settings::new(directory.path(), "/fixtures/shared");
        let cache = Cache::new(&settings);
        std::fs::write(&cache.0, r#"{"version":1,"containers":[{"id":"aaaaaaaaaaaa","name":"account","image":"account:dev","state":"exited","status":"","project":"vmux-cloud","service":"account","dependencies":[],"ports":[]}]}"#).unwrap();
        let mut app = App::new();
        app.add_plugins(InventoryPlugin);
        let engine = app
            .world_mut()
            .spawn((
                EngineView,
                settings.clone(),
                Revision(0),
                Observed(Status {
                    running: false,
                    docker_ready: false,
                    socket: vmux_vm::SettingsPaths(&settings).socket(),
                    log: vmux_vm::SettingsPaths(&settings).log(),
                    phase: Phase::Stopped,
                    failure: None,
                }),
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !app
            .world()
            .get::<Inventory>(engine)
            .is_some_and(|inventory| inventory.ready)
        {
            assert!(Instant::now() < deadline);
            app.update();
            std::thread::sleep(Duration::from_millis(1));
        }
        let rows = app
            .world_mut()
            .run_system_once(move |catalog: Catalog| catalog.snapshot(engine))
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "account");
        assert_eq!(rows[0].project, "vmux-cloud");
        assert!(app.world().get::<SaveTask>(engine).is_none());
        app.world_mut().entity_mut(engine).insert((
            Revision(1),
            Observed(Status {
                running: true,
                docker_ready: false,
                socket: vmux_vm::SettingsPaths(&settings).socket(),
                log: vmux_vm::SettingsPaths(&settings).log(),
                phase: Phase::Ready,
                failure: None,
            }),
            SnapshotTask {
                revision: Revision(1),
                origin: Origin::Daemon,
                task: IoTaskPool::get().spawn(async { Ok(Vec::new()) }),
            },
        ));
        loop {
            assert!(Instant::now() < deadline);
            app.update();
            let world = app.world();
            if world.get::<SnapshotTask>(engine).is_none()
                && world.get::<SaveTask>(engine).is_none()
                && world.get::<PendingSave>(engine).is_none()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(cache.load().unwrap().is_empty());
        assert_eq!(
            app.world().get::<Inventory>(engine).unwrap().revision,
            Revision(1)
        );
    }

    #[test]
    fn cache_save_ignores_only_relative_uptime_and_refuses_unknown_versions() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::new(&Settings::new(directory.path(), "/fixtures/shared"));
        let mut container = DockerContainer {
            id: "aaaaaaaaaaaa".into(),
            name: "account".into(),
            image: "account:dev".into(),
            state: "running".into(),
            status: "Up 1 second".into(),
            project: "vmux-cloud".into(),
            service: "account".into(),
            dependencies: Vec::new(),
            ports: Vec::new(),
        };
        cache.save(vec![container.clone()]).unwrap();
        let before = std::fs::metadata(&cache.0).unwrap().modified().unwrap();
        container.status = "Up 2 hours".into();
        cache.save(vec![container.clone()]).unwrap();
        assert_eq!(
            std::fs::metadata(&cache.0).unwrap().modified().unwrap(),
            before
        );
        container.image = "account:new".into();
        cache.save(vec![container]).unwrap();
        assert_eq!(cache.load().unwrap()[0].image, "account:new");
        std::fs::write(&cache.0, r#"{"version":99,"containers":[]}"#).unwrap();
        assert_eq!(cache.load().unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn stopping_an_engine_retains_known_container_configuration() {
        let mut app = App::new();
        app.add_plugins(InventoryPlugin);
        let settings = Settings::new("/fixtures/data", "/fixtures/shared");
        let engine = app
            .world_mut()
            .spawn((
                EngineView,
                settings.clone(),
                Revision(1),
                Observed(Status {
                    running: false,
                    docker_ready: false,
                    socket: vmux_vm::SettingsPaths(&settings).socket(),
                    log: vmux_vm::SettingsPaths(&settings).log(),
                    phase: Phase::Stopped,
                    failure: None,
                }),
                Inventory {
                    ready: true,
                    ..Default::default()
                },
                NextPoll(Instant::now()),
            ))
            .id();
        let entry = app
            .world_mut()
            .spawn((
                Entry,
                Id("aaaaaaaaaaaa".into()),
                Name::new("account"),
                Image("account:dev".into()),
                State {
                    state: "exited".into(),
                    status: String::new(),
                },
                Compose {
                    project: "cloud".into(),
                    service: "account".into(),
                },
                Ports(Vec::new()),
                ChildOf(engine),
            ))
            .id();
        app.update();
        assert!(app.world().get::<Entry>(entry).is_some());
        assert!(app.world().get::<Inventory>(engine).unwrap().ready);
        let rows = app
            .world_mut()
            .run_system_once(move |catalog: Catalog| catalog.snapshot(engine))
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].image, "account:dev");
        assert_eq!(rows[0].project, "cloud");
    }

    #[test]
    fn a_snapshot_started_before_completion_cannot_replace_current_entries() {
        IoTaskPool::get_or_init(|| bevy::tasks::TaskPoolBuilder::new().num_threads(1).build());
        let mut app = App::new();
        app.add_plugins(InventoryPlugin);
        let settings = Settings::new("/fixtures/data", "/fixtures/shared");
        let engine = app
            .world_mut()
            .spawn((
                EngineView,
                settings.clone(),
                Revision(1),
                Observed(Status {
                    running: true,
                    docker_ready: false,
                    socket: vmux_vm::SettingsPaths(&settings).socket(),
                    log: vmux_vm::SettingsPaths(&settings).log(),
                    phase: Phase::Ready,
                    failure: None,
                }),
                Inventory {
                    ready: true,
                    ..Default::default()
                },
                NextPoll(Instant::now()),
                SnapshotTask {
                    revision: Revision(0),
                    origin: Origin::Daemon,
                    task: IoTaskPool::get().spawn(async { Ok(Vec::new()) }),
                },
            ))
            .id();
        let entry = app
            .world_mut()
            .spawn((
                Entry,
                Id("aaaaaaaaaaaa".into()),
                Name::new("kept"),
                Image("image".into()),
                State {
                    state: "running".into(),
                    status: "Up".into(),
                },
                Compose {
                    project: "cloud".into(),
                    service: "web".into(),
                },
                Ports(Vec::new()),
                ChildOf(engine),
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(2);
        while app.world().get::<SnapshotTask>(engine).is_some() {
            assert!(Instant::now() < deadline);
            app.update();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.world().get::<Entry>(entry).is_some());
        assert_eq!(
            app.world().get::<Inventory>(engine).unwrap().revision,
            Revision(0)
        );
        app.world_mut().entity_mut(engine).insert(SnapshotTask {
            revision: Revision(1),
            origin: Origin::Daemon,
            task: IoTaskPool::get().spawn(async { Ok(Vec::new()) }),
        });
        while app.world().get::<SnapshotTask>(engine).is_some() {
            assert!(Instant::now() < deadline);
            app.update();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.world().get::<Entry>(entry).is_none());
        assert_eq!(
            app.world().get::<Inventory>(engine).unwrap().revision,
            Revision(1)
        );
    }

    #[test]
    fn poll_registers_job_wake_on_pending_snapshot_task() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        use std::task::Wake;

        struct CountWake(AtomicUsize);

        impl Wake for CountWake {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        struct Gate(Arc<Mutex<(bool, Option<Waker>)>>);

        impl Future for Gate {
            type Output = ();

            fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
                let mut state = self.0.lock().unwrap();
                if state.0 {
                    Poll::Ready(())
                } else {
                    state.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }

        IoTaskPool::get_or_init(|| bevy::tasks::TaskPoolBuilder::new().num_threads(2).build());
        let wakes = Arc::new(CountWake(AtomicUsize::new(0)));
        let mut app = App::new();
        app.add_plugins(InventoryPlugin)
            .insert_resource(JobWake(Waker::from(Arc::clone(&wakes))));
        let gate = Arc::new(Mutex::new((false, None::<Waker>)));
        let gate_task = Arc::clone(&gate);
        let engine = app
            .world_mut()
            .spawn((
                EngineView,
                Inventory::default(),
                NextPoll(Instant::now() + Duration::from_secs(60)),
                Revision(1),
                SnapshotTask {
                    revision: Revision(1),
                    origin: Origin::Daemon,
                    task: IoTaskPool::get().spawn(async move {
                        Gate(gate_task).await;
                        Ok(Vec::new())
                    }),
                },
            ))
            .id();
        app.update();
        wakes.0.store(0, Ordering::SeqCst);
        {
            let mut state = gate.lock().unwrap();
            state.0 = true;
            if let Some(waker) = state.1.take() {
                waker.wake();
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while wakes.0.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(wakes.0.load(Ordering::SeqCst) > 0);
        app.update();
        assert!(app.world().get::<SnapshotTask>(engine).is_none());
    }
}
