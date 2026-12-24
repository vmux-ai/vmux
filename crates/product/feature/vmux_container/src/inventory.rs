use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{JobWake, Revision, TaskPoll, UiIpcEventPlugin};
use vmux_vm::{Container as DockerContainer, DockerClient, DockerPort, Settings};

use crate::event::{
    ContainerChangeOperationRequests, ContainerEntry, ContainerInspectRequest, ContainerPort,
};
use crate::host::{ContainerSet, EngineView, Observed};
use crate::platform::{ContainerPlatform, Host};

use self::control::InventoryControlPlugin;
use self::logs::ContainerLogsPlugin;

mod control;
mod logs;

struct InventoryPollDeadline;

pub(crate) struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<InventoryPollDeadline>::default())
            .add_plugins(UiIpcEventPlugin::<ContainerChangeOperationRequests>::default())
            .add_plugins(UiIpcEventPlugin::<(ContainerInspectRequest,)>::default())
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
pub(crate) struct Entry;

#[derive(Component)]
#[component(immutable)]
pub(crate) struct Id(String);

#[derive(Component)]
pub(crate) struct Image(String);

#[derive(Component)]
pub(crate) struct State {
    state: String,
    status: String,
}

#[derive(Component)]
pub(crate) struct Compose {
    project: String,
    service: String,
}

#[derive(Component)]
pub(crate) struct Ports(Vec<DockerPort>);

pub(crate) type Entries<'w, 's> = Query<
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

pub(crate) struct Catalog<'a, 'w, 's>(pub(crate) &'a Entries<'w, 's>);

impl Catalog<'_, '_, '_> {
    pub(crate) fn snapshot(&self, engine: Entity) -> Vec<ContainerEntry> {
        let mut rows = Vec::new();
        for (id, name, image, state, compose, ports, parent) in self.0 {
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

    pub(crate) fn contains(&self, engine: Entity, id: &str) -> bool {
        self.0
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
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, settings, observed, revision, inventory, next, task) in &mut engines {
        let (Some(mut inventory), Some(next)) = (inventory, next) else {
            let settings = settings.clone();
            let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
            commands.entity(entity).insert((
                Inventory::default(),
                NextPoll(now),
                SnapshotTask {
                    revision: *revision,
                    origin: Origin::Cache,
                    task: IoTaskPool::get().spawn(async move {
                        let result = Host::load_inventory_cache(&settings);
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
        let socket = vmux_vm::SettingsPaths::from(settings).socket;
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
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
        .map_or_else(Instant::now, |clock| clock.now());
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut inventory, mut next, mut task, revision) in &mut engines {
        let Some(result) = poll.poll(&mut task.task) else {
            continue;
        };
        commands.entity(entity).remove::<SnapshotTask>();
        if task.origin == Origin::Daemon && task.revision != *revision {
            next.0 = now;
            commands
                .entity(entity)
                .remove::<Deadline<InventoryPollDeadline>>();
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        if task.origin == Origin::Cache {
            next.0 = now;
            commands
                .entity(entity)
                .remove::<Deadline<InventoryPollDeadline>>();
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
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
                        tracing::warn!(%error, "could not restore container inventory");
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
        let settings = settings.clone();
        let containers = pending.0.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        commands
            .entity(entity)
            .remove::<PendingSave>()
            .insert(SaveTask(IoTaskPool::get().spawn(async move {
                let result = Host::save_inventory_cache(&settings, containers);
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
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut engines {
        let Some(result) = poll.poll(&mut task.0) else {
            continue;
        };
        commands.entity(entity).remove::<SaveTask>();
        if let Err(error) = result {
            tracing::warn!(%error, "could not cache container inventory");
        }
    }
}

#[cfg(test)]
mod tests;
