use std::collections::{HashMap, VecDeque};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_api::protocol::{ProcessId, ProcessInfo};
use vmux_api::service::{
    ProcessKillAllEvent, ProcessKillEvent, ProcessNavigateEvent, ProcessSearchRequest,
    ProcessesUiState,
};
use vmux_contract::{OpenPolicy, OpenRequest};
use vmux_ecs::page::HostedUiPlugin;
use vmux_ecs::{Order, UiIpcEventPlugin, UiState, UiStatePlugin};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;
use vmux_transport::ServiceMessageSet;
#[cfg(test)]
use vmux_ui::i18n::Locale;

pub use process::Usage;

use super::process_sampler::ProcessSampler;
#[cfg(test)]
use super::process_sampler::{LocalProcess, ProcSample};
#[cfg(test)]
use formatting::{ProcessMemory, Sparkline};
use interaction::MonitorInteractionPlugin;
use polling::MonitorPollingPlugin;
#[cfg(test)]
use polling::ProcessRows;
#[cfg(test)]
use process::LocalVmuxProcess;
use process::ServiceProcess;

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
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::monitor::ProcessMonitorPage::plugin());
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
        app.add_plugins(vmux_feature::command::CommandMessagePlugin {
            registrations: &[OpenServicesRequest::COMMAND_MESSAGE],
        })
        .add_message::<ServiceProcessSnapshot>()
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
            open_services.before(vmux_contract::workspace::StackCommandSet),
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

#[vmux_feature::command::command("service_open")]
#[derive(Message)]
struct OpenServicesRequest;

fn open_services(
    mut requests: PopulatedMessageReader<OpenServicesRequest>,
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
    mut snapshots: PopulatedMessageReader<ServiceProcessSnapshot>,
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
        let mut world = World::new();
        world.spawn((
            id,
            ProcessPid(42),
            ServiceProcess::from(&process_info(id)),
            Usage {
                cpu_percent: 12.5,
                mem_bytes: 332 * 1024 * 1024,
            },
            Order(0),
        ));
        let mut state = bevy_ecs::system::SystemState::<ProcessRows>::new(&mut world);
        let rows = state.get(&world).unwrap().collect(&locale);
        let entry = &rows[0];
        assert_eq!(entry.pid, 42);
        assert_eq!(entry.cpu_percent, 12.5);
        assert_eq!(entry.mem_bytes, 332 * 1024 * 1024);
        assert!(!entry.attached);
    }

    #[test]
    fn service_process_entry_defaults_usage() {
        let id = process_id(1);
        let locale = Locale::from("en-US");
        let mut world = World::new();
        world.spawn((
            id,
            ProcessPid(42),
            ServiceProcess::from(&process_info(id)),
            Usage::default(),
            Order(0),
        ));
        let mut state = bevy_ecs::system::SystemState::<ProcessRows>::new(&mut world);
        let rows = state.get(&world).unwrap().collect(&locale);
        let entry = &rows[0];
        assert_eq!(entry.cpu_percent, 0.0);
        assert_eq!(entry.mem_bytes, 0);
    }

    #[test]
    fn local_vmux_process_entry_is_unmanaged() {
        let locale = Locale::from("en-US");
        let mut world = World::new();
        world.spawn((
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
        let mut state = bevy_ecs::system::SystemState::<ProcessRows>::new(&mut world);
        let rows = state.get(&world).unwrap().collect(&locale);
        let entry = &rows[0];
        assert!(!entry.managed);
        assert_eq!(entry.pid, 42);
        assert_eq!(entry.cpu_percent, 3.0);
        assert_eq!(entry.mem_bytes, 1024);
    }
}
