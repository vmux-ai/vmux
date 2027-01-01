use std::collections::{HashMap, HashSet};
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::service::{ProcessEntry, ProcessUsageUiState, ProcessesUiState};
use vmux_ecs::page::PageReady;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, Instant};
use vmux_ecs::{Dirty, KeyboardOwner, Order, UiStateWrite};
use vmux_manifest::command::ResolvedLocale;
use vmux_transport::{ServiceConnected, ServiceMessageSet, ServiceRequest};
use vmux_ui::i18n::{Locale, LocalizedText};

use super::formatting::{ProcessMemory, ProcessUptime, Sparkline};
use super::process::{LocalVmuxProcess, ServiceProcess, Usage};
use super::{MonitorReconcileSet, ProcessMonitor, ProcessMonitorView, ProcessPid};
use crate::Terminal;
use crate::host::process_sampler::ProcessSnapshot;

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
                    collect_service_rows,
                    broadcast_to_monitors,
                )
                    .chain()
                    .run_if(monitor_active)
                    .after(MonitorReconcileSet)
                    .after(ServiceMessageSet),
            );
    }
}

fn monitor_active(
    active: Query<
        (),
        (
            With<ProcessMonitorView>,
            With<PageReady>,
            With<KeyboardOwner>,
        ),
    >,
) -> bool {
    !active.is_empty()
}

fn request_process_list(
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    clock: Option<Res<Clock>>,
    mut runtime: Query<(Entity, &mut ProcessMonitor)>,
    connected: Option<Single<(), With<ServiceConnected>>>,
    monitors: Populated<Ref<KeyboardOwner>, With<ProcessMonitorView>>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Ok((entity, mut runtime)) = runtime.single_mut() else {
        return;
    };
    let delta = real_time
        .as_deref()
        .map(Time::delta)
        .or_else(|| virtual_time.as_deref().map(Time::delta))
        .unwrap_or_default();
    let claimed = monitors.iter().any(|owner| owner.is_added());
    runtime.process_poll.tick(delta);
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
            .insert(Deadline::<ProcessMonitorPoll>::from((clock, next)));
    }
}

fn sample_process_usage(
    clock: Option<Res<Clock>>,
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
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    let Ok(snapshot) = ProcessSnapshot::try_from((
        &mut runtime.sampler,
        now,
        claimed,
        opened || claimed,
        service_roots,
    )) else {
        return;
    };
    runtime.cpu_ready = snapshot.cpu_ready;

    for (pid, mut usage) in &mut service_processes {
        *usage = Usage::from((pid.0, &snapshot.samples));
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
    commands
        .entity(runtime_entity)
        .insert(Dirty::<ProcessMonitor>::default());
}

#[derive(Component, Default)]
pub(super) struct ServiceProcessRows {
    entries: Vec<ProcessEntry>,
    managed_pids: HashSet<u32>,
}

fn collect_service_rows(
    mut runtime: Query<(
        &ProcessMonitor,
        &mut ServiceProcessRows,
        Has<Dirty<ProcessMonitor>>,
    )>,
    service_processes: Query<(&ProcessId, &ProcessPid, &ServiceProcess, &Usage, &Order)>,
    terminal_pids: Query<&ProcessId, With<Terminal>>,
    locales: Query<&ResolvedLocale>,
    monitors: Query<
        (
            Has<Dirty<ProcessMonitorView>>,
            Has<PageReady>,
            Option<Ref<KeyboardOwner>>,
        ),
        With<ProcessMonitorView>,
    >,
) {
    let mut has_ready = false;
    let mut needs_refresh = false;
    for (view_dirty, ready, owner) in &monitors {
        if let Some(owner) = owner {
            if owner.is_added() {
                needs_refresh = true;
            }
            if ready {
                has_ready = true;
                if view_dirty {
                    needs_refresh = true;
                }
            }
        }
    }
    let Ok((_, mut rows, dirty)) = runtime.single_mut() else {
        return;
    };
    if !has_ready || (!dirty && !needs_refresh) {
        return;
    }
    let locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_default();
    let attached_ids: HashSet<ProcessId> = terminal_pids.iter().copied().collect();
    rows.managed_pids.clear();
    let mut ordered = Vec::new();
    for (id, pid, process, usage, order) in &service_processes {
        rows.managed_pids.insert(pid.0);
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
                uptime_label: String::from(ProcessUptime(process.uptime_secs, &locale)),
                cpu_percent: usage.cpu_percent,
                cpu_label: format!("{:.1}", usage.cpu_percent),
                mem_bytes: usage.mem_bytes,
                memory_label: ProcessMemory(usage.mem_bytes).to_string(),
                attached: attached_ids.contains(id),
                preview_lines: Vec::new(),
            },
        ));
    }
    ordered.sort_by_key(|(order, _)| *order);
    rows.entries = ordered.into_iter().map(|(_, entry)| entry).collect();
}

