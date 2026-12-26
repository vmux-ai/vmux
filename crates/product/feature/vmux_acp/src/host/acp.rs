use std::path::PathBuf;

use crate::AcpAgentConfig;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::ProcessAnchor;
use vmux_ecs::service::ServiceRequest;
use vmux_tool::ToolProviderBinding;

use self::environment::AcpEnvironment;
pub(super) use config::ConfigPlugin;

mod config;
pub(super) mod config_projection;
pub(in crate::host) mod environment;
mod install;
pub(super) mod installed;
pub(super) mod installed_launch;
mod installer;
mod inventory;
mod mcp;
mod package;
pub mod registry;
mod registry_catalog;
pub(super) mod registry_target;
mod tool;

pub(super) struct AgentProviderPlugin;

impl Plugin for AgentProviderPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().get_resource_or_insert_with(|| {
            environment::AcpEnvConfig::from(environment::ProcessAcpEnv)
        });
        app.add_plugins((
            install::InstallPlugin,
            installed::InstalledPlugin,
            installed_launch::InstalledLaunchPlugin,
            inventory::AcpInventoryPlugin,
            tool::AcpToolPlugin,
        ))
        .add_message::<ServiceRequest>()
        .add_message::<vmux_contract::agent::SwapStackSession>()
        .add_systems(Startup, spawn_tool_provider);
    }
}

fn spawn_tool_provider(mut commands: Commands) {
    let provider = commands
        .spawn(ToolProviderBinding::new::<crate::Feature>(0))
        .id();
    commands.entity(provider).insert((
        vmux_tool::observation::Handler,
        vmux_tool::observation::PackageProvider,
    ));
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct AcpLaunchStarted;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct AcpSpawnQueued;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(crate) struct AcpPackageChanged {
    pub(crate) agent_id: String,
}

#[derive(Component)]
struct AcpInstallJob {
    package: Option<Entity>,
    task: Option<vmux_job::BlockingTask<AcpInstallTaskOutcome>>,
    outcome: Option<AcpInstallOutcome>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct PackageStarted;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Retiring;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct AgentReady(Result<installer::ResolvedAgent, String>);

#[derive(Component)]
struct AcpInstallTaskOutcome {
    agent: Result<installer::ResolvedAgent, String>,
    login_env: Vec<(String, String)>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
struct AcpInstallKey {
    profile: Option<Entity>,
    agents: PathBuf,
    catalog: Option<Entity>,
    catalog_revision: u64,
    agent_id: String,
    version: Option<String>,
    fallback_command: String,
    fallback_args: Vec<String>,
    fallback_env: Vec<(String, String)>,
    shell: String,
}

#[derive(Component)]
#[relationship(relationship_target = AcpInstallWaiters)]
struct AcpInstallWaiter {
    #[relationship]
    job: Entity,
    sid: String,
    agent_id: String,
}

#[derive(Component)]
#[relationship_target(relationship = AcpInstallWaiter)]
struct AcpInstallWaiters(Vec<Entity>);

#[derive(Component, Clone)]
struct PendingAcpInstall {
    profile: Option<Entity>,
    agents: PathBuf,
    catalog: Option<Entity>,
    catalog_revision: u64,
    selected_agent: Option<registry::RegistryAgent>,
    agent_id: String,
    fallback: Option<AcpAgentConfig>,
    shell: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct InstallState {
    pct: Option<u8>,
    message: String,
}

#[derive(Clone)]
struct AcpInstallOutcome {
    launch: Result<AcpLaunch, String>,
}

#[derive(Clone)]
pub(super) struct AcpLaunch {
    command: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
}

impl AcpLaunch {
    fn catalog_command_allowed(command: &str) -> bool {
        let name = std::path::Path::new(command)
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or(command);
        !["npx", "npm", "pnpm", "yarn", "bunx", "uvx", "pipx"].contains(&name)
    }

    pub(super) fn configured_catalog(config: &AcpAgentConfig, shell: &str) -> Result<Self, String> {
        if config.command.trim().is_empty() {
            return Err(format!("ACP command is unavailable: {}", config.id));
        }
        if !Self::catalog_command_allowed(&config.command) {
            return Err(format!(
                "ACP catalog does not automatically run package manager commands: {}",
                config.id
            ));
        }
        let login_env = vmux_process::LoginShellEnvironment::get(shell);
        Ok(Self {
            command: config.command.clone(),
            args: config.args.clone(),
            env: AcpEnvironment::catalog(config.env.clone(), login_env, None).into(),
        })
    }

    pub(super) fn catalog_message(
        &self,
        request_id: u64,
        agent_id: &str,
        agent_name: &str,
        cwd: &std::path::Path,
    ) -> vmux_api::protocol::ClientMessage {
        vmux_api::protocol::ClientMessage::ListAcpSessions {
            request_id,
            agent_id: agent_id.to_string(),
            agent_name: agent_name.to_string(),
            command: self.command.clone(),
            args: self.args.clone(),
            env: self.env.clone(),
            cwd: cwd.to_string_lossy().into_owned(),
        }
    }
}

#[cfg(test)]
mod tests;
