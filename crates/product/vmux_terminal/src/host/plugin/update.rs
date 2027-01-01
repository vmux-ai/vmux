use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_log::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::layout::{
    CloseRequiresConfirmation, CloseStackReason, CloseStackRequest, FocusedSpace, SpaceHierarchy,
    TabHierarchy,
};
use vmux_contract::space::{BOOTSTRAP_SPACE_ID, SpaceWorkspaces, WorkspaceCwd};
use vmux_contract::{GlobalStartupDir, event::TerminalUiState, notify::BellReceived};
use vmux_ecs::{DomainSet, PipelinePlugin, UiStateWrite, ui::UiIpcReady};
use vmux_process::LoginShellEnvironment;
use vmux_transport::{
    ServiceConnected, ServiceMessageSet, ServicePersistent, ServiceRequest, ServiceUnavailable,
};

use crate::settings::{MAX_HISTORY_LIMIT, TerminalSettings};

use super::bundles::{
    AwaitingProcessCreated, CommandLifecycleEvent, DefaultTerminalShell, OscTitleChanged,
    PendingServiceAttach, PendingServiceCreate, ProcessExitedEvent, ShellOutputSeen,
    TerminalRestartRequest,
};
use super::controls::TerminalControlsPlugin;
use super::opening::TerminalOpeningPlugin;
use crate::event::ServiceUnavailableEvent;
use crate::host::process_control::{PendingTerminalSnapshot, TerminalGridSize};
use crate::host::service::{
    ServiceIngressPlugin, TerminalProcessCreateFailed, TerminalProcessCreated,
    TerminalServiceError, TerminalViewportUpdate,
};
use crate::host::state::{TerminalCopyMode, TerminalMode, TerminalShortcutState};
use crate::host::{
    directory::DirectoryPlugin, input_queue::TerminalProcessIndex, link::LinkAnnotations,
    mouse::TerminalMouseState,
};
use crate::launch::TerminalLaunch;
use crate::pid::Pid;
use crate::{ProcessExited, RetainOnProcessExit, Terminal};

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ServiceSyncSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TerminalUpdatePhase {
    Prepare,
    Dispatch,
}

pub(super) struct TerminalUpdatePlugin;

impl Plugin for TerminalUpdatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            ServiceIngressPlugin,
            DirectoryPlugin,
            TerminalOpeningPlugin,
            TerminalControlsPlugin,
        ))
        .add_message::<ProcessExitedEvent>()
        .add_message::<CommandLifecycleEvent>()
        .add_message::<OscTitleChanged>()
        .add_message::<BellReceived>()
        .configure_sets(
            Update,
            (
                (TerminalUpdatePhase::Prepare, TerminalUpdatePhase::Dispatch)
                    .chain()
                    .in_set(ServiceSyncSet),
                TerminalUpdatePhase::Dispatch
                    .after(ServiceMessageSet)
                    .in_set(DomainSet::Command),
            ),
        )
        .add_systems(
            Update,
            (
                (publish_service_status, resolve_pending_cwd)
                    .chain()
                    .in_set(TerminalUpdatePhase::Prepare),
                (
                    (
                        recover_on_service_reconnect,
                        ApplyDeferred,
                        send_create_requests,
                        send_attach_requests,
                    )
                        .chain(),
                    apply_process_start,
                    apply_viewport_updates,
                    apply_process_exits,
                    apply_service_errors,
                )
                    .in_set(TerminalUpdatePhase::Dispatch),
            ),
        );
    }
}

fn publish_service_status(
    connected: Query<(), Added<ServiceConnected>>,
    unavailable: Query<&ServiceUnavailable, Changed<ServiceUnavailable>>,
    terminals: Query<Entity, With<Terminal>>,
    mut commands: Commands,
) {
    let mut messages = Vec::new();
    if !connected.is_empty() {
        messages.push(String::new());
    }
    for entry in &unavailable {
        messages.push(entry.0.clone());
    }
    for message in messages {
        let event = ServiceUnavailableEvent { message };
        for entity in &terminals {
            commands.trigger(UiStateWrite::<TerminalUiState>::from_event(entity, &event));
        }
    }
}

