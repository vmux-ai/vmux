use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::AgentCommandResult;
use vmux_api::target::TargetSpec;
use vmux_contract::GlobalStartupDir;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_contract::layout::pane::{Pane, PaneSplit};
use vmux_contract::layout::space::FocusedSpace;
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::layout::target::LayoutTargets;
use vmux_contract::space::{SpaceWorkspaces, WorkspaceCwd};
use vmux_ecs::{KeyboardOwner, LastActivatedAt, PageMetadata};

use crate::LiveTerminal;
use crate::host::input_queue::TerminalProcessIndex;
use crate::settings::TerminalSettings;

pub use super::ShellMode as AgentShellMode;

#[vmux_api::agent]
pub struct AgentNewTerminalTab {
    pub cwd: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

#[vmux_api::agent]
pub struct AgentRunShell {
    pub command: String,
    pub cwd: String,
    pub mode: AgentShellMode,
}

#[vmux_api::agent]
pub struct AgentTerminalSend {
    pub text: String,
    pub terminal: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub raw_bytes: Option<Vec<u8>>,
}

pub(super) struct AgentTerminalPlugin;

impl Plugin for AgentTerminalPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            super::agent_run::AgentRunPlugin,
            AgentRequestRoutePlugin::<AgentNewTerminalTab>::default(),
            AgentRequestRoutePlugin::<AgentRunShell>::default(),
            AgentRequestRoutePlugin::<AgentTerminalSend>::default(),
        ))
        .add_message::<ProcessStackSpawnRequest>()
        .add_systems(
            Update,
            (open_tab, run_shell, send_to, respond_process_stack_spawn)
                .chain()
                .after(AgentRequestRouteSet),
        );
    }
}

#[derive(Message, Clone)]
struct ProcessStackSpawnRequest {
    pane: Entity,
    command: String,
    args: Vec<String>,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    activate: bool,
}

fn open_tab(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentNewTerminalTab>>,
    focus: FocusedStack,
    panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    active_space: FocusedSpace,
    startup_dirs: Query<
        (Option<&SpaceWorkspaces>, Option<&GlobalStartupDir>),
        Or<(With<SpaceWorkspaces>, With<GlobalStartupDir>)>,
    >,
    mut terminal_spawn: MessageWriter<super::TerminalStackSpawnRequest>,
    mut process_spawn: MessageWriter<ProcessStackSpawnRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let space_workspaces = startup_dirs.iter().find_map(|(ws, _)| ws);
    let global_startup_dir = startup_dirs.iter().find_map(|(_, dir)| dir);
    for request in requests.read() {
        let activate = !request.origin.is_agent();
        let result = match focus.pane.filter(|pane| panes.contains(*pane)) {
            None => AgentCommandResult::Error("no active pane".to_string()),
            Some(pane) => match WorkspaceCwd::try_from(request.payload.cwd.as_str()) {
                Err(message) => AgentCommandResult::Error(message.to_string()),
                Ok(cwd) => {
                    let cwd = Option::from(cwd).or_else(|| {
                        active_space.id().and_then(|space_id| {
                            WorkspaceCwd::startup_dir(
                                space_workspaces,
                                global_startup_dir,
                                space_id,
                            )
                        })
                    });
                    if request.payload.command.trim().is_empty() {
                        terminal_spawn.write(super::TerminalStackSpawnRequest {
                            pane,
                            cwd,
                            shell: None,
                            agent_run: false,
                            pending_input: None,
                            process_id: None,
                            activate,
                        });
                        AgentCommandResult::Ok
                    } else if let Some(cwd) = cwd {
                        process_spawn.write(ProcessStackSpawnRequest {
                            pane,
                            command: request.payload.command.clone(),
                            args: request.payload.args.clone(),
                            cwd,
                            env: request.payload.env.clone(),
                            activate,
                        });
                        AgentCommandResult::Ok
                    } else {
                        AgentCommandResult::Error(
                            "project directory is required to run a command".to_string(),
                        )
                    }
                }
            },
        };
        responses.write(request.reply.response(result));
    }
}

