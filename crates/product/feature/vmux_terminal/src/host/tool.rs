use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::protocol::{AgentReadProcessOutput, AgentRequest, ProcessId};
use vmux_ecs::{HostShell, ProcessAnchor};
use vmux_feature::manifest::FeaturePlugin;
use vmux_mcp::protocol::{McpExecution, McpRequest};

use vmux_tool::{AddedTool, ToolCommand, ToolDispatchSet, ToolQuery};

use super::{AgentRun, AgentRunWithPlacementOverride, AgentTerminalSend, PlacementMode};
use crate::driver::BlockingRun;
use vmux_layout::AgentPaneDirection;

pub struct TerminalToolPlugin;

impl Plugin for TerminalToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_systems(Update, (run, read, dispatch).in_set(ToolDispatchSet));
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
    beside: Option<String>,
    mode: Option<RunMode>,
}

impl Run {
    fn parse_target(
        value: Option<String>,
        field: &str,
        target: &str,
    ) -> Result<Option<ProcessId>, String> {
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            return Ok(None);
        };
        value
            .parse()
            .map(Some)
            .map_err(|_| format!("{field} is not a valid {target} id: {value}"))
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadTerminal {
    terminal: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct TerminalSend {
    text: String,
    terminal: Option<String>,
    enter: Option<bool>,
}

fn run(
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
    protocol_requests: Query<&McpRequest>,
) {
    for (entity, name, anchor, host_shell, args) in &requests {
        let command = ProcessAnchor::required(anchor, name.as_str()).and_then(|anchor| {
            let placement_override =
                args.mode.is_some() || args.direction.is_some() || args.beside.is_some();
            let mut command = args.command.clone();
            if command.trim().is_empty() {
                return Err("run.command is empty".to_string());
            }
            if let Some(interpreter) = args.shell.as_ref().filter(|value| !value.trim().is_empty())
            {
                command = vmux_mcp::host_quote::HostQuote::handing_to(
                    host_shell.map_or("", |shell| shell.0.as_str()),
                    interpreter,
                    &command,
                )?;
            }
            let direction = args
                .direction
                .map(Into::into)
                .unwrap_or(AgentPaneDirection::Right);
            let terminal = Run::parse_target(args.terminal.clone(), "run.terminal", "terminal")?;
            let beside = Run::parse_target(
                args.beside.clone().filter(|value| value != "self"),
                "run.beside",
                "page",
            )?;
            let mode = args.mode.map(Into::into).unwrap_or(PlacementMode::Auto);
            Ok((
                AgentRun {
                    anchor,
                    command,
                    direction,
                    focus: args.focus,
                    beside,
                    mode,
                    terminal,
                    done_marker: None,
                },
                placement_override,
            ))
        });
        match command {
            Ok((run, placement_override)) => {
                if let Ok(request) = protocol_requests.get(entity) {
                    commands
                        .entity(entity)
                        .insert(McpExecution::new(BlockingRun::execute(
                            run,
                            placement_override,
                            request.run_block_timeout,
                            request.profile.clone(),
                        )));
                } else {
                    let request = if placement_override {
                        AgentRequest::encode(&AgentRunWithPlacementOverride(run))
                    } else {
                        AgentRequest::encode(&run)
                    };
                    commands.entity(entity).insert(ToolCommand(request));
                }
            }
            Err(message) => {
                commands.entity(entity).insert(ToolCommand(Err(message)));
            }
        }
    }
}

fn read(mut commands: Commands, requests: Query<(Entity, &ReadTerminal), AddedTool<ReadTerminal>>) {
    for (entity, args) in &requests {
        let query = match args.terminal.parse() {
            Ok(process_id) => AgentRequest::encode(&AgentReadProcessOutput { process_id }),
            Err(_) => Err("read.terminal must be a valid terminal id".to_string()),
        };
        commands.entity(entity).insert(ToolQuery(query));
    }
}

fn dispatch(
    mut commands: Commands,
    requests: Query<(Entity, &TerminalSend), AddedTool<TerminalSend>>,
) {
    for (entity, args) in &requests {
        let text = if args.enter.unwrap_or(false) {
            format!("{}\r", args.text)
        } else {
            args.text.clone()
        };
        let command = if text.is_empty() {
            Err("terminal_send.text is empty".to_string())
        } else {
            AgentRequest::encode(&AgentTerminalSend {
                text,
                terminal: args.terminal.clone(),
            })
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}
