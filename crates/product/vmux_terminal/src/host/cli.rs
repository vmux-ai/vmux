use std::future::IntoFuture;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde_json::{Map, Value, json};
use vmux_api::protocol::ProcessId;
use vmux_api::target::TargetSpec;
use vmux_api::terminal_keys::SendKeysInput;
use vmux_ecs::cli::{CliInvocation, CliToolSet, CliWake};
use vmux_ecs::{AsyncRuntime, HostShell, JsonArguments, ProcessAnchor};
use vmux_path::EnvText;
use vmux_tool::{
    AsyncToolExecution, CliEnvAnchor, CliFail, CliPreparedCall, CliRenderedOutput, CliToolCall,
    CliToolCompleted, CliToolSpawn, CompletedCliTool, ExecutionContext, Invocation,
};

use super::daemon_send::DaemonTerminalSend;
use crate::cli_commands::{AgentTerminalRead, AgentTerminalRun, AgentTerminalSend as CliSend};

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TerminalEnvConfig {
    pub(crate) shell: Option<String>,
}

pub(crate) struct ProcessTerminalEnv;

impl From<ProcessTerminalEnv> for TerminalEnvConfig {
    fn from(_: ProcessTerminalEnv) -> Self {
        let shell = EnvText::from("SHELL")
            .0
            .filter(|value| !value.trim().is_empty());
        Self { shell }
    }
}

pub(super) struct TerminalCliPlugin;

impl Plugin for TerminalCliPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| TerminalEnvConfig::from(ProcessTerminalEnv));
        app.add_systems(
            Update,
            (route_run, route_read, route_send).in_set(CliToolSet::Route),
        )
        .add_systems(Update, format_run.in_set(CliToolSet::Format));
    }
}

struct CaptureFlags {
    key: &'static str,
    value: String,
    start_line: Option<i32>,
    end_line: Option<i32>,
    escape_sequences: bool,
    join_lines: bool,
    alternate_screen: bool,
}

