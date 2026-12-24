use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_artifact::http::{Get, GetOutcome};
use vmux_ecs::profile::{ActiveProfile, ProfileDirectories, ProfilePaths};
use vmux_ecs::{
    DomainSet, Operation, OperationRetained, OperationState, OperationTarget, PipelinePlugin,
};
use vmux_job::BlockingTaskFailed;
use vmux_tool::io::{ReadFile, ReadFileOutcome, WriteFile, WriteFileOutcome};

use super::registry::{Registry, RegistryAgent};
use crate::policy::{AcpRegistryPolicy, PolicyLoaded};

pub(in crate::host) struct RegistryPlugin;

impl Plugin for RegistryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<RefreshRequest>()
            .add_systems(PostUpdate, wake)
            .add_systems(PostUpdate, restart.after(vmux_job::JobSet::Cleanup))
            .add_systems(Startup, spawn.after(PolicyLoaded))
            .add_systems(
                Update,
                (request, retire, start, downloaded, cached, written, publish)
                    .chain()
                    .after(DomainSet::Command)
                    .after(vmux_ecs::ToolOperationSet::Observe)
                    .before(vmux_job::JobSet::Submit),
            );
    }
}

#[derive(Message)]
pub(crate) struct RefreshRequest;

#[derive(Component)]
pub(crate) struct Catalog {
    pub(crate) revision: u64,
    pub(crate) ready: bool,
    pub(crate) loading: bool,
    requested: bool,
}

impl Catalog {
    pub(in crate::host::acp) fn new() -> Self {
        Self {
            revision: 0,
            ready: false,
            loading: false,
            requested: true,
        }
    }
}

#[derive(Component)]
pub(in crate::host::acp) struct Source {
    pub(in crate::host::acp) url: String,
    pub(in crate::host::acp) cache: PathBuf,
    pub(in crate::host::acp) profile: Option<Entity>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Downloading;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Reading;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Writing;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Received(Option<Vec<u8>>);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Restart;

fn restart(requests: Query<Entity, With<Restart>>, mut commands: Commands) {
    for entity in &requests {
        commands.entity(entity).remove::<Restart>();
    }
}

fn wake(catalogs: Query<Entity, Changed<Catalog>>, wake: Option<Res<vmux_ecs::JobWake>>) {
    if !catalogs.is_empty()
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}

fn spawn(existing: Query<Entity, With<Catalog>>, mut commands: Commands) {
    if !existing.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("ACP registry"),
        Catalog::new(),
        Operation::bundle("acp.registry").unwrap(),
        OperationRetained,
    ));
}

fn request(mut requests: MessageReader<RefreshRequest>, mut catalogs: Query<&mut Catalog>) {
    if requests.read().next().is_none() {
        return;
    }
    for mut catalog in &mut catalogs {
        if !catalog.loading {
            catalog.requested = true;
        }
    }
}

fn retire(
    mut catalogs: Query<(Entity, &mut Catalog, &Source, &mut OperationState)>,
    profiles: Query<(Entity, &ProfileDirectories), With<ActiveProfile>>,
    policies: Query<&AcpRegistryPolicy>,
    native: Query<&OperationTarget>,
    mut commands: Commands,
) {
    let profile = profiles.single().ok();
    let cache = profile
        .map(|(_, paths)| paths.0.agents())
        .unwrap_or_else(|| ProfilePaths::current().agents())
        .join("registry.json");
    let url = policies.single().ok().map(|policy| policy.url.as_str());
    for (entity, mut catalog, source, mut state) in &mut catalogs {
        if source.cache == cache
            && source.profile == profile.map(|(entity, _)| entity)
            && url == Some(source.url.as_str())
        {
            continue;
        }
        *state = OperationState::Canceled;
        if native.iter().any(|target| target.entity() == entity) {
            continue;
        }
        catalog.loading = false;
        catalog.ready = false;
        catalog.requested = true;
        commands
            .entity(entity)
            .remove::<(Source, Downloading, Reading, Writing, Received)>()
            .insert(Restart);
    }
}

fn start(
    mut catalogs: Query<
        (Entity, &mut Catalog),
        (
            Without<Restart>,
            Without<Downloading>,
            Without<Reading>,
            Without<Writing>,
            Without<Received>,
        ),
    >,
    policies: Query<&AcpRegistryPolicy>,
    profiles: Query<(Entity, &ProfileDirectories), With<ActiveProfile>>,
    focused_space: vmux_layout::space::FocusedSpace,
    spaces: vmux_space::SpaceConfigRead,
    mut commands: Commands,
) {
    let Ok(policy) = policies.single() else {
        return;
    };
    let profile = profiles.single().ok();
    let cache = profile
        .map(|(_, paths)| paths.0.agents())
        .unwrap_or_else(|| ProfilePaths::current().agents())
        .join("registry.json");
    let persisted_offline = focused_space
        .id()
        .and_then(|id| spaces.space(id))
        .is_some_and(|overrides| overrides.offline_only);
    let offline_only = focused_space.offline_only() || persisted_offline;
    for (entity, mut catalog) in &mut catalogs {
        if !catalog.requested || catalog.loading {
            continue;
        }
        catalog.loading = true;
        catalog.requested = false;
        let source = Source {
            url: policy.url.clone(),
            cache: cache.clone(),
            profile: profile.map(|(entity, _)| entity),
        };
        if offline_only {
            commands.entity(entity).insert((
                OperationState::Running,
                Reading,
                source,
                ReadFile {
                    path: cache.clone(),
                    limit: 8 * 1024 * 1024,
                },
            ));
        } else {
            commands.entity(entity).insert((
                OperationState::Running,
                Downloading,
                source,
                Get {
                    url: policy.url.clone(),
                    limit: 8 * 1024 * 1024,
                    authorization: None,
                },
            ));
        }
    }
}

