use std::env;
use std::path::Path;
use std::time::Duration;

use bevy_app::{App, Plugin, PreStartup, Update};
use bevy_ecs::prelude::*;
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::oneshot::{self, error::TryRecvError};
use tokio::time;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_ecs::cli::{CliArgValue, CliArgValues, CliFlag, CliInvocation, CliOutcome, CliWake};
use vmux_transport::service::{ServiceConnectionRecv, ServiceConnectionSend};

use super::attach::AttachSession;
use super::daemon_client::{
    DaemonConnect, DaemonProcessCreate, DaemonProcessList, MatchedDaemonProcess,
    SessionListFormatter,
};
use crate::platform::StdinIsTty;
use crate::storage::pairing::{ProcessServiceEnv, ServiceEnvConfig};

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceCliEnvConfig {
    pub shell: Option<String>,
}

struct ProcessServiceCliEnv;

impl From<ProcessServiceCliEnv> for ServiceCliEnvConfig {
    fn from(_: ProcessServiceCliEnv) -> Self {
        Self {
            shell: ServiceEnvConfig::from(ProcessServiceEnv).shell,
        }
    }
}

pub(super) struct SessionCliPlugin;

impl Plugin for SessionCliPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<ServiceCliEnvConfig>() {
            app.insert_resource(ServiceCliEnvConfig::from(ProcessServiceCliEnv));
        }
        app.add_observer(on_failed)
            .add_systems(PreStartup, spawn_runtime)
            .add_systems(
                Update,
                (list, create, attach, kill, check_exists, poll_tasks),
            );
    }
}

#[derive(Component, Clone)]
struct SessionCliRuntime(Handle);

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
    if let Ok(handle) = Handle::try_current() {
        world.spawn(SessionCliRuntime(handle));
    } else {
        let runtime = vmux_ecs::AsyncRuntime::new();
        let handle = runtime.handle.clone();
        world.spawn((SessionCliRuntime(handle), runtime));
    }
}

#[derive(EntityEvent)]
struct SessionCliFailed {
    entity: Entity,
    json: bool,
    error: String,
}

fn on_failed(trigger: On<SessionCliFailed>, mut commands: Commands) {
    if trigger.json {
        println!("{}", json!({ "ok": false, "error": trigger.error }));
        commands.entity(trigger.entity).insert(CliOutcome(Ok(1)));
    } else {
        commands
            .entity(trigger.entity)
            .insert(CliOutcome(Err(trigger.error.clone())));
    }
}

fn list(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    runtimes: Query<&SessionCliRuntime>,
    wake: Option<Res<CliWake>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.ls" {
            continue;
        }
        let json_out = CliFlag::from((invocation, "json")).0;
        let profile = CliArgValue::from((invocation, "profile"))
            .0
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let Ok(runtime) = runtimes.single() else {
            commands.trigger(SessionCliFailed {
                entity,
                json: json_out,
                error: "CLI async runtime unavailable".into(),
            });
            continue;
        };
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_deref().cloned();
        drop(runtime.0.spawn(async move {
            let outcome = match (DaemonProcessList { profile }).await {
                Ok(processes) => Ok(SessionCliOutcome {
                    text: SessionListFormatter {
                        processes: &processes,
                        json_out,
                    }
                    .to_string(),
                    exit_code: 0,
                }),
                Err(error) => Err(error),
            };
            let _ = sender.send(outcome);
            if let Some(wake) = wake {
                wake.0.unpark();
            }
        }));
        commands.spawn(SessionCliTask {
            invocation: entity,
            json: json_out,
            receiver,
        });
    }
}