fn resolve_pending_cwd(
    mut pending: Populated<
        (Entity, &mut TerminalLaunch),
        (With<Terminal>, With<PendingServiceCreate>),
    >,
    tabs: TabHierarchy,
    space_hierarchy: SpaceHierarchy,
    space_workspaces: Query<&SpaceWorkspaces>,
    global_startup_dir: Query<&GlobalStartupDir>,
    active_space: FocusedSpace,
) {
    let ws = space_workspaces.iter().next();
    let global = global_startup_dir.iter().next();
    for (entity, mut launch) in &mut pending {
        if !launch.cwd.is_empty() {
            continue;
        }
        let space_id = space_hierarchy
            .id(entity)
            .or_else(|| active_space.id().map(str::to_string));
        let space_id = space_id.as_deref().unwrap_or(BOOTSTRAP_SPACE_ID);
        if let Ok(cwd) =
            WorkspaceCwd::try_from((ws, global, space_id, tabs.startup_dir(entity).as_deref()))
            && let Some(cwd) = Option::<PathBuf>::from(cwd)
        {
            launch.cwd = cwd.to_string_lossy().into_owned();
        }
    }
}

fn recover_on_service_reconnect(
    reconnected: Query<(), Added<ServiceConnected>>,
    mut disconnected: RemovedComponents<ServiceConnected>,
    awaiting_create: Query<Entity, (With<Terminal>, With<AwaitingProcessCreated>)>,
    live_terminals: Query<
        Entity,
        (
            With<Terminal>,
            With<ProcessId>,
            Without<PendingServiceCreate>,
            Without<AwaitingProcessCreated>,
            Without<PendingServiceAttach>,
            Without<ProcessExited>,
        ),
    >,
    mut commands: Commands,
) {
    let did_disconnect = disconnected.read().next().is_some();
    let did_reconnect = !reconnected.is_empty();
    if !did_disconnect && !did_reconnect {
        return;
    }
    for entity in &awaiting_create {
        commands
            .entity(entity)
            .remove::<AwaitingProcessCreated>()
            .insert(PendingServiceCreate);
    }
    if did_reconnect {
        for entity in &live_terminals {
            commands.entity(entity).insert(PendingServiceAttach);
        }
    }
}

fn send_create_requests(
    pending_create: Populated<
        (
            Entity,
            &ProcessId,
            &TerminalLaunch,
            Option<&TerminalGridSize>,
            Has<crate::AgentRunTerminal>,
        ),
        (With<Terminal>, With<PendingServiceCreate>),
    >,
    awaiting_create: Query<(), (With<Terminal>, With<AwaitingProcessCreated>)>,
    connected: Option<Single<(), With<ServiceConnected>>>,
    persistent_service: Query<(), With<ServicePersistent>>,
    settings: Query<&TerminalSettings>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if connected.is_none() {
        return;
    }
    let Ok(settings) = settings.single() else {
        return;
    };

    let persistent = !persistent_service.is_empty();
    let create_budget =
        PendingServiceCreate::MAX_CONCURRENT.saturating_sub(awaiting_create.iter().count());
    for (entity, process_id, launch, grid, agent_run) in pending_create.iter().take(create_budget) {
        let mut env = launch.env.clone();
        if agent_run {
            let _ = LoginShellEnvironment::from((
                &mut env,
                DefaultTerminalShell::from(settings).0.as_str(),
            ));
        }
        env.push(("VMUX_PROCESS_ID".into(), process_id.to_string()));
        let history_limit = Some(settings.history_limit.min(MAX_HISTORY_LIMIT) as u32);
        service_requests.write(ServiceRequest(ClientMessage::CreateProcess {
            process_id: *process_id,
            command: launch.command.clone(),
            args: launch.args.clone(),
            cwd: launch.cwd.clone(),
            env,
            cols: grid.map(|grid| grid.cols).unwrap_or(80),
            rows: grid.map(|grid| grid.rows).unwrap_or(24),
            persistent,
            history_limit,
        }));
        commands
            .entity(entity)
            .remove::<PendingServiceCreate>()
            .insert(AwaitingProcessCreated);
    }
}

