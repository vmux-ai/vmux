use std::io::{self, Write};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use bevy::state::app::StatesPlugin;
use bevy::state::state::NextState;
use bevy_app::{App, Plugin, PreStartup, PreUpdate, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use vmux_ecs::ProcessId;
use vmux_ecs::cli::{CliInvocation, CliOutcome, CliSet, CliWake};
use vmux_feature::manifest::FeaturePlugin;

use crate::disclosure::ToolDisclosureMode;
use crate::mcp_proxy::McpEnvConfig;
use crate::protocol::{McpConfig, McpInput, McpOutput, McpPlugin, McpRuntime, McpServer, McpSet};

pub struct McpCliPlugin;

impl Plugin for McpCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            StatesPlugin,
            FeaturePlugin::new(crate::Feature::MANIFEST),
            McpPlugin,
        ))
        .add_systems(PreStartup, spawn_runtime)
        .add_systems(
            PreUpdate,
            (bevy_ecs::schedule::ApplyDeferred, start_stdio)
                .chain()
                .after(CliSet::Parse),
        )
        .add_systems(Update, receive_stdio.in_set(McpSet::Input))
        .add_systems(
            Update,
            (write_stdio, finish_stdio).chain().in_set(McpSet::Output),
        );
    }
}

fn spawn_runtime(world: &mut World) {
    let handle = tokio::runtime::Handle::current();
    world.insert_resource(vmux_ecs::TokioRuntime::from_handle(handle.clone()));
    world.spawn((Name::new("MCP async runtime"), McpRuntime(handle)));
}

impl McpConfig {
    fn from_invocation(
        invocation: &CliInvocation,
        profile: Option<&str>,
        runtime: vmux_ecs::TokioRuntime,
    ) -> Result<Self, String> {
        let anchor = vmux_ecs::cli::CliArgValue::from((invocation, "anchor"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| {
                value
                    .parse::<ProcessId>()
                    .map_err(|error| format!("invalid --anchor process ID: {error}"))
            })
            .transpose()?;
        let run_timeout_secs = vmux_ecs::cli::CliArgValue::from((invocation, "run_timeout_secs"))
            .0
            .unwrap_or("50")
            .parse::<u64>()
            .map_err(|error| format!("invalid --run-timeout-secs: {error}"))?;
        let cwd = vmux_ecs::cli::CliArgValue::from((invocation, "cwd"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::current_dir().ok());
        let servers = vmux_ecs::cli::CliArgValue::from((invocation, "servers"))
            .0
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            });
        let external_only = vmux_ecs::cli::CliFlag::from((invocation, "external_only")).0;
        let gateway = crate::McpGatewayHandle::spawn_with_runtime(
            crate::McpGateway::for_current_profile(profile, cwd, servers),
            runtime,
        );
        Ok(Self {
            anchor,
            profile: profile.map(str::to_string),
            acp_session: vmux_ecs::cli::CliFlag::from((invocation, "acp_session")).0,
            acp_terminals: vmux_ecs::cli::CliFlag::from((invocation, "acp_terminals")).0,
            run_block_timeout: Duration::from_secs(run_timeout_secs),
            shell: vmux_ecs::cli::CliArgValue::from((invocation, "shell"))
                .0
                .unwrap_or_default()
                .to_string(),
            external_only,
            gateway: Some(gateway),
        })
    }
}

#[derive(Component)]
struct McpStdio {
    invocation: Entity,
    receiver: Mutex<Receiver<Result<Option<serde_json::Value>, String>>>,
    pending: usize,
    eof: bool,
    failed: bool,
}

#[derive(Component)]
struct McpStdinWorker(Option<std::thread::JoinHandle<()>>);