fn run_shell(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentRunShell>>,
    mut run: MessageWriter<super::RunShellRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        run.write(super::RunShellRequest {
            command: request.payload.command.clone(),
            cwd: request.payload.cwd.clone(),
            mode: request.payload.mode,
        });
        responses.write(request.reply.ok());
    }
}

fn send_to(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentTerminalSend>>,
    focus: FocusedStack,
    targets: LayoutTargets,
    process_index: Query<&TerminalProcessIndex>,
    terminals: Query<(Entity, &vmux_ecs::ProcessId, &ChildOf), LiveTerminal>,
    mut send: MessageWriter<super::TerminalSendRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let index = process_index.iter().next();
    for request in requests.read() {
        let explicit_terminal = request
            .payload
            .terminal
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let explicit_target = request
            .payload
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if explicit_terminal.is_some() && explicit_target.is_some() {
            responses.write(request.reply.response(AgentCommandResult::Error(
                "terminal_send accepts either terminal or target, not both".to_string(),
            )));
            continue;
        }
        if matches!(
            request.origin,
            vmux_contract::agent::CommandOrigin::Agent { .. }
        ) && explicit_terminal.is_none()
            && explicit_target.is_none()
        {
            responses.write(request.reply.response(AgentCommandResult::Error(
                "terminal_send requires an explicit terminal target".to_string(),
            )));
            continue;
        }
        let resolved_pid = if let Some(raw_target) = explicit_target {
            match TargetSpec::parse(raw_target)
                .map_err(|error| error.to_string())
                .and_then(|spec| targets.resolve(&spec, None).map_err(String::from))
                .and_then(|resolved| {
                    resolved
                        .process_id
                        .ok_or_else(|| format!("target '{raw_target}' has no terminal process"))
                }) {
                Ok(pid) => Some((pid, raw_target)),
                Err(error) => {
                    responses.write(request.reply.response(AgentCommandResult::Error(error)));
                    continue;
                }
            }
        } else if let Some(target) = explicit_terminal {
            let Ok(process_id) = target.parse::<vmux_ecs::ProcessId>() else {
                responses.write(request.reply.response(AgentCommandResult::Error(format!(
                    "terminal_send: invalid terminal id: {target}"
                ))));
                continue;
            };
            Some((process_id, target))
        } else {
            None
        };
        let resolved_terminal = if let Some((process_id, label)) = resolved_pid {
            let found = index
                .and_then(|idx| idx.by_process.get(&process_id).copied())
                .filter(|entity| terminals.contains(*entity))
                .or_else(|| {
                    terminals
                        .iter()
                        .find_map(|(entity, pid, _)| (*pid == process_id).then_some(entity))
                });
            if found.is_none() {
                responses.write(request.reply.response(AgentCommandResult::Error(format!(
                    "terminal_send: terminal not found: {label}"
                ))));
                continue;
            }
            Some(process_id.to_string())
        } else {
            let active = focus.stack.and_then(|stack| {
                terminals.iter().find_map(|(entity, _, child_of)| {
                    (child_of.parent() == stack).then_some(entity)
                })
            });
            if active.is_none() {
                responses.write(request.reply.response(AgentCommandResult::Error(
                    "terminal_send: no active terminal".to_string(),
                )));
                continue;
            }
            None
        };
        send.write(super::TerminalSendRequest {
            text: request.payload.text.clone(),
            terminal: resolved_terminal,
            raw_bytes: request.payload.raw_bytes.clone(),
        });
        responses.write(request.reply.ok());
    }
}

