use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::protocol::ManagedMcpServer;
use vmux_job::JobSet;

use crate::ToolInventoryChanged;
use crate::io::ObservationIoPlugin;
use crate::mcp_config::{McpResolvedServer, McpServerOverride, McpWorkspaceRoot};

mod mutate;
mod resolve;

pub struct McpRegistryPlugin;

impl Plugin for McpRegistryPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ObservationIoPlugin>() {
            app.add_plugins(ObservationIoPlugin);
        }
        app.add_plugins((resolve::ResolvePlugin, mutate::MutatePlugin))
            .add_message::<ToolInventoryChanged>()
            .configure_sets(
                Update,
                (Stage::Resolve, Stage::Mutate)
                    .chain()
                    .before(JobSet::Submit),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    Resolve,
    Mutate,
}

#[derive(Component, Clone, Debug)]
pub struct McpResolveRequest {
    pub config_dir: PathBuf,
    pub profile_dir: PathBuf,
    pub cwd: Option<PathBuf>,
    pub agent_id: Option<String>,
    pub env: Vec<(String, String)>,
}

pub(super) struct McpResolveRequestOps<'a>(pub(super) &'a McpResolveRequest);

impl McpResolveRequestOps<'_> {
    pub(super) const FILE_LIMIT: usize = 1024 * 1024;

    fn layer_paths(
        &self,
        workspace: Option<&McpWorkspaceRoot>,
    ) -> (Option<String>, Vec<(LayerKind, PathBuf)>) {
        let mut paths = vec![
            (
                LayerKind::Legacy,
                self.0.config_dir.join("tools").join("tools.toml"),
            ),
            (LayerKind::Global, self.0.config_dir.join("mcp.ron")),
        ];
        if self.0.profile_dir != self.0.config_dir {
            paths.push((LayerKind::Profile, self.0.profile_dir.join("mcp.ron")));
        }
        paths.push((LayerKind::Trust, self.0.profile_dir.join("mcp-trust.ron")));
        let mut repo_root = None;
        if let Some(workspace) = workspace {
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
        (repo_root, paths)
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct McpResolveResult {
    pub servers: Vec<McpResolvedServer>,
    pub managed: Vec<ManagedMcpServer>,
    pub diagnostics: Vec<String>,
    pub repo_root: Option<String>,
}

#[derive(Component, Clone, Debug)]
pub struct McpSaveEntry {
    pub path: PathBuf,
    pub id: String,
    pub entry: McpServerOverride,
    pub summary: String,
}

#[derive(Component, Clone, Debug)]
pub struct McpDeleteEntry {
    pub path: PathBuf,
    pub id: String,
    pub summary: String,
    pub ignore_missing: bool,
}

#[derive(Component, Clone, Debug)]
pub struct McpApproveTrust {
    pub trust_path: PathBuf,
    pub repo_root: String,
    pub id: String,
    pub digest: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct McpMutationResult(pub Result<String, String>);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum LayerKind {
    Legacy,
    Global,
    Profile,
    Project,
    PrimaryLocal,
    WorktreeLocal,
    Trust,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::mcp_config::{McpAuthSpec, McpConfigScope, McpServerSpec};
    use std::time::{Duration, Instant};

    struct RegistryFixture {
        app: App,
        _dir: tempfile::TempDir,
        config_dir: PathBuf,
        profile_dir: PathBuf,
        primary: PathBuf,
        worktree: PathBuf,
    }

    impl RegistryFixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let config_dir = dir.path().join("config");
            let profile_dir = dir.path().join("profile");
            let primary = dir.path().join("repo");
            let worktree = primary.join(".worktrees/feature");
            let git_worktree = primary.join(".git/worktrees/feature");
            std::fs::create_dir_all(&git_worktree).unwrap();
            std::fs::create_dir_all(&worktree).unwrap();
            std::fs::write(
                worktree.join(".git"),
                format!("gitdir: {}\n", git_worktree.display()),
            )
            .unwrap();
            std::fs::write(git_worktree.join("commondir"), "../..\n").unwrap();
            let mut app = App::new();
            app.add_plugins((bevy_app::TaskPoolPlugin::default(), McpRegistryPlugin));
            Self {
                app,
                _dir: dir,
                config_dir,
                profile_dir,
                primary,
                worktree,
            }
        }

        fn drain<T: Component + Clone>(&mut self, entity: Entity) -> T {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                self.app.update();
                if let Some(value) = self.app.world().get::<T>(entity).cloned() {
                    return value;
                }
                assert!(Instant::now() < deadline, "MCP registry task did not drain");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn registry_saves_resolves_and_trusts_project_mcp_servers_across_worktrees() {
        let mut fixture = RegistryFixture::new();
        let save_global = fixture
            .app
            .world_mut()
            .spawn(McpSaveEntry {
                path: fixture.config_dir.join("mcp.ron"),
                id: "linear-mistral".into(),
                entry: McpServerOverride::Define(McpServerSpec::Http {
                    url: "https://mcp.linear.app/mcp".into(),
                    headers: BTreeMap::new(),
                    header_env: BTreeMap::new(),
                    bearer_token_env_var: Some("MISTRAL_LINEAR".into()),
                    auth: McpAuthSpec::None,
                    enabled: true,
                    agents: Vec::new(),
                    disclosure: crate::McpDisclosure::Compact,
                }),
                summary: "saved linear-mistral".into(),
            })
            .id();
        assert!(fixture.drain::<McpMutationResult>(save_global).0.is_ok());

        let save_project = fixture
            .app
            .world_mut()
            .spawn(McpSaveEntry {
                path: fixture.worktree.join(".vmux/mcp.ron"),
                id: "repo-server".into(),
                entry: McpServerOverride::Define(McpServerSpec::Stdio {
                    command: "npx".into(),
                    args: vec!["-y".into(), "repo-mcp".into()],
                    env: BTreeMap::new(),
                    cwd: None,
                    enabled: true,
                    agents: Vec::new(),
                    disclosure: crate::McpDisclosure::Compact,
                }),
                summary: "saved repo-server".into(),
            })
            .id();
        assert!(fixture.drain::<McpMutationResult>(save_project).0.is_ok());

        let save_local = fixture
            .app
            .world_mut()
            .spawn(McpSaveEntry {
                path: fixture.primary.join(".vmux/mcp.local.ron"),
                id: "linear-mistral".into(),
                entry: McpServerOverride::Disable,
                summary: "disabled linear-mistral".into(),
            })
            .id();
        assert!(fixture.drain::<McpMutationResult>(save_local).0.is_ok());

        let resolve_entity = fixture
            .app
            .world_mut()
            .spawn(McpResolveRequest {
                config_dir: fixture.config_dir.clone(),
                profile_dir: fixture.profile_dir.clone(),
                cwd: Some(fixture.worktree.clone()),
                agent_id: Some("claude-acp".into()),
                env: vec![("MISTRAL_LINEAR".into(), "secret".into())],
            })
            .id();
        let resolved = fixture.drain::<McpResolveResult>(resolve_entity);
        assert!(resolved.managed.is_empty());
        let repo_server = resolved
            .servers
            .iter()
            .find(|server| server.id == "repo-server")
            .unwrap();
        assert_eq!(repo_server.source, McpConfigScope::Project);
        assert!(!repo_server.trusted);
        let linear = resolved
            .servers
            .iter()
            .find(|server| server.id == "linear-mistral")
            .unwrap();
        assert!(!linear.enabled);
        assert_eq!(linear.source, McpConfigScope::ProjectLocal);

        let trust_entity = fixture
            .app
            .world_mut()
            .spawn(McpApproveTrust {
                trust_path: fixture.profile_dir.join("mcp-trust.ron"),
                repo_root: repo_server.repo_root.clone().unwrap(),
                id: "repo-server".into(),
                digest: repo_server.digest.clone().unwrap(),
            })
            .id();
        assert!(fixture.drain::<McpMutationResult>(trust_entity).0.is_ok());

        let resolve_after = fixture
            .app
            .world_mut()
            .spawn(McpResolveRequest {
                config_dir: fixture.config_dir.clone(),
                profile_dir: fixture.profile_dir.clone(),
                cwd: Some(fixture.worktree.clone()),
                agent_id: Some("claude-acp".into()),
                env: Vec::new(),
            })
            .id();
        let after = fixture.drain::<McpResolveResult>(resolve_after);
        assert_eq!(after.managed.len(), 1);
        assert_eq!(after.managed[0].name, "repo-server");
    }
}
