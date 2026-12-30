use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{
    JobWake, Operation, OperationBundle, OperationPolicy, OperationRetained, OperationState,
};
use vmux_job::{
    CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin,
    WorkerTaskRunning, WorkerTaskSpawned,
};
use vmux_tool::io::{ReadFile, ReadFileOutcome};
use vmux_tool::storage::LegacyToolsMigration;
use vmux_tool::{McpResolveOutcome, PendingMcpResolve};

use super::{LayerKind, MCP_FILE_LIMIT, ResolvedServers, Stage};
use crate::mcp_config::{
    ConfigFile, LayerInput, ManagedServers, ResolvedServer, ResolvedWorkspaceRoot, TrustStore,
    WorkspaceRoot,
};
use crate::mcp_proxy::{McpEnvConfig, ProcessMcpEnv};

pub(super) struct ResolvePlugin;

impl Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| McpEnvConfig::from(ProcessMcpEnv));
        app.add_plugins(WorkerTaskPlugin::<WorkspaceRootOutcome>::default())
            .add_systems(Update, submit_workspace_root.in_set(JobSet::Submit))
            .add_systems(PostUpdate, cleanup_workspace_root.in_set(JobSet::Cleanup))
            .add_systems(
                Update,
                (start, workspace_ready, spawn_layer_reads, collect)
                    .chain()
                    .in_set(Stage::Resolve),
            );
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

#[derive(Component)]
struct WorkspaceReady {
    workspace: Option<WorkspaceRoot>,
    diagnostic: Option<String>,
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
struct ResolveWorkspaceRoot {
    config_dir: PathBuf,
    cwd: Option<PathBuf>,
}

#[derive(Component)]
struct WorkspaceRootOutcome(Result<(Option<WorkspaceRoot>, Option<String>), String>);

fn submit_workspace_root(
    pending: Query<
        (
            Entity,
            &ResolveWorkspaceRoot,
            &OperationState,
            Option<&OperationPolicy>,
            Has<vmux_ecs::OperationAdmitted>,
        ),
        (
            With<Operation>,
            Without<WorkerTaskRunning<WorkspaceRootOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<ResolveWorkspaceRoot>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = if cancel.is_canceled() {
                    Err("workspace root lookup canceled".into())
                } else {
                    let diagnostic = LegacyToolsMigration(&job.config_dir)
                        .migrate()
                        .err()
                        .map(|error| error.to_string());
                    Ok((
                        job.cwd
                            .as_deref()
                            .and_then(|cwd| ResolvedWorkspaceRoot::from(cwd).0),
                        diagnostic,
                    ))
                };
                WorkspaceRootOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<ResolveWorkspaceRoot>()
                .try_insert(OperationState::Running);
        }
    }
}

fn cleanup_workspace_root(
    requests: Query<(Entity, &OperationState), (With<Operation>, With<ResolveWorkspaceRoot>)>,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<ResolveWorkspaceRoot>();
        }
    }
}

#[derive(Component)]
struct ResolveStarted;

#[derive(Component)]
struct ResolveWorkspaceJob;

#[derive(Component)]
struct ResolveLayers {
    repo_root: Option<String>,
    diagnostics: Vec<String>,
}

#[derive(Component)]
struct LayerRead {
    kind: LayerKind,
    path: PathBuf,
}

#[derive(Component)]
struct LayerReadDone;

fn start(
    requests: Query<(Entity, &PendingMcpResolve), Without<ResolveStarted>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        commands.entity(entity).insert(ResolveStarted);
        commands.spawn((
            Name::new("MCP workspace lookup"),
            OperationBundle::named("tool.mcp.workspace").running(),
            OperationRetained,
            ChildOf(entity),
            ResolveWorkspaceJob,
            ResolveWorkspaceRoot {
                config_dir: request.config_dir.clone(),
                cwd: request.cwd.clone(),
            },
        ));
    }
}

