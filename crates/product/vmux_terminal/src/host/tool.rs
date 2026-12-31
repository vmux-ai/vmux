use std::future::IntoFuture;
use std::slice;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentReadProcessOutput, AgentRequest, ProcessId};
use vmux_api::target::TargetSpec;
use vmux_api::terminal_keys::SendKeysInput;
use vmux_ecs::cli::CliWake;
use vmux_ecs::{AsyncRuntime, HostShell, ProcessAnchor, ToolCallSet};
use vmux_manifest::manifest::ManifestPlugin;

use vmux_tool::{
    AddedTool, AsyncToolExecution, CommandCall, ExecutionContext, QueryCall, ToolInputPlugin,
};

use super::blocking_run::BlockingRun;
use super::cli::TerminalCliPlugin;
use super::host_quote::HostQuote;
use super::{AgentRun, AgentRunWithPlacementOverride, AgentTerminalSend, PlacementMode};
use vmux_contract::AgentPaneDirection;

pub struct TerminalToolPlugin;

impl Plugin for TerminalToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            TerminalCliPlugin,
            ToolInputPlugin::<Run>::default(),
            ToolInputPlugin::<ReadTerminal>::default(),
            ToolInputPlugin::<TerminalSend>::default(),
        ))
        .add_systems(
            Update,
            (
                (prepare_run, ApplyDeferred, start_run).chain(),
                read,
                dispatch,
            )
                .in_set(ToolCallSet::Dispatch),
        );
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum PaneDirection {
    Top,
    Right,
    Bottom,
    Left,
}