impl TryFrom<(&'static str, String, &AgentTerminalRead)> for CaptureFlags {
    type Error = String;

    fn try_from(
        (key, value, command): (&'static str, String, &AgentTerminalRead),
    ) -> Result<Self, String> {
        let parse_bound = |raw: Option<&str>, flag: &str, dash_value: i32| {
            let Some(raw) = raw else {
                return Ok(None);
            };
            if raw == "-" {
                return Ok(Some(dash_value));
            }
            raw.parse::<i32>()
                .map(Some)
                .map_err(|_| format!("invalid {flag} value: {raw}"))
        };
        Ok(Self {
            key,
            value,
            start_line: parse_bound(command.start.as_deref(), "--start", i32::MIN)?,
            end_line: parse_bound(command.end.as_deref(), "--end", i32::MAX)?,
            escape_sequences: command.escape_sequences,
            join_lines: command.join_lines,
            alternate_screen: command.alternate,
        })
    }
}

impl From<CaptureFlags> for Value {
    fn from(flags: CaptureFlags) -> Self {
        let mut args = Map::new();
        args.insert(flags.key.into(), Value::String(flags.value));
        if let Some(start) = flags.start_line {
            args.insert("start_line".into(), json!(start));
        }
        if let Some(end) = flags.end_line {
            args.insert("end_line".into(), json!(end));
        }
        if flags.escape_sequences {
            args.insert("escape_sequences".into(), json!(true));
        }
        if flags.join_lines {
            args.insert("join_lines".into(), json!(true));
        }
        if flags.alternate_screen {
            args.insert("alternate_screen".into(), json!(true));
        }
        Value::Object(args)
    }
}

struct TerminalSendPayload {
    bytes: Vec<u8>,
    terminal: Option<String>,
    target: Option<String>,
}

impl TryFrom<&CliSend> for TerminalSendPayload {
    type Error = String;

    fn try_from(command: &CliSend) -> Result<Self, String> {
        if command.terminal.is_some() && command.target.is_some() {
            return Err("terminal send accepts either --terminal or --target, not both".into());
        }
        let mut bytes = Vec::<u8>::try_from(SendKeysInput {
            tokens: &command.text,
            literal: command.literal,
            hex: command.hex,
        })?;
        if command.enter {
            bytes.push(b'\r');
        }
        if bytes.is_empty() {
            return Err("terminal_send.text is empty".into());
        }
        Ok(Self {
            bytes,
            terminal: command.terminal.clone(),
            target: command.target.clone(),
        })
    }
}

impl From<TerminalSendPayload> for Value {
    fn from(payload: TerminalSendPayload) -> Self {
        let text = String::from_utf8(payload.bytes.clone()).unwrap_or_default();
        let mut args = Map::new();
        args.insert("text".into(), Value::String(text));
        args.insert("raw_bytes".into(), json!(payload.bytes));
        if let Some(terminal) = payload.terminal {
            args.insert("terminal".into(), Value::String(terminal));
        }
        if let Some(target) = payload.target {
            args.insert("target".into(), Value::String(target));
        }
        Value::Object(args)
    }
}

fn route_run(
    invocations: Populated<(Entity, &CliInvocation, &AgentTerminalRun), Added<AgentTerminalRun>>,
    env: Res<TerminalEnvConfig>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation, command) in &invocations {
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        if command.terminal.is_some() && command.target.is_some() {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "terminal run accepts either --terminal or --target, not both".into(),
            });
            continue;
        }
        if let Some(raw_target) = command.target.as_deref()
            && let Err(error) = TargetSpec::try_from(raw_target)
        {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: error.to_string(),
            });
            continue;
        }
        let mut args = Map::new();
        args.insert("command".into(), command.command.clone().into());
        for (key, value) in [
            ("shell", &command.shell),
            ("terminal", &command.terminal),
            ("target", &command.target),
            ("mode", &command.mode),
            ("direction", &command.direction),
            ("beside", &command.beside),
        ] {
            if let Some(value) = value {
                args.insert(key.into(), value.clone().into());
            }
        }
        if command.focus {
            args.insert("focus".into(), json!(true));
        }
        let timeout = command.timeout.unwrap_or(600);
        let shell = env
            .shell
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or_default()
            .to_string();
        let mut request = commands.spawn((
            CliToolCall {
                invocation: entity,
                command: invocation.command.clone(),
                json: prepared.json,
                profile: prepared.profile.clone(),
                out_path: None,
            },
            Name::new("run"),
            JsonArguments(Value::Object(args)),
            Invocation,
            ExecutionContext {
                run_block_timeout: Duration::from_secs(timeout),
                profile: prepared.profile,
            },
            HostShell(shell),
        ));
        if let Some(anchor) = prepared.anchor {
            request.insert(ProcessAnchor(anchor));
        }
    }
}

fn route_read(
    invocations: Populated<(Entity, &CliInvocation, &AgentTerminalRead), Added<AgentTerminalRead>>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation, command) in &invocations {
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        if command.terminal.is_some() && command.target.is_some() {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "terminal read accepts either TERMINAL_ID or --target, not both".into(),
            });
            continue;
        }
        let (key, value) = if let Some(raw_target) = command.target.as_deref() {
            if let Err(error) = TargetSpec::try_from(raw_target) {
                commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error: error.to_string(),
                });
                continue;
            }
            ("target", raw_target.to_string())
        } else if let Some(terminal_id) = command.terminal.clone() {
            ("terminal", terminal_id)
        } else {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "terminal read requires a terminal ID or --target".into(),
            });
            continue;
        };
        let flags = match CaptureFlags::try_from((key, value, command)) {
            Ok(flags) => flags,
            Err(error) => {
                commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error,
                });
                continue;
            }
        };
        commands.queue(CliToolSpawn {
            invocation: entity,
            command: invocation.command.clone(),
            prepared,
            tool: "read_terminal".into(),
            arguments: Value::from(flags),
            fallback: false,
        });
    }
}

