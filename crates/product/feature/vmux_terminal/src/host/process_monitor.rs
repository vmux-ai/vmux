use bevy_time::{Timer, TimerMode};
use std::collections::{HashMap, VecDeque};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ProcessId, ProcessInfo};
use vmux_api::service::{
    ProcessEntry, ProcessKillAllEvent, ProcessKillEvent, ProcessNavigateEvent,
    ProcessSearchRequest, ProcessUsageUiState, ProcessesUiState,
};
use vmux_command::CommandInvocation;
use vmux_ecs::service::ServiceMessageSet;
use vmux_ecs::{Order, UiIpcEventPlugin, UiState, UiStatePlugin};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;
use vmux_layout::hosted_page::HostedUiPlugin;
use vmux_layout::stack::{OpenPolicy, OpenRequest};
use vmux_ui::i18n::Locale;

pub use process::Usage;

use super::process_sampler::ProcessSampler;
#[cfg(test)]
use super::process_sampler::{LocalProcess, ProcSample};
use formatting::{ProcessMemory, Sparkline};
use interaction::MonitorInteractionPlugin;
use polling::MonitorPollingPlugin;
use process::ServiceProcess;
#[cfg(test)]
use process::{LocalProcessRow, LocalVmuxProcess, ServiceProcessRow};

mod formatting;
mod interaction;
mod polling;
mod process;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
struct MonitorReconcileSet;

#[vmux_page::page(page = "process_monitor")]
struct ProcessMonitorPageManifest;

pub struct ProcessMonitorPlugin;

impl Plugin for ProcessMonitorPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(ui)]
        app.add_plugins(crate::ui::monitor::ProcessMonitorPage::plugin());
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<vmux_command::CommandRuntimePlugin>() {
            app.add_plugins(vmux_command::CommandRuntimePlugin);
        }
        app.add_message::<ServiceProcessSnapshot>()
            .add_message::<OpenServicesRequest>()
            .add_systems(Startup, spawn)
            .add_plugins(UiIpcEventPlugin::<(
                ProcessNavigateEvent,
                ProcessKillEvent,
                ProcessKillAllEvent,
                ProcessSearchRequest,
            )>::default())
            .add_plugins(UiStatePlugin::<ProcessesUiState>::default())
            .add_systems(
                Update,
                reconcile_service_processes
                    .in_set(MonitorReconcileSet)
                    .after(ServiceMessageSet),
            )
            .add_systems(
                Update,
                open_services.before(vmux_ecs::workspace::StackCommandSet),
            )
            .add_plugins((MonitorPollingPlugin, MonitorInteractionPlugin))
            .add_plugins(HostedUiPlugin::<ProcessMonitorView>::new(
                ProcessMonitorPageManifest::manifest(),
            ));
    }
}

#[derive(Component, Default)]
#[require(UiState<ProcessesUiState>)]
pub struct ProcessMonitorView {
    query: String,
    cpu_history: VecDeque<f32>,
    memory_history_mb: VecDeque<f32>,
}

#[derive(Component)]
struct ProcessMonitorViewDirty;

#[vmux_command::command(message)]
#[derive(Message)]
struct OpenServicesRequest;

impl TryFrom<&CommandInvocation> for OpenServicesRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        match invocation.id.as_str() {
            "service_open" => Ok(Self),
            _ => Err(()),
        }
    }
}

fn open_services(
    mut requests: MessageReader<OpenServicesRequest>,
    mut stack_requests: MessageWriter<OpenRequest>,
) {
    for _ in requests.read() {
        stack_requests.write(OpenRequest {
            url: Some(ProcessMonitorPageManifest::url().to_string()),
            policy: OpenPolicy::ReplaceStartup,
        });
    }
}

#[derive(Message)]
pub(crate) struct ServiceProcessSnapshot(pub(crate) Vec<ProcessInfo>);

#[derive(Component)]
struct ProcessMonitor {
    process_poll: Timer,
    sampler: ProcessSampler,
    cpu_ready: bool,
}

impl Default for ProcessMonitor {
    fn default() -> Self {
        Self {
            process_poll: Timer::from_seconds(5.0, TimerMode::Repeating),
            sampler: ProcessSampler::default(),
            cpu_ready: false,
        }
    }
}

#[derive(Component)]
struct ProcessMonitorDirty;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ProcessPid(u32);

fn spawn(mut commands: Commands) {
    commands.spawn((Name::new("Process monitor"), ProcessMonitor::default()));
}

