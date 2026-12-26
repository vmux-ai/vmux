use std::path::Path;
use std::time::Duration;

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::json;
use tokio::sync::oneshot;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_ecs::cli::{CliInvocation, CliOutcome, CliWake};

use super::attach::AttachSession;
use super::daemon_client::{DaemonProcessMatcher, DaemonSessionClient, SessionListFormatter};
use crate::platform::{Host, ServicePlatform};

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceCliEnvConfig {
    pub shell: Option<String>,
}

struct ProcessServiceCliEnv;

impl From<ProcessServiceCliEnv> for ServiceCliEnvConfig {
    fn from(_: ProcessServiceCliEnv) -> Self {
        Self {
            shell: crate::storage::pairing::ServiceEnvConfig::from(
                crate::storage::pairing::ProcessServiceEnv,
            )
            .shell,
        }
    }
}

pub(super) struct SessionCliPlugin;

impl Plugin for SessionCliPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<ServiceCliEnvConfig>() {
            app.insert_resource(ServiceCliEnvConfig::from(ProcessServiceCliEnv));
        }
        app.add_systems(PreStartup, spawn_runtime).add_systems(
            Update,
            (list, create, attach, kill, check_exists, poll_tasks),
        );
    }
}

#[derive(Component, Clone)]
struct SessionCliRuntime(tokio::runtime::Handle);

struct SessionCliOutcome {
    text: String,
    exit_code: u8,
}

#[derive(Component)]
struct SessionCliTask {
    invocation: Entity,
    json: bool,
    receiver: oneshot::Receiver<Result<SessionCliOutcome, String>>,
}

fn spawn_runtime(world: &mut World) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        world.spawn(SessionCliRuntime(handle));
    } else {
        let runtime = vmux_ecs::TokioRuntime::new();
        let handle = runtime.handle.clone();
        world.spawn((SessionCliRuntime(handle), runtime));
    }
}

#[derive(SystemParam)]
struct SessionCliSpawner<'w, 's> {
    runtimes: Query<'w, 's, &'static SessionCliRuntime>,
    wake: Option<Res<'w, CliWake>>,
    commands: Commands<'w, 's>,
}

impl SessionCliSpawner<'_, '_> {
    fn fail(&mut self, invocation: Entity, json: bool, error: String) {
        if json {
            println!("{}", json!({ "ok": false, "error": error }));
            self.commands.entity(invocation).insert(CliOutcome(Ok(1)));
        } else {
            self.commands
                .entity(invocation)
                .insert(CliOutcome(Err(error)));
        }
    }

    fn resolve_dir(&self, invocation: &CliInvocation) -> Result<String, String> {
        let Some(raw) = vmux_ecs::cli::CliArgValue::from((invocation, "dir")).0 else {
            return Ok(std::env::current_dir()
                .ok()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|| "/".to_string()));
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() || Path::new(trimmed).is_absolute() {
            return Ok(trimmed.to_string());
        }
        std::env::current_dir()
            .map(|dir| dir.join(trimmed).to_string_lossy().into_owned())
            .map_err(|error| format!("cannot resolve current directory: {error}"))
    }

    fn spawn_task<F>(&mut self, invocation: Entity, json: bool, future: F)
    where
        F: std::future::Future<Output = Result<SessionCliOutcome, String>> + Send + 'static,
    {
        let Ok(runtime) = self.runtimes.single() else {
            self.fail(invocation, json, "CLI async runtime unavailable".into());
            return;
        };
        let (sender, receiver) = oneshot::channel();
        let wake = self.wake.as_deref().cloned();
        drop(runtime.0.spawn(async move {
            let _ = sender.send(future.await);
            if let Some(wake) = wake {
                wake.0.unpark();
            }
        }));
        self.commands.spawn(SessionCliTask {
            invocation,
            json,
            receiver,
        });
    }
}

fn list(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut spawner: SessionCliSpawner,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.ls" {
            continue;
        }
        let json_out = vmux_ecs::cli::CliFlag::from((invocation, "json")).0;
        let profile = vmux_ecs::cli::CliArgValue::from((invocation, "profile"))
            .0
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let client = DaemonSessionClient { profile };
        spawner.spawn_task(entity, json_out, async move {
            let processes = client.list_processes().await?;
            Ok(SessionCliOutcome {
                text: SessionListFormatter(&processes).format(json_out),
                exit_code: 0,
            })
        });
    }
}

fn create(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    env_config: Res<ServiceCliEnvConfig>,
    mut spawner: SessionCliSpawner,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.new" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let json_out = vmux_ecs::cli::CliFlag::from((invocation, "json")).0;
        let profile = value("profile")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let cwd = match spawner.resolve_dir(invocation) {
            Ok(cwd) => cwd,
            Err(error) => {
                spawner.fail(entity, json_out, error);
                continue;
            }
        };
        let command_args: Vec<String> = vmux_ecs::cli::CliArgValues::from((invocation, "command"))
            .0
            .into_iter()
            .map(str::to_string)
            .collect();
        let (program, args) = match command_args.split_first() {
            Some((first, rest)) => (first.clone(), rest.to_vec()),
            None => (
                env_config
                    .shell
                    .clone()
                    .unwrap_or_else(|| "/bin/sh".to_string()),
                Vec::new(),
            ),
        };
        let cols = value("cols")
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(80)
            .clamp(1, 1000);
        let rows = value("rows")
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(24)
            .clamp(1, 500);
        let name = value("name").map(str::to_string);
        let client = DaemonSessionClient { profile };
        spawner.spawn_task(entity, json_out, async move {
            let process_id = ProcessId::new();
            let mut env = vec![("VMUX_PROCESS_ID".to_string(), process_id.to_string())];
            if let Some(label) = name.as_deref() {
                env.push(("VMUX_SESSION_NAME".to_string(), label.to_string()));
            }
            let pid = client
                .create_process(
                    process_id,
                    ClientMessage::CreateProcess {
                        process_id,
                        command: program.clone(),
                        args,
                        cwd: cwd.clone(),
                        env,
                        cols,
                        rows,
                        persistent: true,
                        history_limit: None,
                    },
                )
                .await?;
            let text = if json_out {
                json!({
                    "ok": true,
                    "id": process_id.to_string(),
                    "pid": pid,
                    "name": name,
                    "shell": program,
                    "cwd": cwd,
                    "cols": cols,
                    "rows": rows,
                })
                .to_string()
            } else {
                format!("{process_id}\tpid={pid}\t{cwd}")
            };
            Ok(SessionCliOutcome { text, exit_code: 0 })
        });
    }
}

