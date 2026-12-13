use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_command::ReadCommandRequests;
use vmux_ecs::service::{ServiceConnected, ServiceMessageSet, ServiceRequest};
use vmux_ecs::terminal::{TerminalSpawnRequest, TerminalSpawnTarget};
use vmux_ecs::{KeyboardOwner, PageMetadata};
use vmux_history::LastActivatedAt;
use vmux_layout::pane::Pane;
use vmux_layout::stack::Stack;
use vmux_setting::{AppSettings, TerminalTheme};

use super::TerminalPlugin;
use super::bundles::{
    AwaitingProcessCreated, PendingServiceCreate, RestartPty, ShellOutputSeen, SpawnPlacedTerminal,
    TerminalBundle, TerminalRestartRequest, TerminalStackSpawnRequest, TerminalStackSpawnSet,
};
use super::update::TerminalUpdatePlugin;
use crate::Terminal;
use crate::host::input_queue::QueueTerminalInput;
use crate::host::mouse::TerminalMouseState;
use crate::host::process_control::TerminalGridSize;
use crate::host::state::{TerminalCopyMode, TerminalMode, TerminalShortcutState};
use crate::launch::TerminalLaunch;

pub(super) struct TerminalServicePlugin;

impl Plugin for TerminalServicePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(TerminalUpdatePlugin)
            .add_systems(
                Update,
                respond_stack_spawn
                    .in_set(TerminalStackSpawnSet)
                    .after(ServiceMessageSet),
            )
            .add_systems(Update, respond_spawn.in_set(ReadCommandRequests))
            .add_systems(Update, prewarm.run_if(resource_added::<AppSettings>))
            .add_systems(Update, sync_launch_to_stack)
            .add_observer(seed_renderer)
            .add_observer(spawn_placed)
            .add_observer(restart)
            .add_observer(restart_pty)
            .add_observer(removed);
    }
}

fn prewarm(settings: Res<AppSettings>, mut commands: Commands) {
    vmux_process::LoginShellEnvironment::prewarm(TerminalBundle::default_shell(&settings));
    commands.spawn(vmux_ecs::page::PrewarmPage::renderer(
        TerminalPlugin::url(),
        "Terminal",
        2,
    ));
}

fn seed_renderer(
    added: On<Add<vmux_layout::warm_page::WarmPageSpare>>,
    pages: Query<&PageMetadata, Without<Terminal>>,
    mut commands: Commands,
) {
    if pages
        .get(added.entity)
        .is_ok_and(|page| page.url == TerminalPlugin::url())
    {
        commands.entity(added.entity).insert(Terminal);
    }
}

fn sync_launch_to_stack(
    terminals: Query<(&ChildOf, &TerminalLaunch), (With<Terminal>, Changed<TerminalLaunch>)>,
    stacks: Query<(), With<Stack>>,
    mut commands: Commands,
) {
    for (parent, launch) in &terminals {
        if stacks.contains(parent.get()) {
            commands.entity(parent.get()).insert(launch.clone());
        }
    }
}

fn spawn_placed(
    event: On<SpawnPlacedTerminal>,
    stacks: Query<&ChildOf, With<Stack>>,
    terminals: Query<&ChildOf, With<Terminal>>,
    mut spawn: SpawnTerminals,
) {
    if stacks
        .get(event.stack)
        .map_or(true, |parent| parent.parent() != event.request.pane)
        || terminals
            .iter()
            .any(|parent| parent.parent() == event.stack)
    {
        return;
    }
    spawn.spawn(event.stack, &event.request);
}

fn removed(
    trigger: On<Remove<ProcessId>>,
    pids: Query<&ProcessId>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event_target();
    let Ok(process_id) = pids.get(entity) else {
        return;
    };
    service_requests.write(ServiceRequest(ClientMessage::KillProcess {
        process_id: *process_id,
    }));
}

