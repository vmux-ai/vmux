use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_log::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::service::{
    ProcessKillAllEvent, ProcessKillEvent, ProcessNavigateEvent, ProcessSearchRequest,
};
use vmux_contract::layout::stack::{
    ActiveTabParam, CloseStackReason, CloseStackRequest, LayoutFocus, Stack, StackBundle,
};
use vmux_ecs::{Dirty, LastActivatedAt, UiEvent};
use vmux_transport::ServiceRequest;

use super::process::ServiceProcess;
use super::{ProcessMonitor, ProcessMonitorView};
use crate::Terminal;
use crate::host::input_queue::TerminalProcessIndex;
use crate::plugin::ReattachedTerminalBundle;

pub(super) struct MonitorInteractionPlugin;

impl Plugin for MonitorInteractionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(navigate_to_process)
            .add_observer(kill_process)
            .add_observer(kill_all_processes)
            .add_observer(search);
    }
}

fn search(
    trigger: On<UiEvent<ProcessSearchRequest>>,
    mut monitors: Query<&mut ProcessMonitorView>,
    mut commands: Commands,
) {
    let target = trigger.event_target();
    let Ok(mut monitor) = monitors.get_mut(target) else {
        return;
    };
    let query = trigger.event().payload.query.trim().to_string();
    if monitor.query == query {
        return;
    }
    monitor.query = query;
    commands
        .entity(target)
        .insert(Dirty::<ProcessMonitorView>::default());
}

fn navigate_to_process(
    trigger: On<UiEvent<ProcessNavigateEvent>>,
    process_index: Single<&TerminalProcessIndex>,
    terminals: Query<&ChildOf, With<Terminal>>,
    tab_parent: Query<&ChildOf, With<Stack>>,
    active_tab_param: ActiveTabParam,
    focus: LayoutFocus,
    mut commands: Commands,
) {
    let pid = &trigger.event().payload.process_id;
    let Ok(process_id) = pid.parse::<ProcessId>() else {
        warn!("Invalid process ID from navigate event: {pid}");
        return;
    };
    if let Some(entity) = process_index.by_process.get(&process_id).copied()
        && let Ok(content_child_of) = terminals.get(entity)
    {
        let tab = content_child_of.get();
        commands
            .entity(tab)
            .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        if let Ok(tab_child_of) = tab_parent.get(tab) {
            commands
                .entity(tab_child_of.get())
                .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
        }
        return;
    }
    let (_, active_pane, _) = focus.resolve(active_tab_param.get());
    let Some(pane) = active_pane else { return };

    let tab = commands
        .spawn((
            StackBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(pane),
        ))
        .id();
    commands.spawn((ReattachedTerminalBundle::from(process_id), ChildOf(tab)));
}

fn kill_process(
    trigger: On<UiEvent<ProcessKillEvent>>,
    service_processes: Query<(Entity, &ProcessId), With<ServiceProcess>>,
    runtime: Query<Entity, With<ProcessMonitor>>,
    process_index: Single<&TerminalProcessIndex>,
    terminals: Query<&ChildOf, With<Terminal>>,
    mut commands: Commands,
    mut close_stacks: MessageWriter<CloseStackRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let pid = &trigger.event().payload.process_id;

    if let Ok(process_id) = pid.parse::<ProcessId>() {
        service_requests.write(ServiceRequest(ClientMessage::KillProcess { process_id }));
        for (entity, id) in &service_processes {
            if *id == process_id {
                commands.entity(entity).despawn();
            }
        }
        if let Ok(entity) = runtime.single() {
            commands
                .entity(entity)
                .insert(Dirty::<ProcessMonitor>::default());
        }
        service_requests.write(ServiceRequest(ClientMessage::ListProcesses));

        if let Some(entity) = process_index.by_process.get(&process_id).copied()
            && let Ok(content_child_of) = terminals.get(entity)
        {
            close_stacks.write(CloseStackRequest {
                stack: content_child_of.get(),
                reason: CloseStackReason::ByUser,
            });
        }
    }
}

fn kill_all_processes(
    _trigger: On<UiEvent<ProcessKillAllEvent>>,
    service_processes: Query<(Entity, &ProcessId), With<ServiceProcess>>,
    runtime: Query<Entity, With<ProcessMonitor>>,
    process_index: Single<&TerminalProcessIndex>,
    terminals: Query<&ChildOf, With<Terminal>>,
    mut commands: Commands,
    mut close_stacks: MessageWriter<CloseStackRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let process_ids: Vec<(Entity, ProcessId)> = service_processes
        .iter()
        .map(|(entity, id)| (entity, *id))
        .collect();
    let mut closed = HashSet::new();

    for (process_entity, process_id) in &process_ids {
        service_requests.write(ServiceRequest(ClientMessage::KillProcess {
            process_id: *process_id,
        }));
        commands.entity(*process_entity).despawn();

        if let Some(entity) = process_index.by_process.get(process_id).copied()
            && let Ok(content_child_of) = terminals.get(entity)
            && closed.insert(content_child_of.get())
        {
            close_stacks.write(CloseStackRequest {
                stack: content_child_of.get(),
                reason: CloseStackReason::ByUser,
            });
        }
    }
    if !process_ids.is_empty() {
        if let Ok(entity) = runtime.single() {
            commands
                .entity(entity)
                .insert(Dirty::<ProcessMonitor>::default());
        }
        service_requests.write(ServiceRequest(ClientMessage::ListProcesses));
    }
}
