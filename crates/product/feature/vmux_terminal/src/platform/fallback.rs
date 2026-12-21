use std::collections::{HashMap, HashSet};
use std::time::Instant;

use bevy::prelude::App;

use super::TerminalPlatform;
use crate::host::process_sampler::{LocalProcess, ProcSample, ProcessSnapshot};

pub(crate) struct Host;

pub(crate) struct FallbackProcessSamplerBackend {
    system: sysinfo::System,
}

impl Default for FallbackProcessSamplerBackend {
    fn default() -> Self {
        Self {
            system: sysinfo::System::new(),
        }
    }
}

impl TerminalPlatform for Host {
    type ProcessSamplerBackend = FallbackProcessSamplerBackend;

    fn register_terminal_page(app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::TerminalPage::plugin());
        #[cfg(not(feature = "ui"))]
        let _ = app;
    }

    fn register_process_monitor_page(app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::monitor::ProcessMonitorPage::plugin());
        #[cfg(not(feature = "ui"))]
        let _ = app;
    }

    fn needs_initial_discovery(backend: &Self::ProcessSamplerBackend) -> bool {
        backend.system.processes().is_empty()
    }

    fn discover(backend: &mut Self::ProcessSamplerBackend) {
        backend.system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            sysinfo::ProcessRefreshKind::nothing(),
        );
    }

    fn snapshot(
        backend: &mut Self::ProcessSamplerBackend,
        service_roots: Vec<u32>,
        tree_limit: usize,
        _now: Instant,
    ) -> ProcessSnapshot {
        let monitored = MonitoredProcesses::new(&backend.system, service_roots, tree_limit);
        backend.system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&monitored.pids),
            true,
            sysinfo::ProcessRefreshKind::nothing()
                .with_memory()
                .with_cpu()
                .with_exe(sysinfo::UpdateKind::OnlyIfNotSet)
                .with_cwd(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        monitored.snapshot(&backend.system)
    }
}

struct MonitoredProcesses {
    pids: Vec<sysinfo::Pid>,
    local: HashSet<u32>,
}

impl MonitoredProcesses {
    fn new(system: &sysinfo::System, service_roots: Vec<u32>, tree_limit: usize) -> Self {
        let mut roots = service_roots.into_iter().collect::<HashSet<_>>();
        let mut local = HashSet::new();
        let mut children = HashMap::<u32, Vec<u32>>::new();
        for (pid, process) in system.processes() {
            let pid = pid.as_u32();
            if let Some(parent) = process.parent() {
                children.entry(parent.as_u32()).or_default().push(pid);
            }
            let name = process.name().to_string_lossy();
            let executable = process
                .exe()
                .map(|path| path.to_string_lossy())
                .unwrap_or_default();
            if LocalProcess::matches(&name, &executable) {
                roots.insert(pid);
                local.insert(pid);
            }
        }
        let mut selected = roots.clone();
        let mut pending = roots.into_iter().collect::<Vec<_>>();
        while let Some(parent) = pending.pop() {
            let Some(descendants) = children.get(&parent) else {
                continue;
            };
            for child in descendants {
                if selected.len() >= tree_limit {
                    pending.clear();
                    break;
                }
                if selected.insert(*child) {
                    pending.push(*child);
                }
            }
        }
        let mut pids = selected
            .into_iter()
            .map(sysinfo::Pid::from_u32)
            .collect::<Vec<_>>();
        pids.sort_by_key(|pid| pid.as_u32());
        Self { pids, local }
    }

    fn snapshot(&self, system: &sysinfo::System) -> ProcessSnapshot {
        let mut samples = HashMap::new();
        let mut local = Vec::new();
        for pid in &self.pids {
            let Some(process) = system.process(*pid) else {
                continue;
            };
            samples.insert(
                pid.as_u32(),
                ProcSample {
                    parent: process.parent().map(|parent| parent.as_u32()),
                    cpu: process.cpu_usage(),
                    mem: process.memory(),
                },
            );
            if self.local.contains(&pid.as_u32()) {
                let name = process.name().to_string_lossy().into_owned();
                let executable = process
                    .exe()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default();
                local.push((
                    pid.as_u32(),
                    LocalProcess {
                        shell: if executable.is_empty() {
                            name
                        } else {
                            executable
                        },
                        cwd: process
                            .cwd()
                            .map(|path| path.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        uptime_secs: process.run_time(),
                    },
                ));
            }
        }
        ProcessSnapshot {
            samples,
            local,
            cpu_ready: false,
        }
    }
}