fn workspace_ready(
    jobs: Query<
        (
            Entity,
            &ChildOf,
            Option<&WorkspaceRootOutcome>,
            Option<&WorkerTaskFailed<WorkspaceRootOutcome>>,
        ),
        (
            With<ResolveWorkspaceJob>,
            Or<(
                With<WorkspaceRootOutcome>,
                With<WorkerTaskFailed<WorkspaceRootOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (job, parent, outcome, failed) in &jobs {
        commands.entity(job).despawn();
        let (workspace, diagnostic) = match (outcome, failed) {
            (Some(WorkspaceRootOutcome(Ok((root, diagnostic)))), _) => {
                (root.clone(), diagnostic.clone())
            }
            (Some(WorkspaceRootOutcome(Err(error))), _) => (None, Some(error.clone())),
            (None, Some(failed)) => (None, Some(failed.error.to_string())),
            (None, None) => continue,
        };
        if let Ok(mut owner) = commands.get_entity(parent.parent()) {
            owner.insert(WorkspaceReady {
                workspace,
                diagnostic,
            });
        }
    }
}

fn spawn_layer_reads(
    requests: Query<(Entity, &PendingMcpResolve, &WorkspaceReady)>,
    mut commands: Commands,
) {
    for (entity, request, ready) in &requests {
        let mut paths = vec![(LayerKind::Global, request.config_dir.join("mcp.ron"))];
        if request.profile_dir != request.config_dir {
            paths.push((LayerKind::Profile, request.profile_dir.join("mcp.ron")));
        }
        paths.push((LayerKind::Trust, request.profile_dir.join("mcp-trust.ron")));
        let mut repo_root = None;
        if let Some(workspace) = &ready.workspace {
            repo_root = Some(workspace.primary_root.to_string_lossy().into_owned());
            paths.push((
                LayerKind::Project,
                workspace.checkout_root.join(".vmux").join("mcp.ron"),
            ));
            paths.push((
                LayerKind::PrimaryLocal,
                workspace.primary_root.join(".vmux").join("mcp.local.ron"),
            ));
            if workspace.checkout_root != workspace.primary_root {
                paths.push((
                    LayerKind::WorktreeLocal,
                    workspace.checkout_root.join(".vmux").join("mcp.local.ron"),
                ));
            }
        }
        let mut diagnostics = Vec::new();
        if let Some(diagnostic) = &ready.diagnostic {
            diagnostics.push(diagnostic.clone());
        }
        commands
            .entity(entity)
            .remove::<WorkspaceReady>()
            .insert(ResolveLayers {
                repo_root,
                diagnostics,
            });
        for (kind, path) in paths {
            commands.spawn((
                Name::new("MCP layer read"),
                OperationBundle::named("tool.mcp.read").running(),
                OperationRetained,
                ChildOf(entity),
                LayerRead {
                    kind,
                    path: path.clone(),
                },
                ReadFile {
                    path,
                    limit: MCP_FILE_LIMIT,
                },
            ));
        }
    }
}

fn collect(
    requests: Query<(Entity, &PendingMcpResolve, &ResolveLayers)>,
    reads: Query<
        (
            Entity,
            &ChildOf,
            &LayerRead,
            Option<&ReadFileOutcome>,
            Option<&WorkerTaskFailed<ReadFileOutcome>>,
        ),
        Without<LayerReadDone>,
    >,
    env: Res<McpEnvConfig>,
    mut commands: Commands,
) {
    for (entity, request, layers) in &requests {
        let mut children = Vec::new();
        let mut ready = true;
        for (child, parent, read, outcome, failed) in &reads {
            if parent.parent() != entity {
                continue;
            }
            if outcome.is_none() && failed.is_none() {
                ready = false;
                break;
            }
            children.push((child, read, outcome, failed));
        }
        if !ready {
            continue;
        }
        let mut input = LayerInput {
            repo_root: layers.repo_root.clone(),
            diagnostics: layers.diagnostics.clone(),
            ..Default::default()
        };
        for (child, read, outcome, failed) in children {
            let bytes = match (outcome, failed) {
                (Some(ReadFileOutcome(Ok(file))), _) => file.0.as_deref(),
                (Some(ReadFileOutcome(Err(error))), _) => {
                    input
                        .diagnostics
                        .push(format!("{}: {error}", read.path.display()));
                    None
                }
                (None, Some(failed)) => {
                    input
                        .diagnostics
                        .push(format!("{}: {}", read.path.display(), failed.error));
                    None
                }
                (None, None) => None,
            };
            if let Some(bytes) = bytes {
                match str::from_utf8(bytes) {
                    Ok(text) => match read.kind {
                        LayerKind::Trust => match TrustStore::parse(text) {
                            Ok(store) => input.trust = store,
                            Err(error) => input
                                .diagnostics
                                .push(format!("{}: {error}", read.path.display())),
                        },
                        other => match ConfigFile::parse(text) {
                            Ok(config) => match other {
                                LayerKind::Global => input.global = config,
                                LayerKind::Profile => input.profile = config,
                                LayerKind::Project => input.project = config,
                                LayerKind::PrimaryLocal => input.primary_local = config,
                                LayerKind::WorktreeLocal => input.worktree_local = config,
                                LayerKind::Trust => {}
                            },
                            Err(error) => input
                                .diagnostics
                                .push(format!("{}: {error}", read.path.display())),
                        },
                    },
                    Err(error) => input
                        .diagnostics
                        .push(format!("{}: {error}", read.path.display())),
                }
            }
            commands.entity(child).insert(LayerReadDone).despawn();
        }
        let (servers, managed) = if let Some(agent_id) = &request.agent_id {
            let env_map: BTreeMap<&str, &str> = request
                .env
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            let resolved = ManagedServers::from((&input, agent_id.as_str(), |variable: &str| {
                env_map
                    .get(variable)
                    .map(|value| (*value).to_string())
                    .or_else(|| env.vars.get(variable).cloned())
            }));
            (resolved.servers, resolved.managed)
        } else {
            (Vec::<ResolvedServer>::from(&input), Vec::new())
        };
        commands
            .entity(entity)
            .remove::<(PendingMcpResolve, ResolveStarted, ResolveLayers)>()
            .insert((
                ResolvedServers(servers),
                McpResolveOutcome {
                    managed,
                    diagnostics: input.diagnostics,
                    repo_root: input.repo_root,
                },
            ));
    }
}
