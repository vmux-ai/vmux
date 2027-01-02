use std::env;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bevy_app::{App, Plugin, PreStartup, PreUpdate, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_state::app::StatesPlugin;
use bevy_state::state::NextState;
use tokio::runtime::Handle;
use vmux_ecs::ProcessId;
use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation, CliOutcome, CliSet, CliWake};
use vmux_manifest::manifest::ManifestPlugin;

use crate::disclosure::ToolDisclosureMode;
use crate::mcp_proxy::{EnvValue, McpEnvConfig};
use crate::protocol::{McpConfig, McpInput, McpOutput, McpPlugin, McpRuntime, McpSet, Server};

pub struct McpCliPlugin;

impl Plugin for McpCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            StatesPlugin,
            ManifestPlugin::new(crate::Feature::MANIFEST),
            McpPlugin,
        ))
        .add_systems(PreStartup, spawn_runtime)
        .add_systems(
            PreUpdate,
            (ApplyDeferred, start_stdio).chain().after(CliSet::Parse),
        )
        .add_systems(Update, receive_stdio.in_set(McpSet::Input))
        .add_systems(
            Update,
            (write_stdio, finish_stdio).chain().in_set(McpSet::Output),
        );
    }
}

fn spawn_runtime(world: &mut World) {
    let handle = Handle::current();
    world.insert_resource(vmux_ecs::AsyncRuntime::from_handle(handle.clone()));
    world.spawn((Name::new("MCP async runtime"), McpRuntime(handle)));
}

impl TryFrom<(&CliInvocation, Option<&str>, vmux_ecs::AsyncRuntime)> for McpConfig {
    type Error = String;

    fn try_from(
        (invocation, profile, runtime): (&CliInvocation, Option<&str>, vmux_ecs::AsyncRuntime),
    ) -> Result<Self, Self::Error> {
        let anchor = CliArgValue::from((invocation, "anchor"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| {
                value
                    .parse::<ProcessId>()
                    .map_err(|error| format!("invalid --anchor process ID: {error}"))
            })
            .transpose()?;
        let run_timeout_secs = CliArgValue::from((invocation, "run_timeout_secs"))
            .0
            .unwrap_or("50")
            .parse::<u64>()
            .map_err(|error| format!("invalid --run-timeout-secs: {error}"))?;
        let cwd = CliArgValue::from((invocation, "cwd"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::current_dir().ok());
        let servers = CliArgValue::from((invocation, "servers")).0.map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        });
        let external_only = CliFlag::from((invocation, "external_only")).0;
        let gateway =
            crate::GatewayHandle::from((crate::Gateway::from((profile, cwd, servers)), runtime));
        Ok(Self {
            anchor,
            profile: profile.map(str::to_string),
            acp_session: CliFlag::from((invocation, "acp_session")).0,
            acp_terminals: CliFlag::from((invocation, "acp_terminals")).0,
            run_block_timeout: Duration::from_secs(run_timeout_secs),
            shell: CliArgValue::from((invocation, "shell"))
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
struct McpStdinWorker(Option<JoinHandle<()>>);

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
        .map(|runtime| vmux_ecs::AsyncRuntime::from_handle(runtime.0.clone()))
        .unwrap_or_else(|_| vmux_ecs::AsyncRuntime::new());
    for (entity, invocation) in &invocations {
        if !(invocation.command == "mcp") {
            continue;
        }
        let profile = CliArgValue::from((invocation, "profile"))
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let full_tools_env = EnvValue::from((&*env, ToolDisclosureMode::FULL_TOOLS_ENV)).0;
        let disclosure_mode = ToolDisclosureMode::from((
            CliFlag::from((invocation, "full_tools")).0,
            full_tools_env.as_deref(),
        ));
        let config = match McpConfig::try_from((invocation, profile.as_deref(), runtime.clone())) {
            Ok(parsed) => parsed,
            Err(error) => {
                commands.entity(entity).insert(CliOutcome(Err(error)));
                continue;
            }
        };
        next_disclosure.set(disclosure_mode);
        let (sender, receiver) = mpsc::sync_channel(64);
        let wake = wake.as_ref().clone();
        let worker = thread::Builder::new()
            .name("mcp-stdin".into())
            .spawn(move || {
                let stdin = io::stdin();
                let mut reader = stdin.lock();
                loop {
                    match crate::request::ReadMcpInput::try_from(&mut reader as &mut dyn BufRead) {
                        Ok(crate::request::ReadMcpInput(Some(McpInput(value)))) => {
                            if sender.send(Ok(Some(value))).is_err() {
                                return;
                            }
                            wake.0.unpark();
                        }
                        Ok(crate::request::ReadMcpInput(None)) => {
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
            Server::default(),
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
    mut output: PopulatedMessageReader<McpOutput>,
    mut stdio: Single<&mut McpStdio>,
    mut commands: Commands,
) {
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
    mut servers: Populated<(Entity, &McpStdio, &mut McpStdinWorker)>,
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

    use tokio::runtime::Builder;

    use super::*;

    #[test]
    fn finish_stdio_detaches_blocked_stdin_worker_on_failure() {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let mut app = App::new();
        app.insert_resource(CliWake::current()).add_plugins((
            vmux_manifest::RegistryPlugin,
            vmux_tool::ToolRegistryPlugin,
            McpCliPlugin,
        ));
        app.finish();
        app.cleanup();

        let invocation = app
            .world_mut()
            .spawn(CliOutcome(Err("broken pipe".to_string())))
            .id();
        let (_keep_open_tx, receiver) = mpsc::sync_channel(1);
        let (unblock_tx, unblock_rx) = mpsc::channel::<()>();
        let worker = thread::spawn(move || {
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
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let before = env::var("VMUX_PROFILE").ok();
        let invocation = CliInvocation {
            command: "mcp".to_string(),
            arguments: BTreeMap::from([(
                "profile".to_string(),
                vec![OsString::from("isolated-mcp-profile")],
            )]),
        };

        let config = McpConfig::try_from((
            &invocation,
            CliArgValue::from((&invocation, "profile")).0,
            vmux_ecs::AsyncRuntime::from_handle(runtime.handle().clone()),
        ))
        .unwrap();

        assert_eq!(config.profile.as_deref(), Some("isolated-mcp-profile"));
        assert_eq!(env::var("VMUX_PROFILE").ok(), before);
    }
}