fn respond_spawn(
    mut reader: MessageReader<TerminalSpawnRequest>,
    mut commands: Commands,
    settings: Res<AppSettings>,
    child_of_q: Query<&ChildOf>,
    stacks: Query<(), With<Stack>>,
    panes: Query<(), With<Pane>>,
) {
    for req in reader.read() {
        match req.target {
            TerminalSpawnTarget::Detached => {}
            TerminalSpawnTarget::Stack(stack) if !stacks.contains(stack) => continue,
            TerminalSpawnTarget::NewStackInPane(pane) if !panes.contains(pane) => continue,
            TerminalSpawnTarget::Stack(_) | TerminalSpawnTarget::NewStackInPane(_) => {}
        }
        let term_e = commands
            .spawn(TerminalBundle::with_cwd(&settings, req.cwd.as_deref()))
            .id();
        commands.entity(term_e).insert(KeyboardOwner);
        let (stack_e, requested_pane) = match req.target {
            TerminalSpawnTarget::Detached => continue,
            TerminalSpawnTarget::Stack(stack) => (stack, None),
            TerminalSpawnTarget::NewStackInPane(pane) => (
                commands
                    .spawn((Stack::bundle(), LastActivatedAt::now(), ChildOf(pane)))
                    .id(),
                Some(pane),
            ),
        };
        if let Some(metadata) = req.metadata.clone() {
            commands.entity(stack_e).try_insert(metadata);
        }
        commands.entity(term_e).insert(ChildOf(stack_e));
        commands.entity(stack_e).try_insert(LastActivatedAt::now());
        match requested_pane {
            Some(pane) => {
                commands.entity(pane).try_insert(LastActivatedAt::now());
            }
            None => {
                if let Ok(parent) = child_of_q.get(stack_e) {
                    commands.entity(parent.0).try_insert(LastActivatedAt::now());
                }
            }
        }
    }
}

