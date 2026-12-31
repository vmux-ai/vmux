use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::host::process_sampler::{LocalProcess, ProcSample, ProcessSnapshot};
use crate::platform::SamplerDiscovered;

const TICKS_PER_SECOND: u64 = 10_000_000;
const NANOS_PER_TICK: u128 = 100;
const WINDOWS_TO_UNIX_EPOCH_SECS: u64 = 11_644_473_600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct FileTimeTicks(pub(super) u64);

impl From<(u32, u32)> for FileTimeTicks {
    fn from((low, high): (u32, u32)) -> Self {
        Self((u64::from(high) << 32) | u64::from(low))
    }
}

impl From<FileTimeTicks> for u128 {
    fn from(ticks: FileTimeTicks) -> Self {
        Self::from(ticks.0).saturating_mul(NANOS_PER_TICK)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProcessEntryRecord {
    pub(super) pid: u32,
    pub(super) ppid: u32,
    pub(super) exe_name: String,
}

impl From<(u32, u32, &[u16])> for ProcessEntryRecord {
    fn from((pid, ppid, exe_wide): (u32, u32, &[u16])) -> Self {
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

impl From<ProcessTimesRecord> for u128 {
    fn from(times: ProcessTimesRecord) -> Self {
        Self::from(FileTimeTicks(times.kernel.0.saturating_add(times.user.0)))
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

struct WinLocalProcess {
    creation_ticks: u64,
    shell: String,
    cwd: String,
}

impl TryFrom<(&ProcessEntryRecord, String, Option<WinProcessMetrics>)> for WinLocalProcess {
    type Error = ();

    fn try_from(
        (entry, executable, metrics): (&ProcessEntryRecord, String, Option<WinProcessMetrics>),
    ) -> Result<Self, Self::Error> {
        if entry.pid == 0
            || LocalProcess::try_from((entry.exe_name.as_str(), executable.as_str())).is_err()
        {
            return Err(());
        }
        let creation_ticks = metrics.map_or(0, |value| value.times.creation.0);
        Ok(Self {
            creation_ticks,
            shell: if executable.is_empty() {
                entry.exe_name.clone()
            } else {
                executable
            },
            cwd: String::new(),
        })
    }
}

impl From<(&WinLocalProcess, u64)> for LocalProcess {
    fn from((process, now_unix_secs): (&WinLocalProcess, u64)) -> Self {
        let started_unix =
            (process.creation_ticks / TICKS_PER_SECOND).saturating_sub(WINDOWS_TO_UNIX_EPOCH_SECS);
        Self {
            shell: process.shell.clone(),
            cwd: process.cwd.clone(),
            uptime_secs: now_unix_secs.saturating_sub(started_unix),
        }
    }
}

pub(super) struct WinProcessTree {
    parents: HashMap<u32, u32>,
    children: HashMap<u32, Vec<u32>>,
}

impl From<&[ProcessEntryRecord]> for WinProcessTree {
    fn from(entries: &[ProcessEntryRecord]) -> Self {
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
}

struct SelectedPids(HashSet<u32>);

impl From<(&WinProcessTree, Vec<u32>, usize)> for SelectedPids {
    fn from((tree, roots, tree_limit): (&WinProcessTree, Vec<u32>, usize)) -> Self {
        let mut pids = HashSet::new();
        for pid in roots {
            if pid != 0 && tree.parents.contains_key(&pid) {
                pids.insert(pid);
            }
        }
        let mut pending = pids.iter().copied().collect::<Vec<_>>();
        while let Some(pid) = pending.pop() {
            let Some(descendants) = tree.children.get(&pid) else {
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
        Self(pids)
    }
}

#[derive(Default)]
pub(super) struct WinSamplerState {
    pub(super) discovered: bool,
    local: HashMap<u32, WinLocalProcess>,
    counters: HashMap<u32, WinProcessCounter>,
}

impl<E, M> From<(&mut WinSamplerState, &[ProcessEntryRecord], E, M)> for SamplerDiscovered
where
    E: FnMut(u32) -> String,
    M: FnMut(u32) -> Option<WinProcessMetrics>,
{
    fn from(
        (state, entries, mut read_exe, mut read_metrics): (
            &mut WinSamplerState,
            &[ProcessEntryRecord],
            E,
            M,
        ),
    ) -> Self {
        state.discovered = true;
        state.local.clear();
        for entry in entries {
            let executable = read_exe(entry.pid);
            let metrics = read_metrics(entry.pid);
            if let Ok(local) = WinLocalProcess::try_from((entry, executable, metrics)) {
                state.local.insert(entry.pid, local);
            }
        }
        Self(())
    }
}

impl<M>
    From<(
        &mut WinSamplerState,
        &[ProcessEntryRecord],
        Vec<u32>,
        usize,
        Instant,
        u64,
        M,
    )> for ProcessSnapshot
where
    M: FnMut(u32) -> Option<WinProcessMetrics>,
{
    fn from(
        (state, entries, service_roots, tree_limit, now, now_unix_secs, mut read_metrics): (
            &mut WinSamplerState,
            &[ProcessEntryRecord],
            Vec<u32>,
            usize,
            Instant,
            u64,
            M,
        ),
    ) -> Self {
        let tree = WinProcessTree::from(entries);
        let mut roots: Vec<u32> = state.local.keys().copied().collect();
        roots.extend(service_roots);
        let pids = SelectedPids::from((&tree, roots, tree_limit)).0;
        let mut samples = HashMap::new();
        let (mut local, mut stale) = (Vec::new(), Vec::new());
        for pid in &pids {
            let Some(metrics) = read_metrics(*pid) else {
                continue;
            };
            let creation_ticks = metrics.times.creation.0;
            let cpu_nanos = u128::from(metrics.times);
            let next = WinProcessCounter {
                creation_ticks,
                sampled_at: now,
                cpu_nanos,
            };
            let cpu = match state.counters.get(pid).copied() {
                Some(prev) if prev.creation_ticks == creation_ticks => {
                    let elapsed = now.saturating_duration_since(prev.sampled_at);
                    if elapsed.is_zero() {
                        0.0
                    } else {
                        cpu_nanos.saturating_sub(prev.cpu_nanos) as f32 * 100.0
                            / elapsed.as_nanos() as f32
                    }
                }
                _ => 0.0,
            };
            state.counters.insert(*pid, next);
            samples.insert(
                *pid,
                ProcSample {
                    parent: tree.parents.get(pid).copied().filter(|&ppid| ppid != 0),
                    cpu,
                    mem: metrics.working_set_bytes,
                },
            );
            if let Some(details) = state.local.get(pid) {
                if details.creation_ticks == 0 || details.creation_ticks == creation_ticks {
                    local.push((*pid, LocalProcess::from((details, now_unix_secs))));
                } else {
                    stale.push(*pid);
                }
            }
        }
        for pid in stale {
            state.local.remove(&pid);
        }
        state.counters.retain(|pid, _| pids.contains(pid));
        Self {
            samples,
            local,
            cpu_ready: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn filetime_for_unix_secs(unix_secs: u64) -> FileTimeTicks {
        FileTimeTicks((unix_secs + WINDOWS_TO_UNIX_EPOCH_SECS) * TICKS_PER_SECOND)
    }

    fn unix_secs(ticks: FileTimeTicks) -> u64 {
        (ticks.0 / TICKS_PER_SECOND).saturating_sub(WINDOWS_TO_UNIX_EPOCH_SECS)
    }

    #[test]
    fn filetime_ticks_convert_parts_nanos_and_unix_epoch_accurately() {
        let unix_2026 = 1_770_000_000u64;
        let ticks = (unix_2026 + WINDOWS_TO_UNIX_EPOCH_SECS) * TICKS_PER_SECOND;
        let low = ticks as u32;
        let high = (ticks >> 32) as u32;
        let parsed = FileTimeTicks::from((low, high));

        assert_eq!(parsed.0, ticks);
        assert_eq!(unix_secs(parsed), unix_2026);
        assert_eq!(u128::from(FileTimeTicks(10_000_000)), 1_000_000_000);
        assert_eq!(unix_secs(FileTimeTicks(0)), 0);

        let times = ProcessTimesRecord {
            creation: parsed,
            kernel: FileTimeTicks(2_500_000),
            user: FileTimeTicks(5_000_000),
        };
        assert_eq!(u128::from(times), 750_000_000);
        assert_eq!(
            (unix_2026 + 42).saturating_sub(unix_secs(times.creation)),
            42
        );
    }

    #[test]
    fn process_entry_decodes_nul_terminated_utf16_exe_name() {
        let mut wide = [0u16; 260];
        for (slot, unit) in wide.iter_mut().zip("vmux_service.exe".encode_utf16()) {
            *slot = unit;
        }
        wide[20] = b'X' as u16;
        let record = ProcessEntryRecord::from((420, 100, wide.as_slice()));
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
        let tree = WinProcessTree::from(entries.as_slice());
        assert_eq!(tree.parents.get(&10).copied().filter(|&p| p != 0), None);
        assert_eq!(tree.parents.get(&20).copied().filter(|&p| p != 0), Some(10));

        let capped = SelectedPids::from((&tree, vec![10, 0, 999], 3)).0;
        assert_eq!(capped.len(), 3);
        assert!(capped.contains(&10));
        assert!(!capped.contains(&0));
        assert!(!capped.contains(&999));

        let cycle = SelectedPids::from((&tree, vec![50], 16)).0;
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
        assert!(!sampler.discovered);
        let _ = SamplerDiscovered::from((
            &mut sampler,
            entries.as_slice(),
            |pid| match pid {
                100 => r"C:\Program Files\Vmux\vmux_desktop.exe".to_string(),
                _ => String::new(),
            },
            |pid| metrics.get(&pid).copied(),
        ));
        assert!(sampler.discovered);

        let t0 = Instant::now();
        let first = ProcessSnapshot::from((
            &mut sampler,
            entries.as_slice(),
            Vec::new(),
            64,
            t0,
            1_500,
            |pid| metrics.get(&pid).copied(),
        ));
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

        let second = ProcessSnapshot::from((
            &mut sampler,
            entries.as_slice(),
            Vec::new(),
            64,
            t0 + Duration::from_secs(1),
            1_501,
            |pid| metrics.get(&pid).copied(),
        ));
        assert!((second.samples.get(&100).unwrap().cpu - 50.0).abs() < 0.01);
        assert_eq!(second.samples.get(&200).unwrap().cpu, 0.0);

        metrics.get_mut(&100).unwrap().times.creation = filetime_for_unix_secs(1_502);
        let third = ProcessSnapshot::from((
            &mut sampler,
            entries.as_slice(),
            Vec::new(),
            64,
            t0 + Duration::from_secs(2),
            1_502,
            |pid| metrics.get(&pid).copied(),
        ));
        assert!(third.local.is_empty());
    }
}
