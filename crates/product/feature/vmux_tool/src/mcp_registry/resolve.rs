use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationRetained};
use vmux_job::{BlockingCancellation, Job, JobPlugin, JobRequest, JobResult};

use super::{LayerKind, McpResolveRequest, McpResolveResult, Stage};
use crate::io::ReadFile;
use crate::mcp_config::{McpConfigFile, McpLayerInput, McpTrustStore, McpWorkspaceRoot};

pub(super) struct ResolvePlugin;

impl Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<JobPlugin<ResolveWorkspaceRoot>>() {
            app.add_plugins(JobPlugin::<ResolveWorkspaceRoot>::default());
        }
        app.add_systems(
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

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("workspace root lookup canceled".into());
        }
        let diagnostic =
            crate::driver::storage::LegacyToolsMigration::migrate_config_dir(&self.config_dir)
                .err();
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

struct LayerReadOps<'a>(&'a LayerRead);

impl LayerReadOps<'_> {
    fn decode_into(&self, result: &JobResult<ReadFile>, input: &mut McpLayerInput) {
        let bytes = match &result.0 {
            Ok(Ok(file)) => match &file.0 {
                Some(bytes) => bytes,
                None => return,
            },
            Ok(Err(error)) | Err(error) => {
                input
                    .diagnostics
                    .push(format!("{}: {error}", self.0.path.display()));
                return;
            }
        };
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => {
                input
                    .diagnostics
                    .push(format!("{}: {error}", self.0.path.display()));
                return;
            }
        };
        self.parse_text(text, &self.0.path, input);
    }

    fn parse_text(&self, text: &str, path: &Path, input: &mut McpLayerInput) {
        match self.0.kind {
            LayerKind::Trust => match McpTrustStore::parse(text) {
                Ok(store) => input.trust = store,
                Err(error) => input
                    .diagnostics
                    .push(format!("{}: {error}", path.display())),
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
                    .push(format!("{}: {error}", path.display())),
            },
        }
    }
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
        let (repo_root, paths) =
            super::McpResolveRequestOps(request).layer_paths(ready.workspace.as_ref());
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
                    limit: super::McpResolveRequestOps::FILE_LIMIT,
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
            LayerReadOps(read).decode_into(result, &mut input);
            commands.entity(child).insert(LayerReadDone).despawn();
        }
        let (servers, managed) = if let Some(agent_id) = &request.agent_id {
            let env_map: BTreeMap<&str, &str> = request
                .env
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            crate::mcp_config::McpLayerInputOps(&input).resolve_managed(agent_id, |variable| {
                env_map
                    .get(variable)
                    .map(|value| (*value).to_string())
                    .or_else(|| std::env::var(variable).ok())
            })
        } else {
            (
                crate::mcp_config::McpLayerInputOps(&input).resolve(),
                Vec::new(),
            )
        };
        commands
            .entity(entity)
            .remove::<(McpResolveRequest, ResolveStarted, ResolveLayers)>()
            .insert(McpResolveResult {
                servers,
                managed,
                diagnostics: input.diagnostics,
                repo_root: input.repo_root,
            });
    }
}
