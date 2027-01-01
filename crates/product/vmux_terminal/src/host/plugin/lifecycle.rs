use crate::settings::{MAX_HISTORY_LIMIT, TerminalSettings, TerminalTheme};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::stack::{Stack, StackBundle};
use vmux_contract::layout::surface::WarmPageSpare;
use vmux_contract::page::PaneRestartRequest;
use vmux_contract::terminal::{TerminalSpawnRequest, TerminalSpawnTarget};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::PrewarmPage;
use vmux_ecs::{DomainSet, KeyboardOwner, PageMetadata, PipelinePlugin, PresentSet};
use vmux_manifest::manifest::FeatureManifest;
use vmux_process::LoginShellEnvironment;
use vmux_transport::{
    ServiceConnected, ServiceDetaching, ServiceMessageSet, ServicePersistent, ServiceRequest,
};

use super::TerminalPlugin;
use super::bundles::{
    AwaitingProcessCreated, DefaultTerminalShell, DetachOnRemove, PendingServiceCreate, RestartPty,
    SavedTerminalProcess, ShellOutputSeen, SpawnPlacedTerminal, TerminalBundle,
    TerminalRestartRequest, TerminalStackSpawnRequest, TerminalStackSpawnSet,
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
        app.add_plugins((PipelinePlugin, TerminalUpdatePlugin))
            .add_message::<PaneRestartRequest>()
            .add_systems(
                Update,
                respond_stack_spawn
                    .in_set(TerminalStackSpawnSet)
                    .after(ServiceMessageSet),
            )
            .add_systems(Update, respond_spawn.in_set(DomainSet::Domain))
            .add_systems(PostUpdate, forward_pane_restart.in_set(PresentSet::Layout))
            .add_systems(Update, prewarm)
            .add_systems(Update, (sync_launch_to_stack, sync_process_to_stack))
            .add_observer(seed_renderer)
            .add_observer(spawn_placed)
            .add_observer(restart)
            .add_observer(restart_pty)
            .add_observer(removed);
    }
}

fn prewarm(settings: Query<&TerminalSettings, Added<TerminalSettings>>, mut commands: Commands) {
    let Ok(settings) = settings.single() else {
        return;
    };
    let _ = LoginShellEnvironment::from(DefaultTerminalShell::from(settings).0);
    commands.spawn(PrewarmPage::renderer(TerminalPlugin::url(), "Terminal", 2));
}

