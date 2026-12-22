use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::service::{ProcessEntry, ProcessUsageUiState, ProcessesUiState};
use vmux_command::ResolvedLocale;
use vmux_ecs::page::{Activity, PageReady};
use vmux_ecs::service::{ServiceConnected, ServiceMessageSet, ServiceRequest};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{KeyboardOwner, Order, UiStateWrite};
use vmux_ui::i18n::Locale;

use super::formatting::{ProcessMemory, ProcessUptime, Sparkline};
use super::process::{LocalVmuxProcess, ServiceProcess, Usage};
use super::{
    MonitorReconcileSet, ProcessMonitor, ProcessMonitorDirty, ProcessMonitorView,
    ProcessMonitorViewDirty, ProcessPid,
};
use crate::Terminal;

struct ProcessMonitorPoll;

pub(super) struct MonitorPollingPlugin;

impl Plugin for MonitorPollingPlugin {
    fn build(&self, app: &mut App) {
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

#[derive(SystemParam)]
struct PollDelta<'w> {
    real_time: Option<Res<'w, Time<Real>>>,
    virtual_time: Option<Res<'w, Time>>,
}

impl PollDelta<'_> {
    fn delta(&self) -> Duration {
        self.real_time
            .as_deref()
            .map(Time::delta)
            .or_else(|| self.virtual_time.as_deref().map(Time::delta))
            .unwrap_or_default()
    }
}

