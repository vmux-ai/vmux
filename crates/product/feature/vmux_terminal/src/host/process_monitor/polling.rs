use bevy_time::{Real, Time};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::service::ProcessesUiState;
use vmux_command::ResolvedLocale;
use vmux_ecs::page::{Activity, PageReady};
use vmux_ecs::service::{ServiceConnected, ServiceMessageSet, ServiceRequest};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_ecs::{KeyboardOwner, Order, UiStateWrite};
use vmux_ui::i18n::Locale;

use super::process::{LocalProcessRow, LocalVmuxProcess, ServiceProcess, ServiceProcessRow, Usage};
use super::{
    MonitorReconcileSet, MonitorViewMut, ProcessMonitor, ProcessMonitorDirty, ProcessMonitorView,
    ProcessMonitorViewDirty, ProcessPid,
};
use crate::Terminal;

struct ProcessMonitorPoll;

pub(super) struct MonitorPollingPlugin;

impl Plugin for MonitorPollingPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<ProcessMonitorPoll>::default())
            .add_systems(
                Update,
                (
                    request_process_list,
                    sample_process_usage,
                    broadcast_to_monitors,
                )
                    .chain()
                    .run_if(Activity::<ProcessMonitorView>::active)
                    .after(MonitorReconcileSet)
                    .after(ServiceMessageSet),
            );
    }
}

#[allow(clippy::too_many_arguments)]
fn request_process_list(
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    clock: Option<Res<Clock>>,
    mut runtime: Query<(Entity, &mut ProcessMonitor)>,
    connected: Option<Single<(), With<ServiceConnected>>>,
    monitors: Query<(), (With<ProcessMonitorView>, With<KeyboardOwner>)>,
    claimed: Query<(), (With<ProcessMonitorView>, Added<KeyboardOwner>)>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if monitors.is_empty() {
        return;
    }
    let Ok((entity, mut runtime)) = runtime.single_mut() else {
        return;
    };
    let delta = real_time
        .as_deref()
        .map(Time::delta)
        .or_else(|| virtual_time.as_deref().map(Time::delta))
        .unwrap_or_default();
    runtime.process_poll.tick(delta);
    if (!claimed.is_empty() || runtime.process_poll.just_finished()) && connected.is_some() {
        service_requests.write(ServiceRequest(ClientMessage::ListProcesses));
    }
    if let Some(clock) = clock.as_deref() {
        let next = if runtime.cpu_ready {
            runtime
                .process_poll
                .remaining()
                .max(Duration::from_millis(250))
        } else {
            Duration::from_millis(250)
        };
        commands
            .entity(entity)
            .insert(Deadline::<ProcessMonitorPoll>::after(clock, next));
    }
}

#[allow(clippy::too_many_arguments)]
fn sample_process_usage(
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    mut runtime: Query<(Entity, &mut ProcessMonitor)>,
    monitors: Query<(), (With<ProcessMonitorView>, With<KeyboardOwner>)>,
    claimed: Query<(), (With<ProcessMonitorView>, Added<KeyboardOwner>)>,
    opened: Query<(), Added<ProcessMonitorView>>,
    mut service_processes: Query<(&ProcessPid, &mut Usage), With<ServiceProcess>>,
    local_processes: Query<(Entity, &ProcessPid), With<LocalVmuxProcess>>,
    mut commands: Commands,
) {
    if monitors.is_empty() {
        return;
    }
    let Ok((runtime_entity, mut runtime)) = runtime.single_mut() else {
        return;
    };
    let service_roots = service_processes
        .iter_mut()
        .map(|(pid, _)| pid.0)
        .collect::<Vec<_>>();
    let delta = real_time
        .as_deref()
        .map(Time::delta)
        .or_else(|| virtual_time.as_deref().map(Time::delta))
        .unwrap_or_default();
    let Some(snapshot) = runtime.sampler.refresh(
        delta,
        !claimed.is_empty(),
        !opened.is_empty() || !claimed.is_empty(),
        service_roots,
    ) else {
        return;
    };
    runtime.cpu_ready = snapshot.cpu_ready;

    for (pid, mut usage) in &mut service_processes {
        *usage = Usage::subtree(pid.0, &snapshot.samples);
    }

    let mut existing = HashMap::new();
    for (entity, pid) in &local_processes {
        existing.insert(pid.0, entity);
    }
    for (pid, details) in snapshot.local {
        let pid = ProcessPid(pid);
        let usage = snapshot
            .samples
            .get(&pid.0)
            .map(|sample| Usage {
                cpu_percent: sample.cpu,
                mem_bytes: sample.mem,
            })
            .unwrap_or_default();
        if let Some(entity) = existing.remove(&pid.0) {
            commands
                .entity(entity)
                .insert((LocalVmuxProcess::from(details), usage));
        } else {
            commands.spawn((
                Name::new(format!("Vmux process {}", pid.0)),
                pid,
                LocalVmuxProcess::from(details),
                usage,
            ));
        }
    }
    for entity in existing.into_values() {
        commands.entity(entity).despawn();
    }
    commands.entity(runtime_entity).insert(ProcessMonitorDirty);
}