fn respond_stack_spawn(
    mut reader: MessageReader<TerminalStackSpawnRequest>,
    mut spawn: SpawnTerminals,
) {
    for request in reader.read() {
        let stack_ts = if request.activate {
            LastActivatedAt::now()
        } else {
            LastActivatedAt(0)
        };
        let stack = spawn
            .commands
            .spawn((Stack::bundle(), stack_ts, ChildOf(request.pane)))
            .id();
        let title = request
            .cwd
            .as_ref()
            .map(|cwd| {
                let label = cwd
                    .file_name()
                    .and_then(|name| name.to_str())
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| vmux_path::DisplayPath::project(cwd));
                format!("Terminal ({label})")
            })
            .unwrap_or_else(|| "Terminal".to_string());
        spawn.commands.entity(stack).insert(PageMetadata {
            url: TerminalPlugin::url().to_string(),
            title,
            bg_color: None,
            ..default()
        });
        spawn.spawn(stack, request);
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct SpawnTerminals<'w, 's> {
    settings: Res<'w, AppSettings>,
    terminal_inputs: MessageWriter<'w, QueueTerminalInput>,
    commands: Commands<'w, 's>,
}

impl SpawnTerminals<'_, '_> {
    fn spawn(&mut self, stack: Entity, request: &TerminalStackSpawnRequest) {
        let terminal = self
            .commands
            .spawn((
                TerminalBundle::with_shell(
                    &self.settings,
                    request.cwd.as_deref(),
                    request.shell.as_deref(),
                ),
                ChildOf(stack),
            ))
            .id();
        self.commands.entity(terminal).insert(KeyboardOwner);
        if request.agent_run {
            self.commands
                .entity(terminal)
                .insert(crate::AgentRunTerminal);
        }
        if let Some(pid) = request.process_id {
            self.commands.entity(terminal).insert(pid);
        }
        if let Some(data) = request.pending_input.clone() {
            self.terminal_inputs
                .write(QueueTerminalInput { terminal, data });
        }
    }
}

fn restart(trigger: On<TerminalRestartRequest>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .remove::<(ShellOutputSeen, crate::ProcessExited)>()
        .insert((
            AwaitingProcessCreated,
            TerminalMode::default(),
            TerminalCopyMode::default(),
            TerminalShortcutState::default(),
            TerminalMouseState::default(),
        ));
}

fn restart_pty(
    trigger: On<RestartPty>,
    mut q: Query<(
        &mut ProcessId,
        &mut PageMetadata,
        Option<&mut TerminalLaunch>,
        Option<&TerminalGridSize>,
        Has<crate::AgentRunTerminal>,
    )>,
    connected: Option<Single<(), With<ServiceConnected>>>,
    settings: Res<AppSettings>,
    mut commands: Commands,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event().entity;
    let Ok((mut pid, mut meta, mut launch, grid, agent_run)) = q.get_mut(entity) else {
        return;
    };

    service_requests.write(ServiceRequest(ClientMessage::KillProcess {
        process_id: *pid,
    }));

    let (command, args, cwd, mut env) = match launch.as_deref() {
        Some(l) => (
            l.command.clone(),
            l.args.clone(),
            l.cwd.clone(),
            l.env.clone(),
        ),
        None => {
            let shell = settings
                .terminal
                .as_ref()
                .map(|t| t.resolve_theme(&t.default_theme).shell)
                .unwrap_or_else(TerminalTheme::default_shell);
            (shell, vec![], String::new(), Vec::new())
        }
    };
    if agent_run {
        vmux_process::LoginShellEnvironment::merge(
            &mut env,
            &TerminalBundle::default_shell(&settings),
        );
    }

    let (cols, rows) = grid.map(|g| (g.cols, g.rows)).unwrap_or((80, 24));
    let new_id = ProcessId::new();
    let is_connected = connected.is_some();
    if is_connected {
        let mut process_env = env.clone();
        process_env.push(("VMUX_PROCESS_ID".into(), new_id.to_string()));
        service_requests.write(ServiceRequest(ClientMessage::CreateProcess {
            process_id: new_id,
            command: command.clone(),
            args: args.clone(),
            cwd: cwd.clone(),
            env: process_env,
            cols,
            rows,
        }));
    }

    *pid = new_id;
    commands.trigger(TerminalRestartRequest { terminal: entity });
    if !is_connected {
        commands
            .entity(entity)
            .remove::<AwaitingProcessCreated>()
            .insert(PendingServiceCreate);
    }
    if let Some(l) = launch.as_mut() {
        l.args = args;
    } else {
        meta.url = TerminalPlugin::url().to_string();
        let id = new_id.to_string();
        meta.title = format!("Terminal ({})", id.get(..8).unwrap_or(&id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::message::Messages;

    use super::super::tests::test_settings;
    use crate::host::input_queue::InputQueuePlugin;

    #[test]
    fn terminal_stack_spawn_uses_requested_shell() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins(InputQueuePlugin)
            .add_message::<TerminalStackSpawnRequest>()
            .insert_resource(test_settings())
            .add_systems(Update, respond_stack_spawn);

        let pane = app.world_mut().spawn_empty().id();
        app.world_mut()
            .resource_mut::<Messages<TerminalStackSpawnRequest>>()
            .write(TerminalStackSpawnRequest {
                pane,
                cwd: None,
                shell: Some("/bin/agent-sh".to_string()),
                agent_run: true,
                pending_input: None,
                process_id: None,
                activate: false,
            });
        app.update();

        let mut launches = app
            .world_mut()
            .query_filtered::<(Entity, &TerminalLaunch), With<Terminal>>();
        let (terminal, launch) = launches.iter(app.world()).next().expect("terminal spawned");
        assert_eq!(launch.command, "/bin/agent-sh");
        assert!(
            app.world()
                .get::<crate::AgentRunTerminal>(terminal)
                .is_some()
        );
    }

    #[test]
    fn restart_state_clears_shell_output_seen_and_preserves_pending_input() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputQueuePlugin))
            .add_observer(restart);
        let entity = app.world_mut().spawn((Terminal, ShellOutputSeen)).id();
        app.world_mut().write_message(QueueTerminalInput {
            terminal: entity,
            data: b"queued\r".to_vec(),
        });
        app.update();

        app.world_mut()
            .run_system_cached_with(
                |In(entity): In<Entity>, mut commands: Commands| {
                    commands.trigger(TerminalRestartRequest { terminal: entity });
                },
                entity,
            )
            .unwrap();

        assert!(app.world().get::<ShellOutputSeen>(entity).is_none());
        assert!(app.world().get::<AwaitingProcessCreated>(entity).is_some());
        assert_eq!(
            crate::host::input_queue::PendingInputProbe::pending_input(app.world_mut(), entity),
            [b"queued\r".to_vec()]
        );
    }

    #[test]
    fn respond_spawn_ignores_despawned_pane_and_stack_targets() {
        let mut app = App::new();
        app.insert_resource(test_settings())
            .add_message::<TerminalSpawnRequest>()
            .add_systems(Update, respond_spawn);
        let dead_pane = app.world_mut().spawn(Pane).id();
        let dead_stack = app.world_mut().spawn(Stack::bundle()).id();
        app.world_mut().entity_mut(dead_pane).despawn();
        app.world_mut().entity_mut(dead_stack).despawn();

        app.world_mut().write_message(TerminalSpawnRequest {
            cwd: None,
            metadata: None,
            target: TerminalSpawnTarget::NewStackInPane(dead_pane),
        });
        app.world_mut().write_message(TerminalSpawnRequest {
            cwd: None,
            metadata: None,
            target: TerminalSpawnTarget::Stack(dead_stack),
        });
        app.update();

        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Terminal>>()
                .iter(app.world())
                .count(),
            0
        );
    }
}