fn request_process_list(
    time: PollDelta,
    clock: Option<Res<Clock>>,
    mut runtime: Query<(Entity, &mut ProcessMonitor)>,
    connected: Option<Single<(), With<ServiceConnected>>>,
    monitors: Query<Ref<KeyboardOwner>, With<ProcessMonitorView>>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    if monitors.is_empty() {
        return;
    }
    let Ok((entity, mut runtime)) = runtime.single_mut() else {
        return;
    };
    let claimed = monitors.iter().any(|owner| owner.is_added());
    runtime.process_poll.tick(time.delta());
    if (claimed || runtime.process_poll.just_finished()) && connected.is_some() {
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

fn sample_process_usage(
    time: PollDelta,
    mut runtime: Query<(Entity, &mut ProcessMonitor)>,
    monitors: Query<(Ref<ProcessMonitorView>, Option<Ref<KeyboardOwner>>)>,
    mut service_processes: Query<(&ProcessPid, &mut Usage), With<ServiceProcess>>,
    local_processes: Query<(Entity, &ProcessPid), With<LocalVmuxProcess>>,
    mut commands: Commands,
) {
    let mut has_focused = false;
    let mut claimed = false;
    let mut opened = false;
    for (view, owner) in &monitors {
        if view.is_added() {
            opened = true;
        }
        if let Some(owner) = owner {
            has_focused = true;
            if owner.is_added() {
                claimed = true;
            }
        }
    }
    if !has_focused {
        return;
    }
    let Ok((runtime_entity, mut runtime)) = runtime.single_mut() else {
        return;
    };
    let service_roots = service_processes
        .iter_mut()
        .map(|(pid, _)| pid.0)
        .collect::<Vec<_>>();
    let Some(snapshot) =
        runtime
            .sampler
            .refresh(time.delta(), claimed, opened || claimed, service_roots)
    else {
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

#[derive(SystemParam)]
pub(super) struct ProcessRows<'w, 's> {
    service_processes: Query<
        'w,
        's,
        (
            &'static ProcessId,
            &'static ProcessPid,
            &'static ServiceProcess,
            &'static Usage,
            &'static Order,
        ),
    >,
    local_processes: Query<
        'w,
        's,
        (
            &'static ProcessPid,
            &'static LocalVmuxProcess,
            &'static Usage,
        ),
    >,
    terminal_pids: Query<'w, 's, &'static ProcessId, With<Terminal>>,
}

impl ProcessRows<'_, '_> {
    pub(super) fn collect(&self, locale: &Locale) -> Vec<ProcessEntry> {
        let attached_ids: HashSet<ProcessId> = self.terminal_pids.iter().copied().collect();
        let mut managed_pids = HashSet::new();
        let mut ordered = Vec::new();
        for (id, pid, process, usage, order) in &self.service_processes {
            managed_pids.insert(pid.0);
            ordered.push((
                order.0,
                ProcessEntry {
                    id: id.to_string(),
                    managed: true,
                    shell: process.shell.clone(),
                    shell_label: process
                        .shell
                        .rsplit('/')
                        .next()
                        .unwrap_or(&process.shell)
                        .to_string(),
                    cwd: process.cwd.clone(),
                    cwd_label: match process.cwd.as_str() {
                        "" | "/" => None,
                        cwd => Some(cwd.to_string()),
                    },
                    cols: process.cols,
                    rows: process.rows,
                    pid: pid.0,
                    uptime_secs: process.uptime_secs,
                    uptime_label: ProcessUptime(process.uptime_secs).label(locale),
                    cpu_percent: usage.cpu_percent,
                    cpu_label: format!("{:.1}", usage.cpu_percent),
                    mem_bytes: usage.mem_bytes,
                    memory_label: ProcessMemory(usage.mem_bytes).label(),
                    attached: attached_ids.contains(id),
                    preview_lines: Vec::new(),
                },
            ));
        }
        ordered.sort_by_key(|(order, _)| *order);
        let mut processes = Vec::with_capacity(
            self.service_processes.iter().len() + self.local_processes.iter().len(),
        );
        for (_, process) in ordered {
            processes.push(process);
        }
        let mut local = Vec::new();
        for (pid, process, usage) in &self.local_processes {
            if !managed_pids.contains(&pid.0) {
                let info = &process.0;
                local.push((
                    pid.0,
                    ProcessEntry {
                        id: format!("system:{}", pid.0),
                        managed: false,
                        shell: info.shell.clone(),
                        shell_label: info
                            .shell
                            .rsplit('/')
                            .next()
                            .unwrap_or(&info.shell)
                            .to_string(),
                        cwd: info.cwd.clone(),
                        cwd_label: match info.cwd.as_str() {
                            "" | "/" => None,
                            cwd => Some(cwd.to_string()),
                        },
                        cols: 0,
                        rows: 0,
                        pid: pid.0,
                        uptime_secs: info.uptime_secs,
                        uptime_label: ProcessUptime(info.uptime_secs).label(locale),
                        cpu_percent: usage.cpu_percent,
                        cpu_label: format!("{:.1}", usage.cpu_percent),
                        mem_bytes: usage.mem_bytes,
                        memory_label: ProcessMemory(usage.mem_bytes).label(),
                        attached: false,
                        preview_lines: Vec::new(),
                    },
                ));
            }
        }
        local.sort_by_key(|(pid, _)| *pid);
        for (_, process) in local {
            processes.push(process);
        }
        processes
    }
}

#[derive(SystemParam)]
struct MonitorBroadcast<'w, 's> {
    monitors: Query<
        'w,
        's,
        (
            Entity,
            &'static mut ProcessMonitorView,
            Has<ProcessMonitorViewDirty>,
        ),
        (With<PageReady>, With<KeyboardOwner>),
    >,
    commands: Commands<'w, 's>,
}

impl MonitorBroadcast<'_, '_> {
    const HISTORY_LIMIT: usize = 72;

    fn emit(
        &mut self,
        dirty: bool,
        connected: bool,
        cpu_ready: bool,
        processes: &[ProcessEntry],
        locale: &Locale,
    ) {
        let total_count = processes.len() as u32;
        let managed_count = processes.iter().filter(|p| p.managed).count() as u32;
        let total_cpu: f32 = processes.iter().map(|p| p.cpu_percent).sum();
        let total_mem: u64 = processes.iter().map(|p| p.mem_bytes).sum();
        for (entity, mut monitor, view_dirty) in &mut self.monitors {
            if dirty || monitor.cpu_history.is_empty() {
                monitor.cpu_history.push_back(total_cpu.max(0.0));
                monitor
                    .memory_history_mb
                    .push_back(total_mem as f32 / (1024.0 * 1024.0));
                while monitor.cpu_history.len() > Self::HISTORY_LIMIT {
                    monitor.cpu_history.pop_front();
                }
                while monitor.memory_history_mb.len() > Self::HISTORY_LIMIT {
                    monitor.memory_history_mb.pop_front();
                }
            }
            let query = monitor.query.trim().to_ascii_lowercase();
            let mut visible: Vec<_> = processes
                .iter()
                .filter(|p| {
                    query.is_empty()
                        || p.id.to_ascii_lowercase().contains(&query)
                        || p.shell.to_ascii_lowercase().contains(&query)
                        || p.cwd.to_ascii_lowercase().contains(&query)
                        || p.pid.to_string().contains(&query)
                })
                .cloned()
                .collect();
            visible.sort_by(|l, r| {
                r.cpu_percent
                    .total_cmp(&l.cpu_percent)
                    .then_with(|| r.mem_bytes.cmp(&l.mem_bytes))
                    .then_with(|| l.pid.cmp(&r.pid))
            });
            let cpu_hist: Vec<_> = monitor.cpu_history.iter().copied().collect();
            let mem_hist: Vec<_> = monitor.memory_history_mb.iter().copied().collect();
            let peak_cpu = cpu_hist.iter().copied().fold(0.0_f32, f32::max);
            let peak_mem =
                (mem_hist.iter().copied().fold(0.0_f32, f32::max) * 1024.0 * 1024.0) as u64;
            let cpu_graph = Sparkline::plot(&cpu_hist, 5.0);
            let mem_graph = Sparkline::plot(&mem_hist, 64.0);
            let cpu = if cpu_ready {
                ProcessUsageUiState {
                    label: "CPU".to_string(),
                    value: format!("{total_cpu:.1}%"),
                    peak: format!("↑ {peak_cpu:.1}%"),
                    line: cpu_graph.line,
                    area: cpu_graph.area,
                }
            } else {
                ProcessUsageUiState {
                    label: "CPU".to_string(),
                    ..Default::default()
                }
            };
            let state = ProcessesUiState {
                connected,
                query: monitor.query.clone(),
                total_count,
                managed_count,
                cpu,
                memory: ProcessUsageUiState {
                    label: locale.translate("services-memory"),
                    value: ProcessMemory(total_mem).label(),
                    peak: format!("↑ {}", ProcessMemory(peak_mem).label()),
                    line: mem_graph.line,
                    area: mem_graph.area,
                },
                processes: visible,
            };
            self.commands
                .trigger(UiStateWrite::<ProcessesUiState>::from_event(entity, &state));
            if view_dirty {
                self.commands
                    .entity(entity)
                    .remove::<ProcessMonitorViewDirty>();
            }
        }
    }
}

fn broadcast_to_monitors(
    runtime: Query<(Entity, &ProcessMonitor, Has<ProcessMonitorDirty>)>,
    rows: ProcessRows,
    connected: Option<Single<(), With<ServiceConnected>>>,
    mut broadcast: MonitorBroadcast,
    claimed: Query<(), (With<ProcessMonitorView>, Added<KeyboardOwner>)>,
    locale: Option<Res<ResolvedLocale>>,
    mut commands: Commands,
) {
    if broadcast.monitors.is_empty() {
        return;
    }
    let Ok((runtime_entity, runtime, dirty)) = runtime.single() else {
        return;
    };
    if !dirty
        && claimed.is_empty()
        && broadcast
            .monitors
            .iter()
            .all(|(_, _, view_dirty)| !view_dirty)
    {
        return;
    }

    let connected = connected.is_some();
    let locale = locale
        .as_deref()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    let mut processes = rows.collect(&locale);
    if !runtime.cpu_ready {
        for process in &mut processes {
            process.cpu_label.clear();
        }
    }
    broadcast.emit(dirty, connected, runtime.cpu_ready, &processes, &locale);
    commands
        .entity(runtime_entity)
        .remove::<ProcessMonitorDirty>();
}
