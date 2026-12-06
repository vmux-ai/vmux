use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use vmux_api::protocol::{ProcessId, ProcessInfo};
use vmux_api::service::ProcessEntry;
use vmux_ui::i18n::Locale;

use super::ProcessPid;
use super::formatting::{ProcessMemory, ProcessUptime};
use crate::host::process_sampler::{LocalProcess, ProcSample};

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct ServiceProcess {
    shell: String,
    cwd: String,
    cols: u16,
    rows: u16,
    uptime_secs: u64,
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

impl ServiceProcess {
    pub(super) fn entry(
        &self,
        id: ProcessId,
        pid: ProcessPid,
        usage: Usage,
        attached: bool,
        locale: &Locale,
    ) -> ProcessEntry {
        ProcessEntry {
            id: id.to_string(),
            managed: true,
            shell: self.shell.clone(),
            shell_label: self
                .shell
                .rsplit('/')
                .next()
                .unwrap_or(&self.shell)
                .to_string(),
            cwd: self.cwd.clone(),
            cwd_label: match self.cwd.as_str() {
                "" | "/" => None,
                cwd => Some(cwd.to_string()),
            },
            cols: self.cols,
            rows: self.rows,
            pid: pid.0,
            uptime_secs: self.uptime_secs,
            uptime_label: ProcessUptime(self.uptime_secs).label(locale),
            cpu_percent: usage.cpu_percent,
            cpu_label: format!("{:.1}", usage.cpu_percent),
            mem_bytes: usage.mem_bytes,
            memory_label: ProcessMemory(usage.mem_bytes).label(),
            attached,
            preview_lines: Vec::new(),
        }
    }
}

#[derive(Component, Clone, Copy, Default, Debug, PartialEq)]
pub struct Usage {
    pub cpu_percent: f32,
    pub mem_bytes: u64,
}

impl Usage {
    pub(super) fn subtree(root: u32, processes: &HashMap<u32, ProcSample>) -> Self {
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

impl LocalVmuxProcess {
    pub(super) fn entry(&self, pid: ProcessPid, usage: Usage, locale: &Locale) -> ProcessEntry {
        let process = &self.0;
        ProcessEntry {
            id: format!("system:{}", pid.0),
            managed: false,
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
            cols: 0,
            rows: 0,
            pid: pid.0,
            uptime_secs: process.uptime_secs,
            uptime_label: ProcessUptime(process.uptime_secs).label(locale),
            cpu_percent: usage.cpu_percent,
            cpu_label: format!("{:.1}", usage.cpu_percent),
            mem_bytes: usage.mem_bytes,
            memory_label: ProcessMemory(usage.mem_bytes).label(),
            attached: false,
            preview_lines: Vec::new(),
        }
    }
}

impl From<LocalProcess> for LocalVmuxProcess {
    fn from(process: LocalProcess) -> Self {
        Self(process)
    }
}