fn respond_process_stack_spawn(
    mut requests: PopulatedMessageReader<ProcessStackSpawnRequest>,
    settings: Query<&TerminalSettings>,
    mut commands: Commands,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    for request in requests.read() {
        let stack_ts = if request.activate {
            LastActivatedAt::now()
        } else {
            LastActivatedAt(0)
        };
        let stack = commands
            .spawn((
                vmux_contract::layout::stack::StackBundle::default(),
                stack_ts,
                ChildOf(request.pane),
            ))
            .id();
        let title = std::path::Path::new(&request.command)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&request.command)
            .to_string();
        commands.entity(stack).insert(PageMetadata {
            url: crate::TerminalPlugin::url().to_string(),
            title,
            bg_color: None,
            ..Default::default()
        });
        let launch = crate::launch::TerminalLaunch {
            command: request.command.clone(),
            args: request.args.clone(),
            cwd: request.cwd.to_string_lossy().to_string(),
            env: request.env.clone(),
        };
        let terminal = commands
            .spawn((
                super::TerminalBundle::with_cwd(settings, Some(&request.cwd)),
                ChildOf(stack),
            ))
            .id();
        commands.entity(terminal).insert((launch, KeyboardOwner));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Terminal;
    use vmux_contract::agent::{AgentReply, CommandOrigin};

    #[test]
    fn send_to_reports_error_when_target_terminal_is_missing() {
        let mut app = App::new();
        app.add_message::<AgentRequestMessage<AgentTerminalSend>>()
            .add_message::<super::super::TerminalSendRequest>()
            .add_message::<AgentCommandResponse>()
            .add_systems(Update, send_to);

        let missing = vmux_ecs::ProcessId::new();
        let req_id = vmux_api::protocol::AgentRequestId::new();
        app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply::new(req_id),
            origin: CommandOrigin::User,
            payload: AgentTerminalSend {
                text: "echo hi\r".into(),
                terminal: Some(missing.to_string()),
                target: None,
                raw_bytes: Some(b"echo hi\r".to_vec()),
            },
        });
        app.update();

        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<AgentCommandResponse>>()
            .drain()
            .collect();
        assert_eq!(responses.len(), 1);
        assert!(
            matches!(&responses[0].result, AgentCommandResult::Error(msg) if msg.contains("terminal not found")),
            "expected missing-terminal error, got: {:?}",
            responses[0].result
        );
        assert!(
            app.world_mut()
                .resource_mut::<Messages<super::super::TerminalSendRequest>>()
                .drain()
                .next()
                .is_none()
        );
    }

    #[test]
    fn send_to_resolves_layout_target_and_rejects_terminal_target_conflict() {
        let mut app = App::new();
        app.add_message::<AgentRequestMessage<AgentTerminalSend>>()
            .add_message::<super::super::TerminalSendRequest>()
            .add_message::<AgentCommandResponse>()
            .add_systems(Update, send_to);
        let space = app
            .world_mut()
            .spawn((
                vmux_contract::layout::space::Space,
                vmux_contract::layout::space::SpaceId("work".into()),
                Name::new("Work"),
                vmux_ecs::Active,
            ))
            .id();
        let tab = app
            .world_mut()
            .spawn((
                vmux_contract::layout::tab::Tab {
                    name: "shell".into(),
                    startup_dir: None,
                },
                vmux_ecs::Active,
                ChildOf(space),
            ))
            .id();
        let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
        let stack = app
            .world_mut()
            .spawn((
                vmux_contract::layout::stack::Stack::default(),
                ChildOf(pane),
            ))
            .id();
        let pid = vmux_ecs::ProcessId::new();
        app.world_mut().spawn((Terminal, pid, ChildOf(stack)));

        app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply::new(vmux_api::protocol::AgentRequestId::new()),
            origin: CommandOrigin::User,
            payload: AgentTerminalSend {
                text: "ls\r".into(),
                terminal: None,
                target: Some("Work:shell.0".into()),
                raw_bytes: Some(b"ls\r".to_vec()),
            },
        });
        app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply::new(vmux_api::protocol::AgentRequestId::new()),
            origin: CommandOrigin::User,
            payload: AgentTerminalSend {
                text: "ls\r".into(),
                terminal: Some(pid.to_string()),
                target: Some("Work:shell.0".into()),
                raw_bytes: Some(b"ls\r".to_vec()),
            },
        });
        app.update();

        let sent: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<super::super::TerminalSendRequest>>()
            .drain()
            .collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].terminal.as_deref(), Some(pid.to_string().as_str()));

        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<AgentCommandResponse>>()
            .drain()
            .collect();
        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0].result, AgentCommandResult::Ok);
        assert!(matches!(
            &responses[1].result,
            AgentCommandResult::Error(msg) if msg.contains("not both")
        ));
    }
}