const MONITOR_HISTORY_LIMIT: usize = 72;

struct BroadcastMonitorState {
    entity: Entity,
    dirty: bool,
    connected: bool,
    cpu_ready: bool,
    processes: Vec<ProcessEntry>,
    locale: Locale,
    view_dirty: bool,
}

impl Command for BroadcastMonitorState {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut monitor) = world.get_mut::<ProcessMonitorView>(self.entity) else {
            return;
        };
        let total_count = self.processes.len() as u32;
        let managed_count = self.processes.iter().filter(|p| p.managed).count() as u32;
        let total_cpu: f32 = self.processes.iter().map(|p| p.cpu_percent).sum();
        let total_mem: u64 = self.processes.iter().map(|p| p.mem_bytes).sum();
        if self.dirty || monitor.cpu_history.is_empty() {
            monitor.cpu_history.push_back(total_cpu.max(0.0));
            monitor
                .memory_history_mb
                .push_back(total_mem as f32 / (1024.0 * 1024.0));
            while monitor.cpu_history.len() > MONITOR_HISTORY_LIMIT {
                monitor.cpu_history.pop_front();
            }
            while monitor.memory_history_mb.len() > MONITOR_HISTORY_LIMIT {
                monitor.memory_history_mb.pop_front();
            }
        }
        let query = monitor.query.trim().to_ascii_lowercase();
        let mut visible: Vec<_> = self
            .processes
            .into_iter()
            .filter(|p| {
                query.is_empty()
                    || p.id.to_ascii_lowercase().contains(&query)
                    || p.shell.to_ascii_lowercase().contains(&query)
                    || p.cwd.to_ascii_lowercase().contains(&query)
                    || p.pid.to_string().contains(&query)
            })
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
        let peak_mem = (mem_hist.iter().copied().fold(0.0_f32, f32::max) * 1024.0 * 1024.0) as u64;
        let cpu_graph = Sparkline::from((cpu_hist.as_slice(), 5.0));
        let mem_graph = Sparkline::from((mem_hist.as_slice(), 64.0));
        let cpu = if self.cpu_ready {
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
            connected: self.connected,
            query: monitor.query.clone(),
            total_count,
            managed_count,
            cpu,
            memory: ProcessUsageUiState {
                label: String::from(LocalizedText(&self.locale, "services-memory")),
                value: ProcessMemory(total_mem).to_string(),
                peak: format!("↑ {}", ProcessMemory(peak_mem)),
                line: mem_graph.line,
                area: mem_graph.area,
            },
            processes: visible,
        };
        world.trigger(UiStateWrite::<ProcessesUiState>::from_event(
            self.entity,
            &state,
        ));
        if self.view_dirty
            && let Ok(mut entity) = world.get_entity_mut(self.entity)
        {
            entity.remove::<Dirty<ProcessMonitorView>>();
        }
    }
}