fn reconcile_service_processes(
    mut snapshots: MessageReader<ServiceProcessSnapshot>,
    existing: Query<(Entity, &ProcessId), With<ServiceProcess>>,
    runtime: Query<Entity, With<ProcessMonitor>>,
    mut commands: Commands,
) {
    let Some(snapshot) = snapshots.read().last() else {
        return;
    };
    let mut by_id = HashMap::new();
    for (entity, id) in &existing {
        by_id.insert(*id, entity);
    }
    for (index, process) in snapshot.0.iter().enumerate() {
        let components = (
            Name::new(format!("Service process {}", process.id)),
            process.id,
            ProcessPid(process.pid),
            Order(index as u32),
            ServiceProcess::from(process),
        );
        if let Some(entity) = by_id.remove(&process.id) {
            commands.entity(entity).insert(components);
        } else {
            commands.spawn((components, Usage::default()));
        }
    }
    for entity in by_id.into_values() {
        commands.entity(entity).despawn();
    }
    if let Ok(entity) = runtime.single() {
        commands.entity(entity).insert(ProcessMonitorDirty);
    }
}

struct MonitorViewMut<'a>(&'a mut ProcessMonitorView);

impl MonitorViewMut<'_> {
    const HISTORY_LIMIT: usize = 72;

    fn record_sample(&mut self, total_cpu_percent: f32, total_memory_bytes: u64) {
        self.0.cpu_history.push_back(total_cpu_percent.max(0.0));
        self.0
            .memory_history_mb
            .push_back(total_memory_bytes as f32 / (1024.0 * 1024.0));
        while self.0.cpu_history.len() > Self::HISTORY_LIMIT {
            self.0.cpu_history.pop_front();
        }
        while self.0.memory_history_mb.len() > Self::HISTORY_LIMIT {
            self.0.memory_history_mb.pop_front();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn project_ui_state(
        &self,
        connected: bool,
        cpu_ready: bool,
        total_count: u32,
        managed_count: u32,
        total_cpu_percent: f32,
        total_memory_bytes: u64,
        processes: &[ProcessEntry],
        locale: &Locale,
    ) -> ProcessesUiState {
        let query = self.0.query.trim().to_ascii_lowercase();
        let mut visible = processes
            .iter()
            .filter(|process| {
                query.is_empty()
                    || process.id.to_ascii_lowercase().contains(&query)
                    || process.shell.to_ascii_lowercase().contains(&query)
                    || process.cwd.to_ascii_lowercase().contains(&query)
                    || process.pid.to_string().contains(&query)
            })
            .cloned()
            .collect::<Vec<_>>();
        visible.sort_by(|left, right| {
            right
                .cpu_percent
                .total_cmp(&left.cpu_percent)
                .then_with(|| right.mem_bytes.cmp(&left.mem_bytes))
                .then_with(|| left.pid.cmp(&right.pid))
        });
        let peak_cpu_percent = self.0.cpu_history.iter().copied().fold(0.0_f32, f32::max);
        let peak_memory_bytes = (self
            .0
            .memory_history_mb
            .iter()
            .copied()
            .fold(0.0_f32, f32::max)
            * 1024.0
            * 1024.0) as u64;
        let cpu_history = self.0.cpu_history.iter().copied().collect::<Vec<_>>();
        let memory_history = self.0.memory_history_mb.iter().copied().collect::<Vec<_>>();
        let cpu_graph = Sparkline::plot(&cpu_history, 5.0);
        let memory_graph = Sparkline::plot(&memory_history, 64.0);
        ProcessesUiState {
            connected,
            query: self.0.query.clone(),
            total_count,
            managed_count,
            cpu: ProcessUsageUiState {
                label: "CPU".to_string(),
                value: if cpu_ready {
                    format!("{total_cpu_percent:.1}%")
                } else {
                    String::new()
                },
                peak: if cpu_ready {
                    format!("↑ {peak_cpu_percent:.1}%")
                } else {
                    String::new()
                },
                line: if cpu_ready {
                    cpu_graph.line
                } else {
                    String::new()
                },
                area: if cpu_ready {
                    cpu_graph.area
                } else {
                    String::new()
                },
            },
            memory: ProcessUsageUiState {
                label: locale.translate("services-memory"),
                value: ProcessMemory(total_memory_bytes).label(),
                peak: format!("↑ {}", ProcessMemory(peak_memory_bytes).label()),
                line: memory_graph.line,
                area: memory_graph.area,
            },
            processes: visible,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkline_uses_the_visible_sample_range() {
        let graph = Sparkline::plot(&[19.0, 19.5, 20.0], 5.0);

        assert_eq!(
            graph.line,
            "M 0.00 24.20 C 8.33 23.58, 33.33 21.73, 50.00 20.50 C 66.67 19.27, 91.67 17.42, 100.00 16.80"
        );
        assert!(graph.area.starts_with("M 0 40 L 0.00 24.20"));
        assert!(graph.area.ends_with("L 100 40 Z"));
    }

    #[test]
    fn process_memory_uses_readable_units() {
        assert_eq!(ProcessMemory(0).label(), "—");
        assert_eq!(ProcessMemory(512 * 1024).label(), "<1 MB");
        assert_eq!(ProcessMemory(332 * 1024 * 1024).label(), "332 MB");
        assert_eq!(ProcessMemory(3 * 1024 * 1024 * 1024 / 2).label(), "1.5 GB");
    }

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

    #[test]
    fn service_process_snapshots_reconcile_entities() {
        let keep = process_id(1);
        let remove = process_id(2);
        let mut app = App::new();
        app.add_message::<ServiceProcessSnapshot>()
            .add_systems(Startup, spawn)
            .add_systems(Update, reconcile_service_processes);
        app.world_mut().write_message(ServiceProcessSnapshot(vec![
            process_info(keep),
            process_info(remove),
        ]));
        app.update();

        let mut ids = app
            .world_mut()
            .query_filtered::<&ProcessId, With<ServiceProcess>>()
            .iter(app.world())
            .copied()
            .collect::<Vec<_>>();
        ids.sort_by_key(|id| id.0);
        assert_eq!(ids, vec![keep, remove]);

        app.world_mut()
            .write_message(ServiceProcessSnapshot(vec![process_info(keep)]));
        app.update();

        let ids = app
            .world_mut()
            .query_filtered::<&ProcessId, With<ServiceProcess>>()
            .iter(app.world())
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(ids, vec![keep]);
    }

    #[test]
    fn subtree_usage_sums_whole_tree() {
        let mut procs = HashMap::new();
        procs.insert(
            1,
            ProcSample {
                parent: None,
                cpu: 5.0,
                mem: 100,
            },
        );
        procs.insert(
            2,
            ProcSample {
                parent: Some(1),
                cpu: 10.0,
                mem: 200,
            },
        );
        procs.insert(
            3,
            ProcSample {
                parent: Some(2),
                cpu: 1.0,
                mem: 50,
            },
        );
        procs.insert(
            99,
            ProcSample {
                parent: None,
                cpu: 7.0,
                mem: 999,
            },
        );
        let u = Usage::subtree(1, &procs);
        assert_eq!(u.cpu_percent, 16.0);
        assert_eq!(u.mem_bytes, 350);
    }

    #[test]
    fn subtree_usage_missing_root_is_zero() {
        let procs = HashMap::new();
        assert_eq!(Usage::subtree(5, &procs), Usage::default());
    }

    #[test]
    fn service_process_entry_attaches_usage() {
        let id = process_id(1);
        let locale = Locale::from("en-US");
        let service = ServiceProcess::from(&process_info(id));
        let entry = ServiceProcessRow(&service).entry(
            id,
            ProcessPid(42),
            Usage {
                cpu_percent: 12.5,
                mem_bytes: 332 * 1024 * 1024,
            },
            false,
            &locale,
        );
        assert_eq!(entry.pid, 42);
        assert_eq!(entry.cpu_percent, 12.5);
        assert_eq!(entry.mem_bytes, 332 * 1024 * 1024);
        assert!(!entry.attached);
    }

    #[test]
    fn service_process_entry_defaults_usage() {
        let id = process_id(1);
        let locale = Locale::from("en-US");
        let service = ServiceProcess::from(&process_info(id));
        let entry =
            ServiceProcessRow(&service).entry(id, ProcessPid(42), Usage::default(), false, &locale);
        assert_eq!(entry.cpu_percent, 0.0);
        assert_eq!(entry.mem_bytes, 0);
    }

    #[test]
    fn local_vmux_process_entry_is_unmanaged() {
        let locale = Locale::from("en-US");
        let process = LocalVmuxProcess(LocalProcess {
            shell: "/Applications/Vmux.app/Contents/MacOS/vmux_desktop".to_string(),
            cwd: "/tmp".to_string(),
            uptime_secs: 10,
        });
        let entry = LocalProcessRow(&process).entry(
            ProcessPid(42),
            Usage {
                cpu_percent: 3.0,
                mem_bytes: 1024,
            },
            &locale,
        );
        assert!(!entry.managed);
        assert_eq!(entry.pid, 42);
        assert_eq!(entry.cpu_percent, 3.0);
        assert_eq!(entry.mem_bytes, 1024);
    }
}
