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
                (begin, poll, ApplyDeferred, begin_save, poll_save)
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
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for (entity, settings, observed, revision, inventory, next, task) in &mut engines {
        let (Some(mut inventory), Some(next)) = (inventory, next) else {
            let cache = Cache::new(settings);
            let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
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
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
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
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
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
            vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
            continue;
        }
        if task.origin == Origin::Cache {
            next.0 = now;
            commands
                .entity(entity)
                .remove::<Deadline<InventoryPollDeadline>>();
            vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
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
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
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
mod tests;
