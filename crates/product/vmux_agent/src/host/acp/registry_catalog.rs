use std::collections::HashMap;
use std::path::PathBuf;
use std::str;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_contract::layout::space::FocusedSpace;
use vmux_contract::space::{SpaceKey, SpaceWorkspaces};
use vmux_ecs::{
    DomainSet, OperationBundle, OperationRetained, OperationState, OperationTarget, PipelinePlugin,
};
use vmux_job::WorkerTaskFailed;
use vmux_manifest::manifest::{FeatureManifest, FeatureManifestOwner, ParsedManifestSection};
use vmux_os::installer::http::{Get, GetOutcome};
use vmux_profile::{ActiveProfile, Paths, ProfileDirectories};
use vmux_store::{
    DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentReloadRequest,
    DocumentSaved, DocumentStoreConfig, DocumentStoreSet,
};

use super::registry::{Registry, RegistryAgent};
use crate::policy::{AcpRegistryPolicy, AgentPolicies, PolicyLoaded};

const MAX_REGISTRY_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Component, Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
struct CachedRegistryDocument(Registry);

pub(in crate::host) struct RegistryPlugin;

impl Plugin for RegistryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            DocumentPlugin::<CachedRegistryDocument>::new(DocumentStoreConfig {
                format: DocumentFormat::Json,
                pretty: false,
                trailing_newline: false,
                max_bytes: MAX_REGISTRY_BYTES,
                recover_corrupt: false,
                auto_load: false,
                auto_save_on_change: false,
                ..Default::default()
            }),
        ))
        .add_message::<RefreshRequest>()
        .add_systems(PostUpdate, wake)
        .add_systems(PostUpdate, restart.after(vmux_job::JobSet::Cleanup))
        .configure_sets(Startup, PolicyLoaded)
        .add_systems(Startup, load_policy.in_set(PolicyLoaded))
        .add_systems(Startup, spawn.after(PolicyLoaded))
        .configure_sets(
            Update,
            (Phase::Prepare, Phase::Finish)
                .chain()
                .after(DocumentStoreSet::Collect)
                .before(DocumentStoreSet::Sync)
                .after(DomainSet::Command)
                .after(vmux_ecs::ToolOperationSet::Observe)
                .before(vmux_job::JobSet::Submit),
        )
        .add_systems(
            Update,
            (request, retire, start).chain().in_set(Phase::Prepare),
        )
        .add_systems(
            Update,
            (downloaded, cached, written, publish)
                .chain()
                .in_set(Phase::Finish),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Prepare,
    Finish,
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

impl Default for Catalog {
    fn default() -> Self {
        Self {
            revision: 0,
            ready: false,
            loading: false,
            requested: true,
        }
    }
}

#[cfg(test)]
impl Catalog {
    pub(in crate::host::acp) fn new() -> Self {
        Self::default()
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
struct Received(Option<Registry>);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Restart;

fn restart(requests: Populated<Entity, With<Restart>>, mut commands: Commands) {
    for entity in &requests {
        commands.entity(entity).remove::<Restart>();
    }
}

fn wake(_catalogs: Populated<Entity, Changed<Catalog>>, wake: Option<Res<vmux_ecs::JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn spawn(existing: Query<Entity, With<Catalog>>, mut commands: Commands) {
    if !existing.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("ACP registry"),
        Catalog::default(),
        OperationBundle::named("acp.registry"),
        OperationRetained,
    ));
}

fn request(
    mut requests: PopulatedMessageReader<RefreshRequest>,
    mut catalogs: Query<&mut Catalog>,
) {
    requests.clear();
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
        .map(|(_, paths)| paths.0.data.join("agents"))
        .unwrap_or_else(|| Paths::from(()).data.join("agents"))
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
    focused_space: FocusedSpace,
    space_workspaces: Query<&SpaceWorkspaces>,
    mut cache_configs: Query<&mut DocumentStoreConfig<CachedRegistryDocument>>,
    mut reload: MessageWriter<DocumentReloadRequest<CachedRegistryDocument>>,
    mut commands: Commands,
) {
    let Ok(policy) = policies.single() else {
        return;
    };
    let Ok(mut cache_config) = cache_configs.single_mut() else {
        return;
    };
    let profile = profiles.single().ok();
    let cache = profile
        .map(|(_, paths)| paths.0.data.join("agents"))
        .unwrap_or_else(|| Paths::from(()).data.join("agents"))
        .join("registry.json");
    let persisted_offline = focused_space
        .id()
        .and_then(|id| {
            space_workspaces.iter().next().and_then(|config| {
                SpaceKey::try_from((&SpaceKey(id.to_string()), &config.spaces))
                    .ok()
                    .and_then(|key| config.spaces.get(&key.0))
            })
        })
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
            cache_config.path = Some(cache.clone());
            reload.write(DocumentReloadRequest::default());
            commands
                .entity(entity)
                .insert((OperationState::Running, Reading, source));
        } else {
            commands.entity(entity).insert((
                OperationState::Running,
                Downloading,
                source,
                Get {
                    url: policy.url.clone(),
                    limit: MAX_REGISTRY_BYTES as usize,
                    authorization: None,
                },
            ));
        }
    }
}

