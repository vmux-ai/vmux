use std::collections::HashMap;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_tasks::{IoTaskPool, Task};
use serde::{Deserialize, Serialize};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{JobWake, Revision, TaskPoll, UiIpcEventPlugin};
use vmux_profile::storage::STORAGE_CATALOG;
use vmux_store::{
    DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentSaved, DocumentStoreConfig,
    DocumentStoreSet,
};
use vmux_vm::{Container as DockerContainer, DockerClient, DockerPort, Settings};

use crate::event::{
    ContainerChangeOperationRequests, ContainerEntry, ContainerInspectRequest, ContainerPort,
};
use crate::host::{ContainerSet, EngineView, Observed};
use crate::platform::MAX_CACHE_BYTES;

use self::control::InventoryControlPlugin;
use self::logs::ContainerLogsPlugin;

mod control;
mod logs;

struct InventoryCachePath<'a>(&'a Settings);

impl From<InventoryCachePath<'_>> for PathBuf {
    fn from(InventoryCachePath(settings): InventoryCachePath<'_>) -> Self {
        let file_name = STORAGE_CATALOG
            .iter()
            .find(|entry| entry.id == "container_inventory")
            .and_then(|entry| Path::new(entry.relative_path).file_name())
            .unwrap_or_else(|| OsStr::new("inventory.json"));
        settings.directory.join(file_name)
    }
}

struct InventoryPollDeadline;

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CachedInventoryDocument {
    version: u32,
    containers: Vec<DockerContainer>,
}

impl Default for CachedInventoryDocument {
    fn default() -> Self {
        Self {
            version: 1,
            containers: Vec::new(),
        }
    }
}

pub(crate) struct InventoryPlugin;