fn create(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    env_config: Res<ServiceCliEnvConfig>,
    runtimes: Query<&SessionCliRuntime>,
    wake: Option<Res<CliWake>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.new" {
            continue;
        }
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let json_out = CliFlag::from((invocation, "json")).0;
        let profile = value("profile")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let dir = value("dir").map(str::trim).map(str::to_string);
        let command_args: Vec<String> = CliArgValues::from((invocation, "command"))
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
        let Ok(runtime) = runtimes.single() else {
            commands.trigger(SessionCliFailed {
                entity,
                json: json_out,
                error: "CLI async runtime unavailable".into(),
            });
            continue;
        };
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_deref().cloned();
        drop(runtime.0.spawn(async move {
            let outcome = async move {
                let cwd = match dir.as_deref() {
                    None => env::current_dir()
                        .ok()
                        .map_or_else(|| "/".to_string(), |p| p.to_string_lossy().into_owned()),
                    Some(d) if d.is_empty() || Path::new(d).is_absolute() => d.to_string(),
                    Some(d) => env::current_dir()
                        .map(|base| base.join(d).to_string_lossy().into_owned())
                        .map_err(|error| format!("cannot resolve current directory: {error}"))?,
                };
                let process_id = ProcessId::default();
                let mut env = vec![("VMUX_PROCESS_ID".to_string(), process_id.to_string())];
                if let Some(label) = name.as_deref() {
                    env.push(("VMUX_SESSION_NAME".to_string(), label.to_string()));
                }
                let pid = DaemonProcessCreate {
                    profile,
                    process_id,
                    request: ClientMessage::CreateProcess {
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
                }
                .await?;
                let text = if json_out {
                    json!({ "ok": true, "id": process_id.to_string(), "pid": pid, "name": name, "shell": program, "cwd": cwd, "cols": cols, "rows": rows }).to_string()
                } else {
                    format!("{process_id}\tpid={pid}\t{cwd}")
                };
                Ok(SessionCliOutcome { text, exit_code: 0 })
            }
            .await;
            let _ = sender.send(outcome);
            if let Some(wake) = wake {
                wake.0.unpark();
            }
        }));
        commands.spawn(SessionCliTask {
            invocation: entity,
            json: json_out,
            receiver,
        });
    }
}

fn attach(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    runtimes: Query<&SessionCliRuntime>,
    wake: Option<Res<CliWake>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.attach" {
            continue;
        }
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let json_out = CliFlag::from((invocation, "json")).0;
        let profile = value("profile")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let target = value("target")
            .or_else(|| value("target_pos"))
            .map(str::to_string);
        let Ok(runtime) = runtimes.single() else {
            commands.trigger(SessionCliFailed {
                entity,
                json: json_out,
                error: "CLI async runtime unavailable".into(),
            });
            continue;
        };
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_deref().cloned();
        drop(runtime.0.spawn(async move {
            let outcome = async move {
                let processes = DaemonProcessList {
                    profile: profile.clone(),
                }
                .await?;
                let chosen = match target.as_deref() {
                    Some(raw) => MatchedDaemonProcess::try_from((processes.as_slice(), raw))?
                        .0
                        .clone(),
                    None => processes
                        .last()
                        .cloned()
                        .ok_or_else(|| "no active daemon sessions to attach".to_string())?,
                };
                if !StdinIsTty::from(()).0 {
                    return Err("vmux session attach requires a terminal (TTY)".to_string());
                }
                AttachSession {
                    profile,
                    process_id: chosen.id,
                }
                .await?;
                let text = if json_out {
                    json!({ "ok": true, "detached": chosen.id.to_string() }).to_string()
                } else {
                    String::new()
                };
                Ok(SessionCliOutcome { text, exit_code: 0 })
            }
            .await;
            let _ = sender.send(outcome);
            if let Some(wake) = wake {
                wake.0.unpark();
            }
        }));
        commands.spawn(SessionCliTask {
            invocation: entity,
            json: json_out,
            receiver,
        });
    }
}