fn downloaded(
    requests: Populated<
        (
            Entity,
            &Source,
            &OperationState,
            Option<&GetOutcome>,
            Option<&WorkerTaskFailed<GetOutcome>>,
        ),
        (
            With<Downloading>,
            Or<(With<GetOutcome>, With<WorkerTaskFailed<GetOutcome>>)>,
        ),
    >,
    mut cache_docs: Query<(
        &mut DocumentStoreConfig<CachedRegistryDocument>,
        &mut CachedRegistryDocument,
    )>,
    mut flush: MessageWriter<DocumentFlushRequest<CachedRegistryDocument>>,
    mut reload: MessageWriter<DocumentReloadRequest<CachedRegistryDocument>>,
    mut commands: Commands,
) {
    let Ok((mut cache_config, mut cache_doc)) = cache_docs.single_mut() else {
        return;
    };
    for (entity, source, state, outcome, _failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Downloading, GetOutcome, WorkerTaskFailed<GetOutcome>)>();
        let registry = match outcome {
            Some(GetOutcome(Ok(bytes))) => bytes
                .0
                .as_deref()
                .and_then(|raw| str::from_utf8(raw).ok())
                .and_then(|text| text.parse::<Registry>().ok()),
            _ => None,
        };
        cache_config.path = Some(source.cache.clone());
        if let Some(registry) = registry {
            cache_doc.0 = registry.clone();
            flush.write(DocumentFlushRequest::default());
            commands
                .entity(entity)
                .insert((Received(Some(registry)), Writing));
        } else {
            reload.write(DocumentReloadRequest::default());
            commands.entity(entity).insert(Reading);
        }
    }
}

fn cached(
    mut loaded: PopulatedMessageReader<DocumentLoaded<CachedRegistryDocument>>,
    cache_docs: Query<&CachedRegistryDocument>,
    requests: Query<(Entity, &Source, &OperationState), With<Reading>>,
    mut commands: Commands,
) {
    let Ok(cache_doc) = cache_docs.single() else {
        return;
    };
    for event in loaded.read() {
        for (entity, source, state) in &requests {
            if *state != OperationState::Running || source.cache != event.path {
                continue;
            }
            let registry =
                matches!(&event.result, Ok(()) if event.existed).then(|| cache_doc.0.clone());
            commands
                .entity(entity)
                .remove::<Reading>()
                .insert(Received(registry));
        }
    }
}

fn written(
    mut saved: PopulatedMessageReader<DocumentSaved<CachedRegistryDocument>>,
    requests: Query<(Entity, &Source, &OperationState), With<Writing>>,
    mut commands: Commands,
) {
    for event in saved.read() {
        if let Err(error) = &event.result {
            tracing::warn!("ACP registry cache write failed: {error}");
        }
        for (entity, source, state) in &requests {
            if *state != OperationState::Running || source.cache != event.path {
                continue;
            }
            commands.entity(entity).remove::<Writing>();
        }
    }
}

fn publish(
    mut catalogs: Populated<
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
        if let Some(registry) = &received.0 {
            let mut existing = HashMap::new();
            for (agent, definition, parent) in &current {
                if parent.is_none_or(|parent| parent.parent() == entity) {
                    existing.insert(definition.id.clone(), agent);
                }
            }
            for agent in &registry.agents {
                let name = Name::new(format!("ACP agent {}", agent.id));
                if let Some(existing) = existing.remove(&agent.id) {
                    commands
                        .entity(existing)
                        .insert((name, agent.clone(), ChildOf(entity)));
                } else {
                    commands.spawn((name, agent.clone(), ChildOf(entity)));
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

fn load_policy(
    manifests: Populated<
        (Entity, &FeatureManifest),
        (
            Added<FeatureManifest>,
            With<FeatureManifestOwner<crate::Feature>>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, manifest) in &manifests {
        let Ok(ParsedManifestSection(policies)) =
            ParsedManifestSection::<AgentPolicies>::try_from(&manifest.policies)
        else {
            tracing::error!("agent feature manifest contains invalid policies");
            continue;
        };
        let mut entity = commands.entity(entity);
        if let Some(policies) = policies {
            entity.insert((policies.acp_registry, policies.acp_workspace));
        }
    }
}

#[cfg(test)]
mod tests;