impl Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<InventoryPollDeadline>::default(),
            DocumentPlugin::<CachedInventoryDocument>::new(DocumentStoreConfig {
                format: DocumentFormat::Json,
                pretty: false,
                trailing_newline: false,
                schema_version: Some(1),
                debounce: Duration::ZERO,
                periodic: None,
                max_bytes: MAX_CACHE_BYTES,
                recover_corrupt: false,
                skip_unchanged_writes: true,
                ..Default::default()
            }),
            UiIpcEventPlugin::<ContainerChangeOperationRequests>::default(),
            UiIpcEventPlugin::<(ContainerInspectRequest,)>::default(),
            InventoryControlPlugin,
            ContainerLogsPlugin,
        ))
        .configure_sets(
            Update,
            (InventorySet::Sync, InventorySet::Logs)
                .chain()
                .in_set(ContainerSet::Inventory),
        )
        .configure_sets(
            Update,
            (
                InventorySyncSet::Restore,
                InventorySyncSet::Begin,
                InventorySyncSet::Poll,
            )
                .chain()
                .after(DocumentStoreSet::Collect)
                .before(DocumentStoreSet::Sync)
                .in_set(InventorySet::Sync),
        )
        .add_systems(
            Update,
            (apply_cached, observe_cache_save)
                .chain()
                .in_set(InventorySyncSet::Restore),
        )
        .add_systems(Update, begin.in_set(InventorySyncSet::Begin))
        .add_systems(
            Update,
            (poll, ApplyDeferred).chain().in_set(InventorySyncSet::Poll),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InventorySet {
    Sync,
    Logs,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InventorySyncSet {
    Restore,
    Begin,
    Poll,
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
    task: Task<io::Result<Vec<DockerContainer>>>,
}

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

#[derive(QueryData)]
pub(crate) struct EntryRow {
    id: &'static Id,
    name: &'static Name,
    image: &'static Image,
    state: &'static State,
    compose: &'static Compose,
    ports: &'static Ports,
    parent: &'static ChildOf,
}

pub(crate) struct Catalog<'a, 'w, 's>(pub(crate) &'a Query<'w, 's, EntryRow, With<Entry>>);

impl Catalog<'_, '_, '_> {
    pub(crate) fn snapshot(&self, engine: Entity) -> Vec<ContainerEntry> {
        let mut rows = Vec::new();
        for row in self.0 {
            if row.parent.parent() != engine {
                continue;
            }
            let mut bindings = Vec::new();
            for port in &row.ports.0 {
                bindings.push(ContainerPort {
                    host: port.host,
                    guest: port.guest,
                    protocol: port.protocol.clone(),
                });
            }
            rows.push(ContainerEntry {
                id: row.id.0.clone(),
                name: row.name.as_str().to_string(),
                image: row.image.0.clone(),
                state: row.state.state.clone(),
                status: row.state.status.clone(),
                project: row.compose.project.clone(),
                service: row.compose.service.clone(),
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
            .any(|row| row.parent.parent() == engine && row.id.0 == id)
    }
}

#[derive(Component, Default)]
pub(crate) struct Output {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) error: String,
    pub(crate) ready: bool,
}

fn apply_cached(
    mut loaded: PopulatedMessageReader<DocumentLoaded<CachedInventoryDocument>>,
    caches: Query<&CachedInventoryDocument>,
    mut engines: Query<(Entity, &Settings, &mut Inventory, &mut NextPoll), With<EngineView>>,
    entries: Query<(Entity, &Id, &ChildOf), With<Entry>>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(cache) = caches.single() else {
        return;
    };
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for event in loaded.read() {
        for (entity, settings, mut inventory, mut next) in &mut engines {
            if PathBuf::from(InventoryCachePath(settings)) != event.path {
                continue;
            }
            next.0 = now;
            commands
                .entity(entity)
                .remove::<Deadline<InventoryPollDeadline>>();
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            match &event.result {
                Ok(()) if event.existed && !inventory.ready => {
                    inventory.ready = true;
                    inventory.error.clear();
                    let mut existing = HashMap::new();
                    for (entry, id, parent) in &entries {
                        if parent.parent() == entity {
                            existing.insert(id.0.clone(), entry);
                        }
                    }
                    for container in &cache.containers {
                        let data = (
                            Name::new(container.name.clone()),
                            Image(container.image.clone()),
                            State {
                                state: container.state.clone(),
                                status: container.status.clone(),
                            },
                            Compose {
                                project: container.project.clone(),
                                service: container.service.clone(),
                            },
                            Ports(container.ports.clone()),
                        );
                        match existing.remove(&container.id) {
                            Some(entry) => {
                                commands.entity(entry).insert(data);
                            }
                            None => {
                                commands.spawn((
                                    Entry,
                                    Id(container.id.clone()),
                                    ChildOf(entity),
                                    data,
                                ));
                            }
                        }
                    }
                    for entry in existing.into_values() {
                        commands.entity(entry).despawn();
                    }
                }
                Ok(()) => {}
                Err(error) => {
                    tracing::warn!(%error, "could not restore container inventory");
                }
            }
        }
    }
}

fn observe_cache_save(mut saved: PopulatedMessageReader<DocumentSaved<CachedInventoryDocument>>) {
    for event in saved.read() {
        if let Err(error) = &event.result {
            tracing::warn!(%error, "could not cache container inventory");
        }
    }
}

fn begin(
    mut engines: Populated<
        (
            Entity,
            &Settings,
            &Observed,
            &Revision,
            Option<&mut Inventory>,
            Option<&NextPoll>,
            Option<&SnapshotTask>,
        ),
        With<EngineView>,
    >,
    mut cache_configs: Query<&mut DocumentStoreConfig<CachedInventoryDocument>>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(mut cache_config) = cache_configs.single_mut() else {
        return;
    };
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, settings, observed, revision, inventory, next, task) in &mut engines {
        let (Some(mut inventory), Some(next)) = (inventory, next) else {
            commands
                .entity(entity)
                .insert((Inventory::default(), NextPoll(now)));
            let target = Some(PathBuf::from(InventoryCachePath(settings)));
            if cache_config.path != target {
                cache_config.path = target;
            }
            continue;
        };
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
    mut engines: Populated<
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
    mut caches: Query<&mut CachedInventoryDocument>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(mut cache) = caches.single_mut() else {
        return;
    };
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut inventory, mut next, mut task, revision) in &mut engines {
        let Some(result) = poll.poll(&mut task.task) else {
            continue;
        };
        commands.entity(entity).remove::<SnapshotTask>();
        if task.revision != *revision {
            next.0 = now;
            commands
                .entity(entity)
                .remove::<Deadline<InventoryPollDeadline>>();
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        let due = now + Duration::from_secs(2);
        next.0 = due;
        if clock.is_some() {
            commands
                .entity(entity)
                .insert(Deadline::<InventoryPollDeadline>::at(due));
        }
        let containers = match result {
            Ok(containers) => containers,
            Err(error) => {
                inventory.error = error.to_string();
                continue;
            }
        };
        inventory.ready = true;
        inventory.error.clear();
        inventory.revision = task.revision;
        let mut sanitized = containers.clone();
        for container in &mut sanitized {
            container.status.clear();
        }
        if cache.containers != sanitized {
            cache.version = 1;
            cache.containers = sanitized;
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

#[cfg(test)]
mod tests;