fn kill(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    runtimes: Query<&SessionCliRuntime>,
    wake: Option<Res<CliWake>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.kill" {
            continue;
        }
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let flag = |id: &str| CliFlag::from((invocation, id)).0;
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
            commands.trigger(SessionCliFailed {
                entity,
                json: json_out,
                error: "session kill requires a target ID or --all".into(),
            });
            continue;
        }
        let Ok(runtime) = runtimes.single() else {
            commands.trigger(SessionCliFailed {
                entity,
                json: json_out,
                error: "CLI async runtime unavailable".into(),
            });
            continue;
        };
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_deref().cloned();
        drop(runtime.0.spawn(async move {
            let outcome = async move {
                let processes = DaemonProcessList {
                    profile: profile.clone(),
                }
                .await?;
                let ids: Vec<ProcessId> = if all {
                    processes.iter().map(|proc| proc.id).collect()
                } else {
                    let raw = target.as_deref().unwrap_or_default();
                    vec![
                        MatchedDaemonProcess::try_from((processes.as_slice(), raw))?
                            .0
                            .id,
                    ]
                };
                let conn = DaemonConnect { profile }.await?;
                for &process_id in &ids {
                    let message = ClientMessage::KillProcess { process_id };
                    ServiceConnectionSend {
                        connection: &conn,
                        message: &message,
                    }
                    .await
                    .map_err(|error| format!("cannot send KillProcess: {error}"))?;
                }
                let _ = ServiceConnectionSend {
                    connection: &conn,
                    message: &ClientMessage::ListProcesses,
                }
                .await;
                let _ = time::timeout(Duration::from_secs(2), ServiceConnectionRecv(&conn)).await;
                let killed: Vec<String> = ids.iter().map(ToString::to_string).collect();
                let text = if json_out {
                    json!({ "ok": true, "killed": killed }).to_string()
                } else {
                    "ok".to_string()
                };
                Ok(SessionCliOutcome { text, exit_code: 0 })
            }
            .await;
            let _ = sender.send(outcome);
            if let Some(wake) = wake {
                wake.0.unpark();
            }
        }));
        commands.spawn(SessionCliTask {
            invocation: entity,
            json: json_out,
            receiver,
        });
    }
}

fn check_exists(
    invocations: Populated<(Entity, &CliInvocation), Added<CliInvocation>>,
    runtimes: Query<&SessionCliRuntime>,
    wake: Option<Res<CliWake>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.session.has" {
            continue;
        }
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let json_out = CliFlag::from((invocation, "json")).0;
        let profile = value("profile")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let target = value("target")
            .or_else(|| value("target_pos"))
            .map(str::to_string);
        let Ok(runtime) = runtimes.single() else {
            commands.trigger(SessionCliFailed {
                entity,
                json: json_out,
                error: "CLI async runtime unavailable".into(),
            });
            continue;
        };
        let (sender, receiver) = oneshot::channel();
        let wake = wake.as_deref().cloned();
        drop(runtime.0.spawn(async move {
            let outcome = async move {
                let processes = DaemonProcessList { profile }.await?;
                let matched = match target.as_deref() {
                    Some(raw) => MatchedDaemonProcess::try_from((processes.as_slice(), raw))
                        .ok()
                        .map(|matched| matched.0.clone()),
                    None => processes.first().cloned(),
                };
                match matched {
                    Some(found) => Ok(SessionCliOutcome {
                        text: if json_out {
                            json!({ "ok": true, "exists": true, "id": found.id.to_string(), "pid": found.pid }).to_string()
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
            }
            .await;
            let _ = sender.send(outcome);
            if let Some(wake) = wake {
                wake.0.unpark();
            }
        }));
        commands.spawn(SessionCliTask {
            invocation: entity,
            json: json_out,
            receiver,
        });
    }
}

fn poll_tasks(mut tasks: Populated<(Entity, &mut SessionCliTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let outcome = match task.receiver.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => continue,
            Err(TryRecvError::Closed) => {
                Err("CLI session task stopped before producing a response".to_string())
            }
        };
        commands.entity(entity).despawn();
        match outcome {
            Ok(outcome) => {
                if !outcome.text.is_empty() {
                    println!("{}", outcome.text);
                }
                commands
                    .entity(task.invocation)
                    .insert(CliOutcome(Ok(outcome.exit_code)));
            }
            Err(error) => {
                commands.trigger(SessionCliFailed {
                    entity: task.invocation,
                    json: task.json,
                    error,
                });
            }
        }
    }
}