type DownloadedCatalogs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Source,
        &'static OperationState,
        Option<&'static GetOutcome>,
        Option<&'static BlockingTaskFailed<GetOutcome>>,
    ),
    (
        With<Downloading>,
        Or<(With<GetOutcome>, With<BlockingTaskFailed<GetOutcome>>)>,
    ),
>;

fn downloaded(requests: DownloadedCatalogs<'_, '_>, mut commands: Commands) {
    for (entity, source, state, outcome, _failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Downloading, GetOutcome, BlockingTaskFailed<GetOutcome>)>();
        let bytes = match outcome {
            Some(GetOutcome(Ok(bytes))) => bytes.0.as_ref(),
            _ => None,
        };
        if let Some(bytes) = bytes
            && std::str::from_utf8(bytes)
                .ok()
                .and_then(|text| text.parse::<Registry>().ok())
                .is_some()
        {
            commands.entity(entity).insert((
                Received(Some(bytes.clone())),
                Writing,
                WriteFile {
                    path: source.cache.clone(),
                    bytes: bytes.clone(),
                },
            ));
        } else {
            commands.entity(entity).insert((
                Reading,
                ReadFile {
                    path: source.cache.clone(),
                    limit: 8 * 1024 * 1024,
                },
            ));
        }
    }
}

type CachedCatalogs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static OperationState,
        Option<&'static ReadFileOutcome>,
        Option<&'static BlockingTaskFailed<ReadFileOutcome>>,
    ),
    (
        With<Reading>,
        Or<(
            With<ReadFileOutcome>,
            With<BlockingTaskFailed<ReadFileOutcome>>,
        )>,
    ),
>;

fn cached(requests: CachedCatalogs<'_, '_>, mut commands: Commands) {
    for (entity, state, outcome, _failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let bytes = match outcome {
            Some(ReadFileOutcome(Ok(bytes))) => bytes
                .0
                .as_ref()
                .filter(|bytes| {
                    std::str::from_utf8(bytes)
                        .ok()
                        .and_then(|text| text.parse::<Registry>().ok())
                        .is_some()
                })
                .cloned(),
            _ => None,
        };
        commands
            .entity(entity)
            .remove::<(
                Reading,
                ReadFileOutcome,
                BlockingTaskFailed<ReadFileOutcome>,
            )>()
            .insert(Received(bytes));
    }
}

type WrittenCatalogs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static OperationState,
        Option<&'static WriteFileOutcome>,
        Option<&'static BlockingTaskFailed<WriteFileOutcome>>,
    ),
    (
        With<Writing>,
        Or<(
            With<WriteFileOutcome>,
            With<BlockingTaskFailed<WriteFileOutcome>>,
        )>,
    ),
>;

fn written(requests: WrittenCatalogs<'_, '_>, mut commands: Commands) {
    for (entity, state, outcome, failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(WriteFileOutcome(Err(error))) = outcome {
            tracing::warn!("ACP registry cache write failed: {error}");
        } else if let Some(failed) = failed {
            tracing::warn!("ACP registry cache write failed: {}", failed.error);
        }
        commands.entity(entity).remove::<(
            Writing,
            WriteFileOutcome,
            BlockingTaskFailed<WriteFileOutcome>,
        )>();
    }
}

fn publish(
    mut catalogs: Query<
        (Entity, &mut Catalog, &Received, &OperationState),
        (Without<Reading>, Without<Writing>),
    >,
    current: Query<(Entity, &RegistryAgent, Option<&ChildOf>)>,
    mut commands: Commands,
) {
    for (entity, mut catalog, received, state) in &mut catalogs {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(bytes) = &received.0 {
            let Ok(text) = std::str::from_utf8(bytes) else {
                continue;
            };
            let Ok(registry) = text.parse::<Registry>() else {
                continue;
            };
            let mut existing = HashMap::new();
            for (agent, definition, parent) in &current {
                if parent.is_none_or(|parent| parent.parent() == entity) {
                    existing.insert(definition.id.clone(), agent);
                }
            }
            for agent in registry.agents {
                let name = Name::new(format!("ACP agent {}", agent.id));
                if let Some(existing) = existing.remove(&agent.id) {
                    commands
                        .entity(existing)
                        .insert((name, agent, ChildOf(entity)));
                } else {
                    commands.spawn((name, agent, ChildOf(entity)));
                }
            }
            for (_, old) in existing {
                commands.entity(old).despawn();
            }
        }
        catalog.revision = catalog.revision.wrapping_add(1);
        catalog.loading = false;
        catalog.ready = true;
        commands
            .entity(entity)
            .remove::<Received>()
            .insert(OperationState::Succeeded);
    }
}

#[cfg(test)]
mod tests;
