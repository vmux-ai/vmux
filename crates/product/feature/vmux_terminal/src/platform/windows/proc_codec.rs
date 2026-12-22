use std::collections::{HashMap, HashSet};
use std::time::Instant;
#[cfg(target_os = "windows")]
use std::time::{SystemTime, UNIX_EPOCH};

use crate::host::process_sampler::{LocalProcess, ProcSample, ProcessSnapshot};

const TICKS_PER_SECOND: u64 = 10_000_000;
const NANOS_PER_TICK: u128 = 100;
const WINDOWS_TO_UNIX_EPOCH_SECS: u64 = 11_644_473_600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FileTimeTicks(pub(super) u64);

impl FileTimeTicks {
    pub(super) fn from_parts(low: u32, high: u32) -> Self {
        Self((u64::from(high) << 32) | u64::from(low))
    }

    pub(super) fn raw_ticks(self) -> u64 {
        self.0
    }

    pub(super) fn nanos(self) -> u128 {
        u128::from(self.0).saturating_mul(NANOS_PER_TICK)
    }

    pub(super) fn unix_secs(self) -> u64 {
        (self.0 / TICKS_PER_SECOND).saturating_sub(WINDOWS_TO_UNIX_EPOCH_SECS)
    }

    pub(super) fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProcessEntryRecord {
    pub(super) pid: u32,
    pub(super) ppid: u32,
    pub(super) exe_name: String,
}

impl ProcessEntryRecord {
    pub(super) fn from_wide_exe(pid: u32, ppid: u32, exe_wide: &[u16]) -> Self {
        let len = exe_wide
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(exe_wide.len());
        let exe_name = String::from_utf16_lossy(&exe_wide[..len]);
        Self {
            pid,
            ppid,
            exe_name,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ProcessTimesRecord {
    pub(super) creation: FileTimeTicks,
    pub(super) kernel: FileTimeTicks,
    pub(super) user: FileTimeTicks,
}

impl ProcessTimesRecord {
    pub(super) fn cpu_nanos(&self) -> u128 {
        self.kernel.saturating_add(self.user).nanos()
    }

    pub(super) fn creation_ticks(&self) -> u64 {
        self.creation.raw_ticks()
    }

    pub(super) fn uptime_secs(&self, now_unix_secs: u64) -> u64 {
        now_unix_secs.saturating_sub(self.creation.unix_secs())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct WinProcessMetrics {
    pub(super) times: ProcessTimesRecord,
    pub(super) working_set_bytes: u64,
}

#[derive(Clone, Copy)]
struct WinProcessCounter {
    creation_ticks: u64,
    sampled_at: Instant,
    cpu_nanos: u128,
}

impl WinProcessCounter {
    fn new(creation_ticks: u64, sampled_at: Instant, cpu_nanos: u128) -> Self {
        Self {
            creation_ticks,
            sampled_at,
            cpu_nanos,
        }
    }

    fn sample(self, creation_ticks: u64, sampled_at: Instant, cpu_nanos: u128) -> (Self, f32) {
        if self.creation_ticks != creation_ticks {
            return (Self::new(creation_ticks, sampled_at, cpu_nanos), 0.0);
        }
        let elapsed = sampled_at.saturating_duration_since(self.sampled_at);
        let used = cpu_nanos.saturating_sub(self.cpu_nanos);
        let next = Self::new(creation_ticks, sampled_at, cpu_nanos);
        if elapsed.is_zero() {
            return (next, 0.0);
        }
        (next, used as f32 * 100.0 / elapsed.as_nanos() as f32)
    }
}

struct WinLocalProcess {
    creation_ticks: u64,
    shell: String,
    cwd: String,
}

impl WinLocalProcess {
    fn discover(
        entry: &ProcessEntryRecord,
        executable: String,
        metrics: Option<WinProcessMetrics>,
    ) -> Option<Self> {
        if entry.pid == 0 || !LocalProcess::matches(&entry.exe_name, &executable) {
            return None;
        }
        let creation_ticks = metrics.map_or(0, |value| value.times.creation_ticks());
        Some(Self {
            creation_ticks,
            shell: if executable.is_empty() {
                entry.exe_name.clone()
            } else {
                executable
            },
            cwd: String::new(),
        })
    }

    fn snapshot(&self, now_unix_secs: u64) -> LocalProcess {
        let started_unix = FileTimeTicks(self.creation_ticks).unix_secs();
        LocalProcess {
            shell: self.shell.clone(),
            cwd: self.cwd.clone(),
            uptime_secs: now_unix_secs.saturating_sub(started_unix),
        }
    }
}

pub(super) struct WinProcessTree {
    parents: HashMap<u32, u32>,
    children: HashMap<u32, Vec<u32>>,
}

impl WinProcessTree {
    pub(super) fn from_entries(entries: &[ProcessEntryRecord]) -> Self {
        let mut parents = HashMap::with_capacity(entries.len());
        let mut children = HashMap::<u32, Vec<u32>>::new();
        for entry in entries {
            if entry.pid == 0 {
                continue;
            }
            let parent = if entry.ppid == 0 || entry.ppid == entry.pid {
                0
            } else {
                entry.ppid
            };
            parents.insert(entry.pid, parent);
            if parent != 0 {
                children.entry(parent).or_default().push(entry.pid);
            }
        }
        Self { parents, children }
    }

    pub(super) fn parent_of(&self, pid: u32) -> Option<u32> {
        self.parents.get(&pid).copied().filter(|&ppid| ppid != 0)
    }

    pub(super) fn select_pids(
        &self,
        local_roots: impl IntoIterator<Item = u32>,
        service_roots: Vec<u32>,
        tree_limit: usize,
    ) -> HashSet<u32> {
        let mut pids = HashSet::new();
        for pid in local_roots.into_iter().chain(service_roots) {
            if pid != 0 && self.parents.contains_key(&pid) {
                pids.insert(pid);
            }
        }
        let mut pending = pids.iter().copied().collect::<Vec<_>>();
        while let Some(pid) = pending.pop() {
            let Some(descendants) = self.children.get(&pid) else {
                continue;
            };
            for &child in descendants {
                if pids.len() >= tree_limit {
                    pending.clear();
                    break;
                }
                if pids.insert(child) {
                    pending.push(child);
                }
            }
        }
        pids
    }
}

#[derive(Default)]
pub(super) struct WinSamplerState {
    discovered: bool,
    local: HashMap<u32, WinLocalProcess>,
    counters: HashMap<u32, WinProcessCounter>,
}

impl WinSamplerState {
    pub(super) fn needs_initial_discovery(&self) -> bool {
        !self.discovered
    }

    pub(super) fn discover_with(
        &mut self,
        entries: &[ProcessEntryRecord],
        mut read_exe: impl FnMut(u32) -> String,
        mut read_metrics: impl FnMut(u32) -> Option<WinProcessMetrics>,
    ) {
        self.discovered = true;
        self.local.clear();
        for entry in entries {
            let executable = read_exe(entry.pid);
            if let Some(local) =
                WinLocalProcess::discover(entry, executable, read_metrics(entry.pid))
            {
                self.local.insert(entry.pid, local);
            }
        }
    }

    pub(super) fn snapshot_with(
        &mut self,
        entries: &[ProcessEntryRecord],
        service_roots: Vec<u32>,
        tree_limit: usize,
        now: Instant,
        now_unix_secs: u64,
        mut read_metrics: impl FnMut(u32) -> Option<WinProcessMetrics>,
    ) -> ProcessSnapshot {
        let tree = WinProcessTree::from_entries(entries);
        let pids = tree.select_pids(self.local.keys().copied(), service_roots, tree_limit);
        let mut samples = HashMap::new();
        let (mut local, mut stale) = (Vec::new(), Vec::new());
        for pid in &pids {
            let Some(metrics) = read_metrics(*pid) else {
                continue;
            };
            let creation_ticks = metrics.times.creation_ticks();
            let cpu = self.record_cpu(*pid, creation_ticks, metrics.times.cpu_nanos(), now);
            samples.insert(
                *pid,
                ProcSample {
                    parent: tree.parent_of(*pid),
                    cpu,
                    mem: metrics.working_set_bytes,
                },
            );
            if let Some(details) = self.local.get(pid) {
                if details.creation_ticks == 0 || details.creation_ticks == creation_ticks {
                    local.push((*pid, details.snapshot(now_unix_secs)));
                } else {
                    stale.push(*pid);
                }
            }
        }
        for pid in stale {
            self.local.remove(&pid);
        }
        self.counters.retain(|pid, _| pids.contains(pid));
        ProcessSnapshot {
            samples,
            local,
            cpu_ready: false,
        }
    }

    #[cfg(target_os = "windows")]
    pub(super) fn current_unix_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    fn record_cpu(&mut self, pid: u32, creation_ticks: u64, cpu_nanos: u128, now: Instant) -> f32 {
        let (next, cpu) = match self.counters.get(&pid).copied() {
            Some(counter) => counter.sample(creation_ticks, now, cpu_nanos),
            None => (WinProcessCounter::new(creation_ticks, now, cpu_nanos), 0.0),
        };
        self.counters.insert(pid, next);
        cpu
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn filetime_for_unix_secs(unix_secs: u64) -> FileTimeTicks {
        FileTimeTicks((unix_secs + WINDOWS_TO_UNIX_EPOCH_SECS) * TICKS_PER_SECOND)
    }

    #[test]
    fn filetime_ticks_convert_parts_nanos_and_unix_epoch_accurately() {
        let unix_2026 = 1_770_000_000u64;
        let ticks = (unix_2026 + WINDOWS_TO_UNIX_EPOCH_SECS) * TICKS_PER_SECOND;
        let low = ticks as u32;
        let high = (ticks >> 32) as u32;
        let parsed = FileTimeTicks::from_parts(low, high);

        assert_eq!(parsed.raw_ticks(), ticks);
        assert_eq!(parsed.unix_secs(), unix_2026);
        assert_eq!(FileTimeTicks(10_000_000).nanos(), 1_000_000_000);
        assert_eq!(FileTimeTicks(0).unix_secs(), 0);

        let times = ProcessTimesRecord {
            creation: parsed,
            kernel: FileTimeTicks(2_500_000),
            user: FileTimeTicks(5_000_000),
        };
        assert_eq!(times.cpu_nanos(), 750_000_000);
        assert_eq!(times.uptime_secs(unix_2026 + 42), 42);
    }

    #[test]
    fn process_entry_decodes_nul_terminated_utf16_exe_name() {
        let mut wide = [0u16; 260];
        for (slot, unit) in wide.iter_mut().zip("vmux_service.exe".encode_utf16()) {
            *slot = unit;
        }
        wide[20] = b'X' as u16;
        let record = ProcessEntryRecord::from_wide_exe(420, 100, &wide);
        assert_eq!(record.pid, 420);
        assert_eq!(record.ppid, 100);
        assert_eq!(record.exe_name, "vmux_service.exe");
    }

    #[test]
    fn process_tree_filters_pid_zero_handles_cycles_and_enforces_tree_limit() {
        let entries = vec![
            ProcessEntryRecord {
                pid: 0,
                ppid: 0,
                exe_name: "[System Process]".to_string(),
            },
            ProcessEntryRecord {
                pid: 10,
                ppid: 10,
                exe_name: "vmux_desktop.exe".to_string(),
            },
            ProcessEntryRecord {
                pid: 20,
                ppid: 10,
                exe_name: "pwsh.exe".to_string(),
            },
            ProcessEntryRecord {
                pid: 30,
                ppid: 20,
                exe_name: "child_a.exe".to_string(),
            },
            ProcessEntryRecord {
                pid: 40,
                ppid: 20,
                exe_name: "child_b.exe".to_string(),
            },
            ProcessEntryRecord {
                pid: 50,
                ppid: 60,
                exe_name: "cycle_a.exe".to_string(),
            },
            ProcessEntryRecord {
                pid: 60,
                ppid: 50,
                exe_name: "cycle_b.exe".to_string(),
            },
        ];
        let tree = WinProcessTree::from_entries(&entries);
        assert_eq!(tree.parent_of(10), None);
        assert_eq!(tree.parent_of(20), Some(10));

        let capped = tree.select_pids([10], vec![0, 999], 3);
        assert_eq!(capped.len(), 3);
        assert!(capped.contains(&10));
        assert!(!capped.contains(&0));
        assert!(!capped.contains(&999));

        let cycle = tree.select_pids([50], Vec::new(), 16);
        assert_eq!(cycle, HashSet::from([50, 60]));
    }

    #[test]
    fn sampler_discovers_vmux_computes_cpu_delta_and_resets_on_pid_reuse() {
        let entries = vec![
            ProcessEntryRecord {
                pid: 100,
                ppid: 4,
                exe_name: "vmux_desktop.exe".to_string(),
            },
            ProcessEntryRecord {
                pid: 200,
                ppid: 100,
                exe_name: "pwsh.exe".to_string(),
            },
            ProcessEntryRecord {
                pid: 300,
                ppid: 4,
                exe_name: "notepad.exe".to_string(),
            },
        ];
        let start_100 = filetime_for_unix_secs(1_000);
        let start_200 = filetime_for_unix_secs(1_100);
        let mut metrics = HashMap::from([
            (
                100u32,
                WinProcessMetrics {
                    times: ProcessTimesRecord {
                        creation: start_100,
                        kernel: FileTimeTicks(2_000_000),
                        user: FileTimeTicks(3_000_000),
                    },
                    working_set_bytes: 64 * 1024 * 1024,
                },
            ),
            (
                200u32,
                WinProcessMetrics {
                    times: ProcessTimesRecord {
                        creation: start_200,
                        kernel: FileTimeTicks(1_000_000),
                        user: FileTimeTicks(1_000_000),
                    },
                    working_set_bytes: 16 * 1024 * 1024,
                },
            ),
        ]);

        let mut sampler = WinSamplerState::default();
        assert!(sampler.needs_initial_discovery());
        sampler.discover_with(
            &entries,
            |pid| match pid {
                100 => r"C:\Program Files\Vmux\vmux_desktop.exe".to_string(),
                _ => String::new(),
            },
            |pid| metrics.get(&pid).copied(),
        );
        assert!(!sampler.needs_initial_discovery());

        let t0 = Instant::now();
        let first = sampler.snapshot_with(&entries, Vec::new(), 64, t0, 1_500, |pid| {
            metrics.get(&pid).copied()
        });
        assert_eq!(first.local.len(), 1);
        assert_eq!(first.local[0].0, 100);
        assert_eq!(
            first.local[0].1.shell,
            r"C:\Program Files\Vmux\vmux_desktop.exe"
        );
        assert_eq!(first.local[0].1.uptime_secs, 500);
        assert_eq!(first.samples.get(&100).unwrap().mem, 64 * 1024 * 1024);
        assert_eq!(first.samples.get(&100).unwrap().cpu, 0.0);
        assert_eq!(first.samples.get(&200).unwrap().parent, Some(100));
        assert!(!first.samples.contains_key(&300));

        metrics.get_mut(&100).unwrap().times.user = FileTimeTicks(8_000_000);
        metrics.insert(
            200,
            WinProcessMetrics {
                times: ProcessTimesRecord {
                    creation: filetime_for_unix_secs(1_501),
                    kernel: FileTimeTicks(90_000_000),
                    user: FileTimeTicks(90_000_000),
                },
                working_set_bytes: 32 * 1024 * 1024,
            },
        );

        let second = sampler.snapshot_with(
            &entries,
            Vec::new(),
            64,
            t0 + Duration::from_secs(1),
            1_501,
            |pid| metrics.get(&pid).copied(),
        );
        assert!((second.samples.get(&100).unwrap().cpu - 50.0).abs() < 0.01);
        assert_eq!(second.samples.get(&200).unwrap().cpu, 0.0);

        metrics.get_mut(&100).unwrap().times.creation = filetime_for_unix_secs(1_502);
        let third = sampler.snapshot_with(
            &entries,
            Vec::new(),
            64,
            t0 + Duration::from_secs(2),
            1_502,
            |pid| metrics.get(&pid).copied(),
        );
        assert!(third.local.is_empty());
    }
}