fn send_attach_requests(
    pending_attach: Query<
        (Entity, &ProcessId, Option<&TerminalGridSize>),
        (With<Terminal>, With<PendingServiceAttach>),
    >,
    connected: Option<Single<(), With<ServiceConnected>>>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if connected.is_none() {
        return;
    }

    for (entity, pid, grid) in &pending_attach {
        service_requests.write(ServiceRequest(ClientMessage::AttachProcess {
            process_id: *pid,
        }));
        if let Some(grid) = grid {
            service_requests.write(ServiceRequest(ClientMessage::ResizeProcess {
                process_id: *pid,
                cols: grid.cols,
                rows: grid.rows,
            }));
        }
        service_requests.write(ServiceRequest(ClientMessage::RequestSnapshot {
            process_id: *pid,
        }));
        commands.entity(entity).remove::<PendingServiceAttach>();
    }
}

fn apply_process_start(
    grids: Query<&TerminalGridSize>,
    mut created: MessageReader<TerminalProcessCreated>,
    mut failed: MessageReader<TerminalProcessCreateFailed>,
    awaiting_create: Query<
        (Option<&ChildOf>, Has<RetainOnProcessExit>),
        (With<Terminal>, With<AwaitingProcessCreated>),
    >,
    process_index: Single<&TerminalProcessIndex>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut stack_close_requests: Option<MessageWriter<CloseStackRequest>>,
    mut commands: Commands,
) {
    for created in created.read() {
        let entity = process_index
            .by_process
            .get(&created.process_id)
            .copied()
            .filter(|entity| awaiting_create.contains(*entity));
        if let Some(entity) = entity {
            service_requests.write(ServiceRequest(ClientMessage::AttachProcess {
                process_id: created.process_id,
            }));
            if let Ok(grid) = grids.get(entity) {
                service_requests.write(ServiceRequest(ClientMessage::ResizeProcess {
                    process_id: created.process_id,
                    cols: grid.cols,
                    rows: grid.rows,
                }));
            }
            commands
                .entity(entity)
                .insert(created.process_id)
                .insert(Pid(created.pid))
                .remove::<AwaitingProcessCreated>();
        } else {
            bevy_log::warn!(
                "ProcessCreated for unknown process_id {}; dropping",
                created.process_id
            );
        }
    }

    for failed in failed.read() {
        bevy_log::warn!("service failed to create process: {}", failed.reason);
        if let Some(entity) = process_index
            .by_process
            .get(&failed.process_id)
            .copied()
            .filter(|entity| awaiting_create.contains(*entity))
        {
            if let Ok((Some(child_of), retain_on_exit)) = awaiting_create.get(entity)
                && !retain_on_exit
                && let Some(ref mut writer) = stack_close_requests
            {
                writer.write(CloseStackRequest {
                    stack: child_of.get(),
                    reason: CloseStackReason::ByUser,
                });
            }
            commands.entity(entity).despawn();
        }
    }
}

fn apply_viewport_updates(
    mut updates: PopulatedMessageReader<TerminalViewportUpdate>,
    terminals: Query<
        (Has<UiIpcReady>, Option<&vmux_ecs::Cwd>),
        (
            With<Terminal>,
            Or<(Without<ProcessExited>, With<RetainOnProcessExit>)>,
            Without<AwaitingProcessCreated>,
        ),
    >,
    process_index: Single<&TerminalProcessIndex>,
    output_seen: Query<(), With<ShellOutputSeen>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for update in updates.read() {
        let Some(entity) = process_index.by_process.get(&update.process_id).copied() else {
            continue;
        };
        let Ok((surface_ready, cwd)) = terminals.get(entity) else {
            continue;
        };
        if !output_seen.contains(entity) {
            let has_content = update
                .patch
                .changed_lines
                .iter()
                .any(|(_, line)| line.spans.iter().any(|span| !span.text.trim().is_empty()));
            if has_content && update.patch.cursor.col > 0 {
                commands.entity(entity).insert(ShellOutputSeen);
            }
        }
        let can_emit = surface_ready
            || browsers
                .as_ref()
                .is_some_and(|browsers| can_emit_to(browsers, &entity));
        if !can_emit {
            if update.request_snapshot_if_hidden {
                commands.entity(entity).insert(PendingTerminalSnapshot);
            }
            continue;
        }
        let mut patch = update.patch.clone();
        let cwd = cwd.map(|cwd| cwd.0.as_path());
        for (_, line) in patch.changed_lines.iter_mut() {
            let _ = LinkAnnotations::from((cwd, line));
        }
        commands.trigger(UiStateWrite::<TerminalUiState>::from_event(entity, &patch));
    }
}

