use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::*;
use vmux_api::protocol::ProcessInfo;

use crate::host::process_sampler::{LocalProcess, ProcSample};

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct ServiceProcess {
    pub(super) shell: String,
    pub(super) cwd: String,
    pub(super) cols: u16,
    pub(super) rows: u16,
    pub(super) uptime_secs: u64,
}

impl From<&ProcessInfo> for ServiceProcess {
    fn from(process: &ProcessInfo) -> Self {
        Self {
            shell: process.shell.clone(),
            cwd: process.cwd.clone(),
            cols: process.cols,
            rows: process.rows,
            uptime_secs: process.created_at_secs,
        }
    }
}

#[derive(Component, Clone, Copy, Default, Debug, PartialEq)]
pub struct Usage {
    pub cpu_percent: f32,
    pub mem_bytes: u64,
}

impl From<(u32, &HashMap<u32, ProcSample>)> for Usage {
    fn from((root, processes): (u32, &HashMap<u32, ProcSample>)) -> Self {
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for (&pid, sample) in processes {
            if let Some(parent) = sample.parent {
                children.entry(parent).or_default().push(pid);
            }
        }
        let mut total = Self::default();
        let mut seen = HashSet::new();
        let mut stack = vec![root];
        while let Some(pid) = stack.pop() {
            if !seen.insert(pid) {
                continue;
            }
            if let Some(sample) = processes.get(&pid) {
                total.cpu_percent += sample.cpu;
                total.mem_bytes += sample.mem;
                if let Some(children) = children.get(&pid) {
                    stack.extend(children.iter().copied());
                }
            }
        }
        total
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct LocalVmuxProcess(pub(super) LocalProcess);

impl From<LocalProcess> for LocalVmuxProcess {
    fn from(process: LocalProcess) -> Self {
        Self(process)
    }
}