fn attach(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut spawner: SessionCliSpawner,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.attach" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let json_out = vmux_ecs::cli::CliFlag::from((invocation, "json")).0;
        let profile = value("profile")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let target = value("target")
            .or_else(|| value("target_pos"))
            .map(str::to_string);
        let client = DaemonSessionClient {
            profile: profile.clone(),
        };
        spawner.spawn_task(entity, json_out, async move {
            let processes = client.list_processes().await?;
            let chosen = match target.as_deref() {
                Some(raw) => DaemonProcessMatcher(&processes).find(raw)?.clone(),
                None => processes
                    .last()
                    .cloned()
                    .ok_or_else(|| "no active daemon sessions to attach".to_string())?,
            };
            if !Host::stdin_is_tty() {
                return Err("vmux session attach requires a terminal (TTY)".to_string());
            }
            AttachSession {
                profile,
                process_id: chosen.id,
            }
            .run()
            .await?;
            let text = if json_out {
                json!({ "ok": true, "detached": chosen.id.to_string() }).to_string()
            } else {
                String::new()
            };
            Ok(SessionCliOutcome { text, exit_code: 0 })
        });
    }
}

fn kill(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut spawner: SessionCliSpawner,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.kill" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let flag = |id: &str| vmux_ecs::cli::CliFlag::from((invocation, id)).0;
        let json_out = flag("json");
        let profile = value("profile")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let all = flag("all");
        let target = value("target")
            .or_else(|| value("target_pos"))
            .map(str::to_string);
        if !all && target.is_none() {
            spawner.fail(
                entity,
                json_out,
                "session kill requires a target ID or --all".into(),
            );
            continue;
        }
        let client = DaemonSessionClient { profile };
        spawner.spawn_task(entity, json_out, async move {
            let processes = client.list_processes().await?;
            let ids: Vec<ProcessId> = if all {
                processes.iter().map(|proc| proc.id).collect()
            } else {
                let raw = target.as_deref().unwrap_or_default();
                vec![DaemonProcessMatcher(&processes).find(raw)?.id]
            };
            let conn = client.connect().await?;
            for &process_id in &ids {
                conn.send(&ClientMessage::KillProcess { process_id })
                    .await
                    .map_err(|error| format!("cannot send KillProcess: {error}"))?;
            }
            let _ = conn.send(&ClientMessage::ListProcesses).await;
            let _ = tokio::time::timeout(Duration::from_secs(2), conn.recv()).await;
            let killed: Vec<String> = ids.iter().map(ToString::to_string).collect();
            let text = if json_out {
                json!({ "ok": true, "killed": killed }).to_string()
            } else {
                "ok".to_string()
            };
            Ok(SessionCliOutcome { text, exit_code: 0 })
        });
    }
}

fn check_exists(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut spawner: SessionCliSpawner,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.has" {
            continue;
        }
        let value = |id: &str| vmux_ecs::cli::CliArgValue::from((invocation, id)).0;
        let json_out = vmux_ecs::cli::CliFlag::from((invocation, "json")).0;
        let profile = value("profile")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let target = value("target")
            .or_else(|| value("target_pos"))
            .map(str::to_string);
        let client = DaemonSessionClient { profile };
        spawner.spawn_task(entity, json_out, async move {
            let processes = client.list_processes().await?;
            let matched = match target.as_deref() {
                Some(raw) => DaemonProcessMatcher(&processes).find(raw).ok().cloned(),
                None => processes.first().cloned(),
            };
            match matched {
                Some(found) => Ok(SessionCliOutcome {
                    text: if json_out {
                        json!({
                            "ok": true,
                            "exists": true,
                            "id": found.id.to_string(),
                            "pid": found.pid,
                        })
                        .to_string()
                    } else {
                        String::new()
                    },
                    exit_code: 0,
                }),
                None => Ok(SessionCliOutcome {
                    text: if json_out {
                        json!({ "ok": false, "exists": false }).to_string()
                    } else {
                        String::new()
                    },
                    exit_code: 1,
                }),
            }
        });
    }
}

fn poll_tasks(mut spawner: SessionCliSpawner, mut tasks: Populated<(Entity, &mut SessionCliTask)>) {
    for (entity, mut task) in &mut tasks {
        let outcome = match task.receiver.try_recv() {
            Ok(outcome) => outcome,
            Err(oneshot::error::TryRecvError::Empty) => continue,
            Err(oneshot::error::TryRecvError::Closed) => {
                Err("CLI session task stopped before producing a response".to_string())
            }
        };
        spawner.commands.entity(entity).despawn();
        match outcome {
            Ok(outcome) => {
                if !outcome.text.is_empty() {
                    println!("{}", outcome.text);
                }
                spawner
                    .commands
                    .entity(task.invocation)
                    .insert(CliOutcome(Ok(outcome.exit_code)));
            }
            Err(error) => {
                spawner.fail(task.invocation, task.json, error);
            }
        }
    }
}