fn broadcast_to_monitors(
    runtime: Query<(Entity, &ProcessMonitor, Has<ProcessMonitorDirty>)>,
    service_processes: Query<(&ProcessId, &ProcessPid, &ServiceProcess, &Usage, &Order)>,
    local_processes: Query<(&ProcessPid, &LocalVmuxProcess, &Usage)>,
    connected: Option<Single<(), With<ServiceConnected>>>,
    mut monitors: Query<
        (
            Entity,
            &mut ProcessMonitorView,
            Has<ProcessMonitorViewDirty>,
        ),
        (With<PageReady>, With<KeyboardOwner>),
    >,
    claimed: Query<(), (With<ProcessMonitorView>, Added<KeyboardOwner>)>,
    terminal_pids: Query<&ProcessId, With<Terminal>>,
    locale: Option<Res<ResolvedLocale>>,
    mut commands: Commands,
) {
    if monitors.is_empty() {
        return;
    }
    let Ok((runtime_entity, runtime, dirty)) = runtime.single() else {
        return;
    };
    if !dirty && claimed.is_empty() && monitors.iter().all(|(_, _, view_dirty)| !view_dirty) {
        return;
    }

    let connected = connected.is_some();
    let locale = locale
        .as_deref()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    let attached_ids: HashSet<ProcessId> = terminal_pids.iter().copied().collect();
    let mut managed_pids = HashSet::new();
    let mut ordered = Vec::new();
    for (id, pid, process, usage, order) in &service_processes {
        managed_pids.insert(pid.0);
        ordered.push((
            order.0,
            ServiceProcessRow(process).entry(*id, *pid, *usage, attached_ids.contains(id), &locale),
        ));
    }
    ordered.sort_by_key(|(order, _)| *order);
    let mut processes =
        Vec::with_capacity(service_processes.iter().len() + local_processes.iter().len());
    for (_, process) in ordered {
        processes.push(process);
    }
    let mut local = Vec::new();
    for (pid, process, usage) in &local_processes {
        if !managed_pids.contains(&pid.0) {
            local.push((pid.0, LocalProcessRow(process).entry(*pid, *usage, &locale)));
        }
    }
    local.sort_by_key(|(pid, _)| *pid);
    for (_, process) in local {
        processes.push(process);
    }

    if !runtime.cpu_ready {
        for process in &mut processes {
            process.cpu_label.clear();
        }
    }
    let total_count = processes.len() as u32;
    let managed_count = processes.iter().filter(|process| process.managed).count() as u32;
    let total_cpu_percent = processes
        .iter()
        .map(|process| process.cpu_percent)
        .sum::<f32>();
    let total_memory_bytes = processes
        .iter()
        .map(|process| process.mem_bytes)
        .sum::<u64>();

    for (entity, mut monitor, view_dirty) in &mut monitors {
        let mut view = MonitorViewMut(&mut monitor);
        if dirty || view.0.cpu_history.is_empty() {
            view.record_sample(total_cpu_percent, total_memory_bytes);
        }
        let state = view.project_ui_state(
            connected,
            runtime.cpu_ready,
            total_count,
            managed_count,
            total_cpu_percent,
            total_memory_bytes,
            &processes,
            &locale,
        );
        commands.trigger(UiStateWrite::<ProcessesUiState>::from_event(entity, &state));
        if view_dirty {
            commands.entity(entity).remove::<ProcessMonitorViewDirty>();
        }
    }
    commands
        .entity(runtime_entity)
        .remove::<ProcessMonitorDirty>();
}