impl From<PaneDirection> for AgentPaneDirection {
    fn from(value: PaneDirection) -> Self {
        match value {
            PaneDirection::Top => Self::Top,
            PaneDirection::Right => Self::Right,
            PaneDirection::Bottom => Self::Bottom,
            PaneDirection::Left => Self::Left,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RunMode {
    Auto,
    Split,
    Stack,
}

impl From<RunMode> for PlacementMode {
    fn from(value: RunMode) -> Self {
        match value {
            RunMode::Auto => Self::Auto,
            RunMode::Split => Self::Split,
            RunMode::Stack => Self::Stack,
        }
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    command: String,
    shell: Option<String>,
    direction: Option<PaneDirection>,
    #[serde(default)]
    focus: bool,
    terminal: Option<String>,
    #[serde(default)]
    target: Option<String>,
    beside: Option<String>,
    mode: Option<RunMode>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadTerminal {
    #[serde(default)]
    terminal: Option<String>,
    #[serde(default)]
    target: Option<String>,
    start_line: Option<i32>,
    end_line: Option<i32>,
    #[serde(default)]
    escape_sequences: bool,
    #[serde(default)]
    join_lines: bool,
    #[serde(default)]
    alternate_screen: bool,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct TerminalSend {
    #[serde(default)]
    text: String,
    terminal: Option<String>,
    #[serde(default)]
    target: Option<String>,
    enter: Option<bool>,
    #[serde(default)]
    literal: bool,
    #[serde(default)]
    hex: bool,
    #[serde(default)]
    raw_bytes: Option<Vec<u8>>,
}

fn prepare_run(
    mut commands: Commands,
    requests: Query<
        (
            Entity,
            &Name,
            Option<&ProcessAnchor>,
            Option<&HostShell>,
            &Run,
        ),
        Added<Run>,
    >,
) {
    for (entity, name, anchor, host_shell, args) in &requests {
        match PreparedRun::try_from((name, anchor, host_shell, args)) {
            Ok(prepared) => {
                commands.entity(entity).insert(prepared);
            }
            Err(message) => {
                commands.entity(entity).insert(CommandCall(Err(message)));
            }
        }
    }
}

fn start_run(
    mut commands: Commands,
    runtime: Option<Res<AsyncRuntime>>,
    wake: Option<Res<CliWake>>,
    prepared: Populated<(Entity, &PreparedRun), Added<PreparedRun>>,
    protocol_requests: Query<&ExecutionContext>,
) {
    for (entity, prepared) in &prepared {
        commands.entity(entity).remove::<PreparedRun>();
        let run = prepared.run.clone();
        let placement_override = prepared.placement_override;
        if let Ok(request) = protocol_requests.get(entity) {
            let future = BlockingRun {
                run,
                placement_override,
                run_block_timeout: request.run_block_timeout,
                profile: request.profile.clone(),
            }
            .into_future();
            match AsyncToolExecution::try_from((runtime.as_deref(), wake.as_deref(), future)) {
                Ok(execution) => {
                    commands.entity(entity).insert(execution);
                }
                Err(error) => {
                    commands.entity(entity).insert(CommandCall(Err(error)));
                }
            }
        } else {
            let request = if placement_override {
                AgentRequest::try_from(AgentPayload(&AgentRunWithPlacementOverride(run)))
            } else {
                AgentRequest::try_from(AgentPayload(&run))
            };
            commands.entity(entity).insert(CommandCall(request));
        }
    }
}

#[derive(Component)]
struct PreparedRun {
    run: AgentRun,
    placement_override: bool,
}

impl TryFrom<(&Name, Option<&ProcessAnchor>, Option<&HostShell>, &Run)> for PreparedRun {
    type Error = String;

    fn try_from(
        (name, anchor, host_shell, args): (&Name, Option<&ProcessAnchor>, Option<&HostShell>, &Run),
    ) -> Result<Self, Self::Error> {
        let parse_target = |value: Option<String>, field: &str, kind: &str| {
            value
                .filter(|v| !v.is_empty())
                .map(|v| {
                    v.parse::<ProcessId>()
                        .map_err(|_| format!("{field} is not a valid {kind} id: {v}"))
                })
                .transpose()
        };
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let terminal = parse_target(args.terminal.clone(), "run.terminal", "terminal")?;
        if terminal.is_some() && target.is_some() {
            return Err("run accepts either terminal or target, not both".to_string());
        }
        if let Some(raw_target) = target.as_deref() {
            TargetSpec::try_from(raw_target).map_err(|error| error.to_string())?;
        }
        let anchor = if terminal.is_some() || target.is_some() {
            anchor.map(|anchor| anchor.0)
        } else {
            Some(
                ProcessAnchor::required(anchor, name.as_str())
                    .map_err(|error| error.to_string())?,
            )
        };
        let placement_override =
            args.mode.is_some() || args.direction.is_some() || args.beside.is_some();
        let mut command = args.command.clone();
        if command.trim().is_empty() {
            return Err("run.command is empty".to_string());
        }
        if let Some(interpreter) = args.shell.as_ref().filter(|v| !v.trim().is_empty()) {
            let host_shell = host_shell.map_or("", |s| s.0.as_str());
            command = String::try_from(HostQuote {
                host_shell,
                interpreter,
                script: &command,
            })?;
        }
        let direction = args.direction.map_or(AgentPaneDirection::Right, Into::into);
        let beside = parse_target(
            args.beside.clone().filter(|v| v != "self"),
            "run.beside",
            "page",
        )?;
        let mode = args.mode.map_or(PlacementMode::Auto, Into::into);
        Ok(Self {
            run: AgentRun {
                anchor,
                command,
                direction,
                focus: args.focus,
                beside,
                mode,
                terminal,
                target,
                done_marker: None,
            },
            placement_override,
        })
    }
}

fn read(
    mut commands: Commands,
    requests: Populated<(Entity, &ReadTerminal), AddedTool<ReadTerminal>>,
) {
    for (entity, args) in &requests {
        let terminal = args
            .terminal
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let query = if terminal.is_some() && target.is_some() {
            Err("read_terminal accepts either terminal or target, not both".to_string())
        } else if let Some(raw_terminal) = terminal {
            match raw_terminal.parse() {
                Ok(process_id) => AgentRequest::try_from(AgentPayload(&AgentReadProcessOutput {
                    process_id: Some(process_id),
                    target: None,
                    start_line: args.start_line,
                    end_line: args.end_line,
                    escape_sequences: args.escape_sequences,
                    join_lines: args.join_lines,
                    alternate_screen: args.alternate_screen,
                })),
                Err(_) => Err("read.terminal must be a valid terminal id".to_string()),
            }
        } else if let Some(raw_target) = target {
            TargetSpec::try_from(raw_target)
                .map_err(|error| error.to_string())
                .and_then(|spec| {
                    let (process_id, target) = match Option::<ProcessId>::from(&spec) {
                        Some(pid) => (Some(pid), None),
                        None => (None, Some(raw_target.to_string())),
                    };
                    AgentRequest::try_from(AgentPayload(&AgentReadProcessOutput {
                        process_id,
                        target,
                        start_line: args.start_line,
                        end_line: args.end_line,
                        escape_sequences: args.escape_sequences,
                        join_lines: args.join_lines,
                        alternate_screen: args.alternate_screen,
                    }))
                })
        } else {
            Err("read_terminal requires terminal or target".to_string())
        };
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn dispatch(
    mut commands: Commands,
    requests: Populated<(Entity, &TerminalSend), AddedTool<TerminalSend>>,
) {
    for (entity, args) in &requests {
        let terminal = args
            .terminal
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        if terminal.is_some() && target.is_some() {
            commands.entity(entity).insert(CommandCall(Err(
                "terminal_send accepts either terminal or target, not both".to_string(),
            )));
            continue;
        }
        if let Some(Err(error)) = target.as_deref().map(TargetSpec::try_from) {
            commands
                .entity(entity)
                .insert(CommandCall(Err(error.to_string())));
            continue;
        }
        let bytes = if let Some(raw) = &args.raw_bytes {
            let mut out = raw.clone();
            if args.enter.unwrap_or(false) {
                out.push(b'\r');
            }
            Ok(out)
        } else if args.text.is_empty() && !args.enter.unwrap_or(false) {
            Err("terminal_send.text is empty".to_string())
        } else {
            let result = if args.text.is_empty() {
                Ok(Vec::new())
            } else {
                Vec::<u8>::try_from(SendKeysInput {
                    tokens: slice::from_ref(&args.text),
                    literal: args.literal,
                    hex: args.hex,
                })
            };
            result.map(|mut out| {
                if args.enter.unwrap_or(false) {
                    out.push(b'\r');
                }
                out
            })
        };
        let command = bytes.and_then(|raw| {
            if raw.is_empty() {
                return Err("terminal_send.text is empty".to_string());
            }
            let text = String::from_utf8(raw.clone()).unwrap_or_default();
            AgentRequest::try_from(AgentPayload(&AgentTerminalSend {
                text,
                terminal,
                target,
                raw_bytes: Some(raw),
            }))
        });
        commands.entity(entity).insert(CommandCall(command));
    }
}