fn route_send(
    invocations: Populated<(Entity, &CliInvocation, &CliSend), Added<CliSend>>,
    runtime: Option<Res<AsyncRuntime>>,
    wake: Option<Res<CliWake>>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation, command) in &invocations {
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        let payload = match TerminalSendPayload::try_from(command) {
            Ok(payload) => payload,
            Err(error) => {
                commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error,
                });
                continue;
            }
        };
        let daemon_execution = match DaemonTerminalSend::try_from((command, &payload, &prepared)) {
            Ok(execution) => Some(execution),
            Err(None) => None,
            Err(Some(error)) => {
                commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error,
                });
                continue;
            }
        };
        if let Some(execution) = daemon_execution {
            let task = AsyncToolExecution::try_from((
                runtime.as_deref(),
                wake.as_deref(),
                execution.into_future(),
            ));
            match task {
                Ok(task) => {
                    commands.spawn((
                        CliToolCall {
                            invocation: entity,
                            command: invocation.command.clone(),
                            json: prepared.json,
                            profile: prepared.profile,
                            out_path: None,
                        },
                        task,
                    ));
                }
                Err(error) => commands.queue(CliFail {
                    invocation: entity,
                    json: prepared.json,
                    error,
                }),
            }
            continue;
        }
        commands.queue(CliToolSpawn {
            invocation: entity,
            command: invocation.command.clone(),
            prepared,
            tool: "terminal_send".into(),
            arguments: Value::from(payload),
            fallback: false,
        });
    }
}

impl TryFrom<(&CliSend, &TerminalSendPayload, &CliPreparedCall)> for DaemonTerminalSend {
    type Error = Option<String>;

    fn try_from(
        (command, payload, prepared): (&CliSend, &TerminalSendPayload, &CliPreparedCall),
    ) -> Result<Self, Self::Error> {
        let execution = if let Some(raw_target) = command.target.as_deref() {
            let spec = TargetSpec::try_from(raw_target).map_err(|error| Some(error.to_string()))?;
            Option::<ProcessId>::from(&spec)
                .map(|pid| pid.to_string())
                .or_else(|| {
                    (spec.window.is_none() && spec.pane.is_none())
                        .then(|| spec.session.clone())
                        .flatten()
                })
                .map(|daemon_query| Self {
                    bytes: payload.bytes.clone(),
                    terminal: None,
                    target: Some(raw_target.to_string()),
                    daemon_query,
                    anchor: prepared.anchor,
                    profile: prepared.profile.clone(),
                })
        } else {
            command
                .terminal
                .as_deref()
                .and_then(|raw| raw.parse::<ProcessId>().ok())
                .map(|pid| {
                    let pid_str = pid.to_string();
                    Self {
                        bytes: payload.bytes.clone(),
                        terminal: Some(pid_str.clone()),
                        target: None,
                        daemon_query: pid_str,
                        anchor: prepared.anchor,
                        profile: prepared.profile.clone(),
                    }
                })
        };
        execution.ok_or(None)
    }
}

fn format_run(
    requests: Populated<(Entity, &CliToolCall, &CliToolCompleted), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request, completed) in &requests {
        if request.command != "agent.terminal.run"
            || !request.json
            || completed.image.is_some()
            || completed.command_ok
        {
            continue;
        }
        let mut terminal = None;
        let mut exit = None;
        let mut note = None;
        let mut output = String::new();
        let mut in_output = false;
        for line in completed.text.lines() {
            if in_output {
                if !output.is_empty() {
                    output.push('\n');
                }
                output.push_str(line);
                continue;
            }
            if let Some(value) = line.strip_prefix("terminal: ") {
                terminal = Some(value.trim().to_string());
            } else if let Some(value) = line.strip_prefix("exit: ") {
                exit = value.trim().parse::<i32>().ok();
            } else if let Some(value) = line.strip_prefix("note: ") {
                note = Some(value.trim().to_string());
            } else if line == "output:" {
                in_output = true;
            }
        }
        let rendered = json!({
            "terminal": terminal,
            "exit": exit,
            "note": note,
            "output": output,
        })
        .to_string();
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_run_json_formatter_extracts_metadata_and_output() {
        let mut app = App::new();
        app.add_systems(Update, format_run);
        let text = "terminal: term-1\nexit: 0\nnote: completed\noutput:\nline 1\nline 2";
        let entity = app
            .world_mut()
            .spawn((
                CliToolCall {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.terminal.run".into(),
                    json: true,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: text.into(),
                    image: None,
                    command_ok: false,
                },
            ))
            .id();
        app.update();

        let rendered = app
            .world()
            .get::<CliRenderedOutput>(entity)
            .unwrap()
            .0
            .as_ref()
            .unwrap();
        let value: Value = serde_json::from_str(rendered).unwrap();
        assert_eq!(value["terminal"], "term-1");
        assert_eq!(value["exit"], 0);
        assert_eq!(value["note"], "completed");
        assert_eq!(value["output"], "line 1\nline 2");
    }
}
