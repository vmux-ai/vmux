use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{
    JobWake, Operation, OperationBundle, OperationPolicy, OperationRetained, OperationState,
};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
};
use vmux_tool::io::{ReadFile, ReadFileOutcome};
use vmux_tool::{McpResolveRequest, McpResolveResult};

use super::{LayerKind, MCP_FILE_LIMIT, McpResolvedServers, Stage};
use crate::mcp_config::{McpConfigFile, McpLayerInput, McpTrustStore, McpWorkspaceRoot};

pub(super) struct ResolvePlugin;

impl Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<WorkspaceRootOutcome>::default())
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
    workspace: Option<McpWorkspaceRoot>,
    diagnostic: Option<String>,
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
struct ResolveWorkspaceRoot {
    config_dir: PathBuf,
    cwd: Option<PathBuf>,
}

#[derive(Component)]
struct WorkspaceRootOutcome(Result<(Option<McpWorkspaceRoot>, Option<String>), String>);

type PendingWorkspaceRoots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ResolveWorkspaceRoot,
        &'static OperationState,
        Option<&'static OperationPolicy>,
        Has<vmux_ecs::OperationAdmitted>,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<WorkspaceRootOutcome>>,
    ),
>;

fn submit_workspace_root(
    pending: PendingWorkspaceRoots<'_, '_>,
    mut submit: BlockingSubmit,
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
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = if cancel.is_canceled() {
                Err("workspace root lookup canceled".into())
            } else {
                let diagnostic =
                    vmux_tool::storage::LegacyToolsMigration::migrate_config_dir(&job.config_dir)
                        .err()
                        .map(|error| error.to_string());
                Ok((
                    job.cwd.as_deref().and_then(McpWorkspaceRoot::resolve),
                    diagnostic,
                ))
            };
            WorkspaceRootOutcome(result)
        }) {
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
    requests: Query<(Entity, &McpResolveRequest), Without<ResolveStarted>>,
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

type CompletedWorkspaceJobs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        Option<&'static WorkspaceRootOutcome>,
        Option<&'static BlockingTaskFailed<WorkspaceRootOutcome>>,
    ),
    (
        With<ResolveWorkspaceJob>,
        Or<(
            With<WorkspaceRootOutcome>,
            With<BlockingTaskFailed<WorkspaceRootOutcome>>,
        )>,
    ),
>;

fn workspace_ready(jobs: CompletedWorkspaceJobs<'_, '_>, mut commands: Commands) {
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
    requests: Query<(Entity, &McpResolveRequest, &WorkspaceReady)>,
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

type PendingLayerReads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static LayerRead,
        Option<&'static ReadFileOutcome>,
        Option<&'static BlockingTaskFailed<ReadFileOutcome>>,
    ),
    Without<LayerReadDone>,
>;

fn collect(
    requests: Query<(Entity, &McpResolveRequest, &ResolveLayers)>,
    reads: PendingLayerReads<'_, '_>,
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
        let mut input = McpLayerInput {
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
                match std::str::from_utf8(bytes) {
                    Ok(text) => match read.kind {
                        LayerKind::Trust => match McpTrustStore::parse(text) {
                            Ok(store) => input.trust = store,
                            Err(error) => input
                                .diagnostics
                                .push(format!("{}: {error}", read.path.display())),
                        },
                        other => match McpConfigFile::parse(text) {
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
            input.resolve_managed(agent_id, |variable| {
                env_map
                    .get(variable)
                    .map(|value| (*value).to_string())
                    .or_else(|| std::env::var(variable).ok())
            })
        } else {
            (input.resolve(), Vec::new())
        };
        commands
            .entity(entity)
            .remove::<(McpResolveRequest, ResolveStarted, ResolveLayers)>()
            .insert((
                McpResolvedServers(servers),
                McpResolveResult {
                    managed,
                    diagnostics: input.diagnostics,
                    repo_root: input.repo_root,
                },
            ));
    }
}