fn seed_renderer(
    added: On<Add<WarmPageSpare>>,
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

fn sync_process_to_stack(
    terminals: Query<
        (&ChildOf, &ProcessId),
        (
            With<Terminal>,
            Without<crate::ProcessExited>,
            Changed<ProcessId>,
        ),
    >,
    exited: Query<&ChildOf, (With<Terminal>, Added<crate::ProcessExited>)>,
    stacks: Query<(), With<Stack>>,
    mut commands: Commands,
) {
    for (parent, process_id) in &terminals {
        if stacks.contains(parent.get()) {
            commands.entity(parent.get()).insert(SavedTerminalProcess {
                process_id: process_id.to_string(),
            });
        }
    }
    for parent in &exited {
        if stacks.contains(parent.get()) {
            commands
                .entity(parent.get())
                .remove::<SavedTerminalProcess>();
        }
    }
}

fn spawn_placed(
    event: On<SpawnPlacedTerminal>,
    stacks: Query<&ChildOf, With<Stack>>,
    terminals: Query<&ChildOf, With<Terminal>>,
    settings_q: Query<&TerminalSettings>,
    mut terminal_inputs: MessageWriter<QueueTerminalInput>,
    mut commands: Commands,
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
    let default_settings = TerminalSettings::default();
    let settings = settings_q.iter().next().unwrap_or(&default_settings);
    let terminal = commands
        .spawn((
            TerminalBundle::from((
                settings,
                event.request.cwd.as_deref(),
                event.request.shell.as_deref(),
            )),
            ChildOf(event.stack),
        ))
        .id();
    commands.entity(terminal).insert(KeyboardOwner);
    if settings.remain_on_exit {
        commands.entity(terminal).insert(crate::RetainOnProcessExit);
    }
    if event.request.agent_run {
        commands.entity(terminal).insert(crate::AgentRunTerminal);
    }
    if let Some(pid) = event.request.process_id {
        commands.entity(terminal).insert(pid);
    }
    if let Some(data) = event.request.pending_input.clone() {
        terminal_inputs.write(QueueTerminalInput { terminal, data });
    }
}

fn removed(
    trigger: On<Remove<ProcessId>>,
    pids: Query<(&ProcessId, Has<DetachOnRemove>)>,
    detaching: Option<Res<ServiceDetaching>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event_target();
    let Ok((process_id, detach_on_remove)) = pids.get(entity) else {
        return;
    };
    let message = if detach_on_remove || detaching.is_some() {
        ClientMessage::DetachProcess {
            process_id: *process_id,
        }
    } else {
        ClientMessage::KillProcess {
            process_id: *process_id,
        }
    };
    service_requests.write(ServiceRequest(message));
}

fn respond_spawn(
    mut reader: PopulatedMessageReader<TerminalSpawnRequest>,
    mut commands: Commands,
    settings: Query<&TerminalSettings>,
    child_of_q: Query<&ChildOf>,
    stacks: Query<(), With<Stack>>,
    panes: Query<(), With<Pane>>,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    for req in reader.read() {
        match req.target {
            TerminalSpawnTarget::Detached => {}
            TerminalSpawnTarget::Stack(stack) if !stacks.contains(stack) => continue,
            TerminalSpawnTarget::NewStackInPane(pane) if !panes.contains(pane) => continue,
            TerminalSpawnTarget::Stack(_) | TerminalSpawnTarget::NewStackInPane(_) => {}
        }
        let term_e = commands
            .spawn(TerminalBundle::from((settings, req.cwd.as_deref())))
            .id();
        commands.entity(term_e).insert(KeyboardOwner);
        if settings.remain_on_exit {
            commands.entity(term_e).insert(crate::RetainOnProcessExit);
        }
        let (stack_e, requested_pane) = match req.target {
            TerminalSpawnTarget::Detached => continue,
            TerminalSpawnTarget::Stack(stack) => (stack, None),
            TerminalSpawnTarget::NewStackInPane(pane) => (
                commands
                    .spawn((
                        StackBundle::default(),
                        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                        ChildOf(pane),
                    ))
                    .id(),
                Some(pane),
            ),
        };
        if let Some(mut metadata) = req.metadata.clone() {
            let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
            if metadata.url.is_empty()
                && let Some(url) = manifest.pages.first().map(|page| page.url.clone())
            {
                metadata.url = url;
            }
            commands.entity(stack_e).try_insert(metadata);
        }
        commands.entity(term_e).insert(ChildOf(stack_e));
        commands
            .entity(stack_e)
            .try_insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        match requested_pane {
            Some(pane) => {
                commands
                    .entity(pane)
                    .try_insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
            }
            None => {
                if let Ok(parent) = child_of_q.get(stack_e) {
                    commands
                        .entity(parent.0)
                        .try_insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
                }
            }
        }
    }
}

fn respond_stack_spawn(
    mut reader: PopulatedMessageReader<TerminalStackSpawnRequest>,
    settings_q: Query<&TerminalSettings>,
    mut terminal_inputs: MessageWriter<QueueTerminalInput>,
    mut commands: Commands,
) {
    let default_settings = TerminalSettings::default();
    let settings = settings_q.iter().next().unwrap_or(&default_settings);
    for request in reader.read() {
        let stack_ts = if request.activate {
            LastActivatedAt(vmux_ecs::UnixMillis::now().0)
        } else {
            LastActivatedAt(0)
        };
        let stack = commands
            .spawn((StackBundle::default(), stack_ts, ChildOf(request.pane)))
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
        commands.entity(stack).insert(PageMetadata {
            url: TerminalPlugin::url().to_string(),
            title,
            bg_color: None,
            ..Default::default()
        });
        let terminal = commands
            .spawn((
                TerminalBundle::from((settings, request.cwd.as_deref(), request.shell.as_deref())),
                ChildOf(stack),
            ))
            .id();
        commands.entity(terminal).insert(KeyboardOwner);
        if settings.remain_on_exit {
            commands.entity(terminal).insert(crate::RetainOnProcessExit);
        }
        if request.agent_run {
            commands.entity(terminal).insert(crate::AgentRunTerminal);
        }
        if let Some(pid) = request.process_id {
            commands.entity(terminal).insert(pid);
        }
        if let Some(data) = request.pending_input.clone() {
            terminal_inputs.write(QueueTerminalInput { terminal, data });
        }
    }
}

fn forward_pane_restart(
    mut requests: PopulatedMessageReader<PaneRestartRequest>,
    terminals: Query<(), With<Terminal>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if terminals.contains(request.entity) {
            commands.trigger(RestartPty {
                entity: request.entity,
            });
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
    persistent_service: Query<(), With<ServicePersistent>>,
    settings: Query<&TerminalSettings>,
    mut commands: Commands,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event().entity;
    let Ok((mut pid, mut meta, mut launch, grid, agent_run)) = q.get_mut(entity) else {
        return;
    };
    let Ok(settings) = settings.single() else {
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
            let shell = TerminalTheme::from((settings, settings.default_theme.as_str())).shell;
            (shell, vec![], String::new(), Vec::new())
        }
    };
    if agent_run {
        let _ = LoginShellEnvironment::from((
            &mut env,
            DefaultTerminalShell::from(settings).0.as_str(),
        ));
    }

    let (cols, rows) = grid.map(|g| (g.cols, g.rows)).unwrap_or((80, 24));
    let new_id = ProcessId::default();
    let is_connected = connected.is_some();
    if is_connected {
        let mut process_env = env.clone();
        process_env.push(("VMUX_PROCESS_ID".into(), new_id.to_string()));
        let history_limit = Some(settings.history_limit.min(MAX_HISTORY_LIMIT) as u32);
        service_requests.write(ServiceRequest(ClientMessage::CreateProcess {
            process_id: new_id,
            command: command.clone(),
            args: args.clone(),
            cwd: cwd.clone(),
            env: process_env,
            cols,
            rows,
            persistent: !persistent_service.is_empty(),
            history_limit,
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
    use bevy_ecs::message::Messages;

    use super::super::tests::test_settings;
    use crate::host::input_queue::{InputQueuePlugin, PendingInputProbe};
    use vmux_test::Driver;

    #[test]
    fn terminal_stack_spawn_uses_requested_shell() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_plugins(InputQueuePlugin)
            .add_message::<TerminalStackSpawnRequest>()
            .add_systems(Update, respond_stack_spawn);
        app.world_mut().spawn(test_settings());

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
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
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
            PendingInputProbe::pending_input(app.world_mut(), entity),
            [b"queued\r".to_vec()]
        );
    }

    #[test]
    fn respond_spawn_ignores_despawned_pane_and_stack_targets() {
        let mut app = App::new();
        app.add_message::<TerminalSpawnRequest>()
            .add_systems(Update, respond_spawn);
        app.world_mut().spawn(test_settings());
        let dead_pane = app.world_mut().spawn(Pane).id();
        let dead_stack = app.world_mut().spawn(StackBundle::default()).id();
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

    #[test]
    fn respond_spawn_populates_empty_metadata_url_from_feature_manifest() {
        let mut app = App::new();
        app.add_message::<TerminalSpawnRequest>()
            .add_systems(Update, respond_spawn);
        app.world_mut().spawn(test_settings());
        let pane = app.world_mut().spawn(Pane).id();

        app.world_mut().write_message(TerminalSpawnRequest {
            cwd: None,
            metadata: Some(PageMetadata {
                title: "Terminal (/tmp)".to_string(),
                ..Default::default()
            }),
            target: TerminalSpawnTarget::NewStackInPane(pane),
        });
        app.update();

        let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
        let expected = manifest
            .pages
            .first()
            .expect("terminal feature declares a page")
            .url
            .clone();
        let mut stacks = app
            .world_mut()
            .query_filtered::<&PageMetadata, With<Stack>>();
        let metadata = stacks.single(app.world()).expect("stack metadata inserted");
        assert_eq!(metadata.url, expected);
        assert_eq!(metadata.title, "Terminal (/tmp)");
    }

    #[test]
    fn removed_sends_kill_on_explicit_close_and_detach_when_detaching() {
        let mut app = App::new();
        app.add_message::<ServiceRequest>().add_observer(removed);

        let closed_pid = ProcessId::default();
        let closed = app.world_mut().spawn((Terminal, closed_pid)).id();
        let detached_pid = ProcessId::default();
        let detached = app
            .world_mut()
            .spawn((Terminal, detached_pid, DetachOnRemove))
            .id();

        app.world_mut().entity_mut(closed).despawn();
        app.world_mut().entity_mut(detached).despawn();

        let requests: Vec<_> = Driver(&mut app)
            .drain_messages::<ServiceRequest>()
            .into_iter()
            .map(|req| req.0)
            .collect();
        assert!(matches!(
            requests.as_slice(),
            [
                ClientMessage::KillProcess { process_id: p1 },
                ClientMessage::DetachProcess { process_id: p2 },
            ] if *p1 == closed_pid && *p2 == detached_pid
        ));

        let global_detach_pid = ProcessId::default();
        let global_detached = app.world_mut().spawn((Terminal, global_detach_pid)).id();
        app.insert_resource(ServiceDetaching);
        app.world_mut().entity_mut(global_detached).despawn();

        let requests: Vec<_> = Driver(&mut app)
            .drain_messages::<ServiceRequest>()
            .into_iter()
            .map(|req| req.0)
            .collect();
        assert!(matches!(
            requests.as_slice(),
            [ClientMessage::DetachProcess { process_id }] if *process_id == global_detach_pid
        ));
    }
}