fn apply_process_exits(
    mut exited: PopulatedMessageReader<ProcessExitedEvent>,
    terminals: Query<
        (Entity, &ProcessId, &ChildOf, Has<RetainOnProcessExit>),
        (
            With<Terminal>,
            Or<(Without<ProcessExited>, With<RetainOnProcessExit>)>,
            Without<AwaitingProcessCreated>,
        ),
    >,
    mut terminal_states: Query<
        (
            &mut TerminalMode,
            &mut TerminalCopyMode,
            &mut TerminalShortcutState,
            &mut TerminalMouseState,
        ),
        With<Terminal>,
    >,
    process_index: Single<&TerminalProcessIndex>,
    settings: Query<&TerminalSettings>,
    mut stack_close_requests: MessageWriter<CloseStackRequest>,
    mut commands: Commands,
) {
    let remain_setting = settings.iter().next().is_some_and(|t| t.remain_on_exit);
    for exited in exited.read() {
        let Some(entity) = process_index.by_process.get(&exited.process_id).copied() else {
            continue;
        };
        if let Ok((mut mode, mut copy_mode, mut shortcut, mut mouse)) =
            terminal_states.get_mut(entity)
        {
            (*mode, *copy_mode, *shortcut, *mouse) = Default::default();
        }
        let Ok((_, _, child_of, retain_on_exit)) = terminals.get(entity) else {
            continue;
        };
        let keep_open = retain_on_exit || remain_setting;
        let mut entity_commands = commands.entity(entity);
        entity_commands
            .insert(ProcessExited)
            .remove::<CloseRequiresConfirmation>();
        if keep_open {
            if !retain_on_exit {
                entity_commands.insert(RetainOnProcessExit);
            }
        } else {
            stack_close_requests.write(CloseStackRequest {
                stack: child_of.get(),
                reason: CloseStackReason::ByUser,
            });
        }
    }
}