fn broadcast_to_monitors(
    runtime: Query<(
        Entity,
        &ProcessMonitor,
        &ServiceProcessRows,
        Has<Dirty<ProcessMonitor>>,
    )>,
    local_processes: Query<(&ProcessPid, &LocalVmuxProcess, &Usage)>,
    connected: Option<Single<(), With<ServiceConnected>>>,
    locales: Query<&ResolvedLocale>,
    monitors: Query<
        (
            Entity,
            Has<Dirty<ProcessMonitorView>>,
            Has<PageReady>,
            Option<Ref<KeyboardOwner>>,
        ),
        With<ProcessMonitorView>,
    >,
    mut commands: Commands,
) {
    let mut active_monitors = Vec::new();
    let mut claimed = false;
    for (entity, view_dirty, ready, owner) in &monitors {
        if let Some(owner) = owner {
            if owner.is_added() {
                claimed = true;
            }
            if ready {
                active_monitors.push((entity, view_dirty));
            }
        }
    }
    if active_monitors.is_empty() {
        return;
    }
    let Ok((runtime_entity, runtime, service_rows, dirty)) = runtime.single() else {
        return;
    };
    if !dirty && !claimed && active_monitors.iter().all(|(_, view_dirty)| !view_dirty) {
        return;
    }

    let connected = connected.is_some();
    let locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_default();
    let mut processes =
        Vec::with_capacity(service_rows.entries.len() + local_processes.iter().len());
    processes.extend(service_rows.entries.iter().cloned());
    let mut local = Vec::new();
    for (pid, process, usage) in &local_processes {
        if !service_rows.managed_pids.contains(&pid.0) {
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
                    uptime_label: String::from(ProcessUptime(info.uptime_secs, &locale)),
                    cpu_percent: usage.cpu_percent,
                    cpu_label: format!("{:.1}", usage.cpu_percent),
                    mem_bytes: usage.mem_bytes,
                    memory_label: ProcessMemory(usage.mem_bytes).to_string(),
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
    if !runtime.cpu_ready {
        for process in &mut processes {
            process.cpu_label.clear();
        }
    }
    for (entity, view_dirty) in active_monitors {
        commands.queue(BroadcastMonitorState {
            entity,
            dirty,
            connected,
            cpu_ready: runtime.cpu_ready,
            processes: processes.clone(),
            locale: locale.clone(),
            view_dirty,
        });
    }
    commands
        .entity(runtime_entity)
        .remove::<Dirty<ProcessMonitor>>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::process_sampler::LocalProcess;
    use vmux_api::protocol::ProcessInfo;

    #[derive(Resource, Default)]
    struct CapturedProcesses(Vec<ProcessEntry>);

    fn process_id(byte: u8) -> ProcessId {
        ProcessId([byte; 16])
    }

    fn process_info(id: ProcessId) -> ProcessInfo {
        ProcessInfo {
            id,
            shell: "/bin/sh".to_string(),
            cwd: String::new(),
            cols: 80,
            rows: 24,
            pid: 42,
            created_at_secs: 0,
        }
    }

    fn broadcast_rows(app: &mut App) -> Vec<ProcessEntry> {
        app.init_resource::<CapturedProcesses>()
            .add_observer(
                |event: On<UiStateWrite<ProcessesUiState>>, mut out: ResMut<CapturedProcesses>| {
                    out.0 = event.update.processes.clone().unwrap_or_default();
                },
            )
            .add_systems(
                Update,
                (collect_service_rows, broadcast_to_monitors).chain(),
            );
        app.world_mut().spawn((
            ProcessMonitor::default(),
            Dirty::<ProcessMonitor>::default(),
        ));
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
        app.world_mut()
            .spawn((ProcessMonitorView::default(), PageReady, KeyboardOwner));
        app.update();
        app.world().resource::<CapturedProcesses>().0.clone()
    }

    #[test]
    fn service_process_entry_attaches_usage() {
        let id = process_id(1);
        let mut app = App::new();
        app.world_mut().spawn((
            id,
            ProcessPid(42),
            ServiceProcess::from(&process_info(id)),
            Usage {
                cpu_percent: 12.5,
                mem_bytes: 332 * 1024 * 1024,
            },
            Order(0),
        ));
        let rows = broadcast_rows(&mut app);
        let entry = &rows[0];
        assert_eq!(entry.pid, 42);
        assert_eq!(entry.cpu_percent, 12.5);
        assert_eq!(entry.mem_bytes, 332 * 1024 * 1024);
        assert!(!entry.attached);
    }

    #[test]
    fn service_process_entry_defaults_usage() {
        let id = process_id(1);
        let mut app = App::new();
        app.world_mut().spawn((
            id,
            ProcessPid(42),
            ServiceProcess::from(&process_info(id)),
            Usage::default(),
            Order(0),
        ));
        let rows = broadcast_rows(&mut app);
        let entry = &rows[0];
        assert_eq!(entry.cpu_percent, 0.0);
        assert_eq!(entry.mem_bytes, 0);
    }

    #[test]
    fn local_vmux_process_entry_is_unmanaged() {
        let mut app = App::new();
        app.world_mut().spawn((
            ProcessPid(42),
            LocalVmuxProcess(LocalProcess {
                shell: "/Applications/Vmux.app/Contents/MacOS/vmux_desktop".to_string(),
                cwd: "/tmp".to_string(),
                uptime_secs: 10,
            }),
            Usage {
                cpu_percent: 3.0,
                mem_bytes: 1024,
            },
        ));
        let rows = broadcast_rows(&mut app);
        let entry = &rows[0];
        assert!(!entry.managed);
        assert_eq!(entry.pid, 42);
        assert_eq!(entry.cpu_percent, 3.0);
        assert_eq!(entry.mem_bytes, 1024);
    }
}