fn start_stdio(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    runtimes: Query<&McpRuntime>,
    wake: Res<CliWake>,
    env: Res<McpEnvConfig>,
    mut next_disclosure: ResMut<NextState<ToolDisclosureMode>>,
    mut commands: Commands,
) {
    let runtime = runtimes
        .single()
        .map(|runtime| vmux_ecs::TokioRuntime::from_handle(runtime.0.clone()))
        .unwrap_or_else(|_| vmux_ecs::TokioRuntime::new());
    for (entity, invocation) in &invocations {
        if !(invocation.command == "mcp") {
            continue;
        }
        let profile = vmux_ecs::cli::CliArgValue::from((invocation, "profile"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let disclosure_mode = ToolDisclosureMode::from_env_and_flag(
            vmux_ecs::cli::CliFlag::from((invocation, "full_tools")).0,
            env.vars
                .get(ToolDisclosureMode::FULL_TOOLS_ENV)
                .map(String::as_str),
        );
        let config =
            match McpConfig::from_invocation(invocation, profile.as_deref(), runtime.clone()) {
                Ok(parsed) => parsed,
                Err(error) => {
                    commands.entity(entity).insert(CliOutcome(Err(error)));
                    continue;
                }
            };
        next_disclosure.set(disclosure_mode);
        let (sender, receiver) = std::sync::mpsc::sync_channel(64);
        let wake = wake.as_ref().clone();
        let worker = std::thread::Builder::new()
            .name("mcp-stdin".into())
            .spawn(move || {
                let stdin = io::stdin();
                let mut reader = stdin.lock();
                loop {
                    match McpInput::read(&mut reader) {
                        Ok(Some(McpInput(value))) => {
                            if sender.send(Ok(Some(value))).is_err() {
                                return;
                            }
                            wake.0.unpark();
                        }
                        Ok(None) => {
                            let _ = sender.send(Ok(None));
                            wake.0.unpark();
                            return;
                        }
                        Err(error) => {
                            let _ = sender.send(Err(error.to_string()));
                            wake.0.unpark();
                            return;
                        }
                    }
                }
            });
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => {
                commands.entity(entity).insert(CliOutcome(Err(format!(
                    "failed to start MCP stdin worker: {error}"
                ))));
                continue;
            }
        };
        commands.spawn((
            Name::new("MCP protocol runtime"),
            McpServer::default(),
            config,
            McpStdio {
                invocation: entity,
                receiver: Mutex::new(receiver),
                pending: 0,
                eof: false,
                failed: false,
            },
            McpStdinWorker(Some(worker)),
        ));
    }
}

fn receive_stdio(
    mut servers: Query<&mut McpStdio>,
    mut input: MessageWriter<McpInput>,
    mut commands: Commands,
) {
    for mut stdio in &mut servers {
        loop {
            let received = stdio
                .receiver
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .try_recv();
            match received {
                Ok(Ok(Some(value))) => {
                    if value.get("id").is_some() {
                        stdio.pending += 1;
                    }
                    input.write(McpInput(value));
                }
                Ok(Ok(None)) | Err(TryRecvError::Disconnected) => {
                    stdio.eof = true;
                    break;
                }
                Ok(Err(error)) => {
                    stdio.eof = true;
                    stdio.failed = true;
                    commands
                        .entity(stdio.invocation)
                        .try_insert(CliOutcome(Err(error)));
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
    }
}

fn write_stdio(
    mut output: MessageReader<McpOutput>,
    mut servers: Query<&mut McpStdio>,
    mut commands: Commands,
) {
    let Ok(mut stdio) = servers.single_mut() else {
        return;
    };
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    for McpOutput(value) in output.read() {
        let result = serde_json::to_writer(&mut writer, value)
            .and_then(|()| writer.write_all(b"\n").map_err(serde_json::Error::io))
            .and_then(|()| writer.flush().map_err(serde_json::Error::io));
        if let Err(error) = result {
            stdio.eof = true;
            stdio.failed = true;
            commands
                .entity(stdio.invocation)
                .try_insert(CliOutcome(Err(error.to_string())));
            break;
        }
        stdio.pending = stdio.pending.saturating_sub(1);
    }
}

fn finish_stdio(
    mut servers: Query<(Entity, &McpStdio, &mut McpStdinWorker)>,
    mut commands: Commands,
) {
    for (server, stdio, mut worker) in &mut servers {
        if !stdio.eof || (!stdio.failed && stdio.pending != 0) {
            continue;
        }
        if let Some(worker) = worker.0.take()
            && !stdio.failed
        {
            let _ = worker.join();
        }
        if !stdio.failed {
            commands
                .entity(stdio.invocation)
                .try_insert(CliOutcome::default());
        }
        commands.entity(server).despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;

    use super::*;

    #[test]
    fn finish_stdio_detaches_blocked_stdin_worker_on_failure() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let mut app = App::new();
        app.insert_resource(CliWake::current()).add_plugins((
            vmux_feature::RegistryPlugin,
            vmux_tool::ToolRegistryPlugin,
            McpCliPlugin,
        ));
        app.finish();
        app.cleanup();

        let invocation = app
            .world_mut()
            .spawn(CliOutcome(Err("broken pipe".to_string())))
            .id();
        let (_keep_open_tx, receiver) = std::sync::mpsc::sync_channel(1);
        let (unblock_tx, unblock_rx) = std::sync::mpsc::channel::<()>();
        let worker = std::thread::spawn(move || {
            let _ = unblock_rx.recv();
        });
        let server = app
            .world_mut()
            .spawn((
                McpStdio {
                    invocation,
                    receiver: Mutex::new(receiver),
                    pending: 1,
                    eof: true,
                    failed: true,
                },
                McpStdinWorker(Some(worker)),
            ))
            .id();

        app.update();

        assert!(app.world().get_entity(server).is_err());
        let result = app.world().entity(invocation).get::<CliOutcome>().unwrap();
        assert_eq!(result.0.as_ref().unwrap_err(), "broken pipe");
        let _ = unblock_tx.send(());
    }

    #[test]
    fn config_from_invocation_keeps_profile_without_mutating_env() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let before = std::env::var("VMUX_PROFILE").ok();
        let invocation = CliInvocation {
            command: "mcp".to_string(),
            arguments: BTreeMap::from([(
                "profile".to_string(),
                vec![OsString::from("isolated-mcp-profile")],
            )]),
        };

        let config = McpConfig::from_invocation(
            &invocation,
            vmux_ecs::cli::CliArgValue::from((&invocation, "profile")).0,
            vmux_ecs::TokioRuntime::from_handle(runtime.handle().clone()),
        )
        .unwrap();

        assert_eq!(config.profile.as_deref(), Some("isolated-mcp-profile"));
        assert_eq!(std::env::var("VMUX_PROFILE").ok(), before);
    }
}
