use bevy::prelude::*;
use serde::Deserialize;
use serde_json::json;
use vmux_api::protocol::{AgentReadProcessOutput, AgentRequest, ProcessId};
use vmux_ecs::{HostShell, ProcessAnchor};
use vmux_feature::manifest::FeaturePlugin;

use vmux_tool::{
    AddedTool, AsyncToolExecution, CliRenderedOutput, CliToolCompleted, CliToolRequest, CliToolSet,
    CompletedCliTool, ToolCommand, ToolDispatchSet, ToolExecutionContext, ToolQuery,
};

use super::host_quote::HostQuote;
use super::{AgentRun, AgentRunWithPlacementOverride, AgentTerminalSend, PlacementMode};
use crate::driver::BlockingRun;
use vmux_ecs::AgentPaneDirection;

pub struct TerminalToolPlugin;

impl Plugin for TerminalToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_systems(Update, (run, read, dispatch).in_set(ToolDispatchSet))
            .add_systems(Update, format_run.in_set(CliToolSet::Format));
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
    protocol_requests: Query<&ToolExecutionContext>,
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
                command = HostQuote::handing_to(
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
                        .insert(AsyncToolExecution::new(BlockingRun::execute(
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

fn format_run(
    requests: Query<(Entity, &CliToolRequest, &CliToolCompleted), CompletedCliTool>,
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
                CliToolRequest {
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
        let value: serde_json::Value = serde_json::from_str(rendered).unwrap();
        assert_eq!(value["terminal"], "term-1");
        assert_eq!(value["exit"], 0);
        assert_eq!(value["note"], "completed");
        assert_eq!(value["output"], "line 1\nline 2");
    }
}