fn apply_service_errors(
    mut errors: PopulatedMessageReader<TerminalServiceError>,
    terminals: Query<
        (
            Has<crate::AgentRunTerminal>,
            Option<&TerminalLaunch>,
            Option<&TerminalGridSize>,
        ),
        (
            With<Terminal>,
            Or<(Without<ProcessExited>, With<RetainOnProcessExit>)>,
            Without<AwaitingProcessCreated>,
        ),
    >,
    process_index: Single<&TerminalProcessIndex>,
    persistent_service: Query<(), With<ServicePersistent>>,
    settings: Query<&TerminalSettings>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    let persistent = !persistent_service.is_empty();
    let mut restarted_missing_processes = Vec::new();
    for error in errors.read() {
        if let Some(stale_pid) = error
            .message
            .strip_prefix("process not found: ")
            .and_then(|id| id.parse::<ProcessId>().ok())
            && !restarted_missing_processes.contains(&stale_pid)
            && let Some(entity) = process_index.by_process.get(&stale_pid).copied()
            && let Ok((agent_run, existing_launch, grid)) = terminals.get(entity)
        {
            let mut launch = existing_launch.cloned().unwrap_or_else(|| TerminalLaunch {
                command: DefaultTerminalShell::from(settings).0,
                args: vec![],
                cwd: String::new(),
                env: vec![],
            });
            let new_id = ProcessId::default();
            if agent_run {
                let _ = LoginShellEnvironment::from((
                    &mut launch.env,
                    DefaultTerminalShell::from(settings).0.as_str(),
                ));
            }
            launch.env.retain(|(key, _)| key != "VMUX_PROCESS_ID");
            launch
                .env
                .push(("VMUX_PROCESS_ID".into(), new_id.to_string()));
            restarted_missing_processes.push(stale_pid);
            let history_limit = Some(settings.history_limit.min(MAX_HISTORY_LIMIT) as u32);
            service_requests.write(ServiceRequest(ClientMessage::CreateProcess {
                process_id: new_id,
                command: launch.command,
                args: launch.args,
                cwd: launch.cwd,
                env: launch.env,
                cols: grid.map(|grid| grid.cols).unwrap_or(80),
                rows: grid.map(|grid| grid.rows).unwrap_or(24),
                persistent,
                history_limit,
            }));
            commands.entity(entity).insert(new_id);
            commands.trigger(TerminalRestartRequest { terminal: entity });
        }
        warn!("Service error: {}", error.message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use bevy_ecs::schedule::Schedules;
    use vmux_contract::agent::AgentRequestDispatchPlugin;
    use vmux_contract::layout::TerminalLayoutSpawnRequest;
    use vmux_ecs::time::TimePlugin as VmuxTimePlugin;
    use vmux_manifest::command::CommandRuntimePlugin;

    use super::super::tests::test_settings;
    use crate::host::input_queue::InputQueuePlugin;
    use vmux_test::Driver;

    #[test]
    fn terminal_update_schedule_has_no_before_after_cycle() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            VmuxTimePlugin,
            vmux_ecs::UiIpcPlugin,
            AgentRequestDispatchPlugin,
            vmux_manifest::RegistryPlugin,
            CommandRuntimePlugin,
            vmux_ecs::PipelinePlugin,
        ))
        .add_message::<TerminalLayoutSpawnRequest>()
        .add_plugins(TerminalUpdatePlugin);

        let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
        let mut update = schedules.remove(Update).unwrap();
        let result = update.initialize(app.world_mut());

        if let Err(error) = result {
            panic!("{}", error.to_string(update.graph(), app.world()));
        }
    }

    #[test]
    fn process_created_matches_by_id_not_by_position() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
        .add_message::<TerminalProcessCreated>()
        .add_message::<TerminalProcessCreateFailed>()
        .add_systems(Update, apply_process_start);
        let id1 = ProcessId::default();
        let id2 = ProcessId::default();
        let id3 = ProcessId::default();
        let e1 = app
            .world_mut()
            .spawn((
                Terminal,
                id1,
                PendingServiceCreate,
                AwaitingProcessCreated,
                TerminalLaunch {
                    command: "/bin/sh".into(),
                    args: vec![],
                    cwd: "/tmp/1".into(),
                    env: vec![],
                },
            ))
            .id();
        let e2 = app
            .world_mut()
            .spawn((
                Terminal,
                id2,
                AwaitingProcessCreated,
                TerminalLaunch {
                    command: "/bin/sh".into(),
                    args: vec![],
                    cwd: "/tmp/2".into(),
                    env: vec![],
                },
            ))
            .id();
        let e3 = app
            .world_mut()
            .spawn((
                Terminal,
                id3,
                AwaitingProcessCreated,
                TerminalLaunch {
                    command: "/bin/sh".into(),
                    args: vec![],
                    cwd: "/tmp/3".into(),
                    env: vec![],
                },
            ))
            .id();

        app.update();
        for (process_id, pid) in [(id3, 333u32), (id1, 111), (id2, 222)] {
            app.world_mut()
                .resource_mut::<Messages<TerminalProcessCreated>>()
                .write(TerminalProcessCreated { process_id, pid });
        }
        app.update();

        let world = app.world();
        assert_eq!(world.get::<Pid>(e1).map(|p| p.0), Some(111));
        assert_eq!(world.get::<Pid>(e2).map(|p| p.0), Some(222));
        assert_eq!(world.get::<Pid>(e3).map(|p| p.0), Some(333));
    }

    #[test]
    fn apply_process_create_failed_despawns_terminal() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
        .add_message::<TerminalProcessCreated>()
        .add_message::<TerminalProcessCreateFailed>()
        .add_systems(Update, apply_process_start);
        let process_id = ProcessId::default();
        let entity = app
            .world_mut()
            .spawn((Terminal, process_id, AwaitingProcessCreated))
            .id();
        app.update();
        app.world_mut()
            .resource_mut::<Messages<TerminalProcessCreateFailed>>()
            .write(TerminalProcessCreateFailed {
                process_id,
                reason: String::new(),
            });
        app.update();
        assert!(
            !app.world().entities().contains(entity),
            "failed create must despawn the orphaned terminal so no system is left to drive or reap it"
        );
    }

    #[test]
    fn retained_terminal_stays_in_service_query_after_exit() {
        let mut world = World::new();
        let entity = world
            .spawn((Terminal, ProcessExited, RetainOnProcessExit))
            .id();
        let mut query = world.query_filtered::<Entity, (
            With<Terminal>,
            Or<(Without<ProcessExited>, With<RetainOnProcessExit>)>,
            Without<AwaitingProcessCreated>,
        )>();

        assert!(query.get(&world, entity).is_ok());
    }

    #[test]
    fn retained_terminal_does_not_close_stack_on_exit() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
        .add_message::<ProcessExitedEvent>()
        .add_message::<CloseStackRequest>()
        .add_systems(Update, apply_process_exits);
        let stack = app.world_mut().spawn_empty().id();
        let pid = ProcessId::default();
        app.world_mut()
            .spawn((Terminal, pid, RetainOnProcessExit, ChildOf(stack)));
        app.update();
        app.world_mut()
            .write_message(ProcessExitedEvent { process_id: pid });
        app.update();
        assert!(
            Driver(&mut app)
                .drain_messages::<CloseStackRequest>()
                .is_empty()
        );
    }

    #[test]
    fn remain_on_exit_setting_retains_terminal_without_closing_stack() {
        let mut app = App::new();
        let mut settings = test_settings();
        settings.remain_on_exit = true;
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
        .add_message::<ProcessExitedEvent>()
        .add_message::<CloseStackRequest>()
        .add_systems(Update, apply_process_exits);
        app.world_mut().spawn(settings);
        let stack = app.world_mut().spawn_empty().id();
        let pid = ProcessId::default();
        let entity = app.world_mut().spawn((Terminal, pid, ChildOf(stack))).id();
        app.update();
        app.world_mut()
            .write_message(ProcessExitedEvent { process_id: pid });
        app.update();

        assert!(app.world().get::<ProcessExited>(entity).is_some());
        assert!(app.world().get::<RetainOnProcessExit>(entity).is_some());
        assert!(
            Driver(&mut app)
                .drain_messages::<CloseStackRequest>()
                .is_empty()
        );
    }

    #[test]
    fn apply_service_errors_sets_fresh_vmux_process_id_on_recreated_pty() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            InputQueuePlugin,
        ))
        .add_message::<TerminalServiceError>()
        .add_message::<ServiceRequest>()
        .add_systems(Update, apply_service_errors);
        app.world_mut().spawn(test_settings());

        let stale_id = ProcessId::default();
        let entity = app
            .world_mut()
            .spawn((
                Terminal,
                stale_id,
                TerminalLaunch {
                    command: "/bin/sh".into(),
                    args: vec![],
                    cwd: "/tmp".into(),
                    env: vec![
                        ("VMUX_PROCESS_ID".into(), stale_id.to_string()),
                        ("CUSTOM_VAR".into(), "keep".into()),
                    ],
                },
            ))
            .id();
        app.update();

        app.world_mut()
            .resource_mut::<Messages<TerminalServiceError>>()
            .write(TerminalServiceError {
                message: format!("process not found: {stale_id}"),
            });
        app.update();

        let new_id = *app.world().get::<ProcessId>(entity).unwrap();
        assert_ne!(new_id, stale_id);

        let requests = Driver(&mut app).drain_messages::<ServiceRequest>();
        assert_eq!(requests.len(), 1);
        match &requests[0].0 {
            ClientMessage::CreateProcess {
                process_id, env, ..
            } => {
                assert_eq!(*process_id, new_id);
                let id_entries: Vec<_> = env
                    .iter()
                    .filter(|(key, _)| key == "VMUX_PROCESS_ID")
                    .collect();
                assert_eq!(
                    id_entries,
                    vec![&("VMUX_PROCESS_ID".to_string(), new_id.to_string())]
                );
                assert!(env.contains(&("CUSTOM_VAR".to_string(), "keep".to_string())));
            }
            other => panic!("expected CreateProcess, got {other:?}"),
        }
    }
}
