use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationRetained};
use vmux_job::{CancelToken, Job, JobPlugin, JobRequest, JobResult};
use vmux_tool::io::ReadFile;
use vmux_tool::{McpResolveRequest, McpResolveResult};

use super::{LayerKind, MCP_FILE_LIMIT, McpResolvedServers, Stage};
use crate::mcp_config::{McpConfigFile, McpLayerInput, McpTrustStore, McpWorkspaceRoot};

pub(super) struct ResolvePlugin;

impl Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<ResolveWorkspaceRoot>::default())
            .add_systems(
                Update,
                (start, workspace_resolved, spawn_layer_reads, collect)
                    .chain()
                    .in_set(Stage::Resolve),
            );
    }
}

#[derive(Component)]
struct WorkspaceReady {
    workspace: Option<McpWorkspaceRoot>,
    diagnostic: Option<String>,
}

#[derive(Clone)]
struct ResolveWorkspaceRoot {
    config_dir: PathBuf,
    cwd: Option<PathBuf>,
}

impl Job for ResolveWorkspaceRoot {
    type Output = Result<(Option<McpWorkspaceRoot>, Option<String>), String>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("workspace root lookup canceled".into());
        }
        let diagnostic =
            vmux_tool::storage::LegacyToolsMigration::migrate_config_dir(&self.config_dir)
                .err()
                .map(|error| error.to_string());
        Ok((
            self.cwd.as_deref().and_then(McpWorkspaceRoot::resolve),
            diagnostic,
        ))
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
            Operation::bundle("tool.mcp.workspace").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            ResolveWorkspaceJob,
            JobRequest(ResolveWorkspaceRoot {
                config_dir: request.config_dir.clone(),
                cwd: request.cwd.clone(),
            }),
        ));
    }
}

fn workspace_resolved(
    jobs: Query<(Entity, &ChildOf, &JobResult<ResolveWorkspaceRoot>), With<ResolveWorkspaceJob>>,
    mut commands: Commands,
) {
    for (job, parent, result) in &jobs {
        commands.entity(job).despawn();
        let (workspace, diagnostic) = match &result.0 {
            Ok(Ok((root, diagnostic))) => (root.clone(), diagnostic.clone()),
            Ok(Err(error)) | Err(error) => (None, Some(error.clone())),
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
                Operation::bundle("tool.mcp.read").unwrap().running(),
                OperationRetained,
                ChildOf(entity),
                LayerRead {
                    kind,
                    path: path.clone(),
                },
                JobRequest(ReadFile {
                    path,
                    limit: MCP_FILE_LIMIT,
                }),
            ));
        }
    }
}

fn collect(
    requests: Query<(Entity, &McpResolveRequest, &ResolveLayers)>,
    reads: Query<
        (Entity, &ChildOf, &LayerRead, Option<&JobResult<ReadFile>>),
        Without<LayerReadDone>,
    >,
    mut commands: Commands,
) {
    for (entity, request, layers) in &requests {
        let mut children = Vec::new();
        let mut ready = true;
        for (child, parent, read, result) in &reads {
            if parent.parent() != entity {
                continue;
            }
            if result.is_none() {
                ready = false;
                break;
            }
            children.push((child, read, result.unwrap()));
        }
        if !ready {
            continue;
        }
        let mut input = McpLayerInput {
            repo_root: layers.repo_root.clone(),
            diagnostics: layers.diagnostics.clone(),
            ..Default::default()
        };
        for (child, read, result) in children {
            let bytes = match &result.0 {
                Ok(Ok(file)) => file.0.as_deref(),
                Ok(Err(error)) | Err(error) => {
                    input
                        .diagnostics
                        .push(format!("{}: {error}", read.path.display()));
                    None
                }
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
