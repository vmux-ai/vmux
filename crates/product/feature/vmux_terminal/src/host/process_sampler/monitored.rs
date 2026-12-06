use std::collections::{HashMap, HashSet};

use super::ProcessSampler;
use super::discovery::{LocalProcess, ProcSample, ProcessSnapshot};

pub(super) struct MonitoredProcesses {
    pub(super) pids: Vec<sysinfo::Pid>,
    local: HashSet<u32>,
}

impl MonitoredProcesses {
    pub(super) fn new(
        system: &sysinfo::System,
        service_roots: impl IntoIterator<Item = u32>,
    ) -> Self {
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
                if selected.len() >= ProcessSampler::PROCESS_TREE_LIMIT {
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

    pub(super) fn snapshot(&self, system: &sysinfo::System) -> ProcessSnapshot {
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
