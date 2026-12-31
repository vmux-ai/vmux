use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::{mem, ptr, slice, str};

use super::{DefaultShell, SamplerDiscovered, SamplerNeedsDiscovery, SamplerSnapshotRequest};
use crate::host::cli::{ProcessTerminalEnv, TerminalEnvConfig};
use crate::host::process_sampler::{LocalProcess, ProcSample, ProcessSnapshot};

#[derive(Default)]
pub(crate) struct MacProcessSamplerBackend {
    discovered: bool,
    local: HashMap<u32, MacLocalProcess>,
    counters: HashMap<u32, ProcessCounter>,
}

impl From<()> for DefaultShell {
    fn from((): ()) -> Self {
        Self(
            TerminalEnvConfig::from(ProcessTerminalEnv)
                .shell
                .unwrap_or_else(|| "/bin/zsh".to_string()),
        )
    }
}

impl From<&MacProcessSamplerBackend> for SamplerNeedsDiscovery {
    fn from(backend: &MacProcessSamplerBackend) -> Self {
        Self(!backend.discovered)
    }
}

impl From<&mut MacProcessSamplerBackend> for SamplerDiscovered {
    fn from(backend: &mut MacProcessSamplerBackend) -> Self {
        backend.discovered = true;
        backend.local.clear();
        let mut executable_buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        for pid in AllMacPids::from(()).0 {
            let Ok(process) = MacProcess::try_from(pid) else {
                continue;
            };
            let name = MacProcessName::from(&process).0;
            let executable = MacExecutable::from((&process, executable_buffer.as_mut_slice())).0;
            if LocalProcess::try_from((name.as_str(), executable)).is_ok() {
                backend
                    .local
                    .insert(pid, MacLocalProcess::from((&process, executable)));
            }
        }
        Self(())
    }
}

impl From<SamplerSnapshotRequest<'_>> for ProcessSnapshot {
    #[allow(deprecated)]
    fn from(request: SamplerSnapshotRequest<'_>) -> Self {
        let SamplerSnapshotRequest {
            backend,
            service_roots,
            tree_limit,
            now,
        } = request;
        let mut pids = backend.local.keys().copied().collect::<HashSet<_>>();
        pids.extend(service_roots);
        let mut pending = pids.iter().copied().collect::<Vec<_>>();
        while let Some(pid) = pending.pop() {
            for child in ChildMacPids::from(pid).0 {
                if pids.len() >= tree_limit {
                    pending.clear();
                    break;
                }
                if pids.insert(child) {
                    pending.push(child);
                }
            }
        }

        let mut samples = HashMap::new();
        let (mut local, mut stale) = (Vec::new(), Vec::new());
        for pid in &pids {
            let Ok(process) = MacProcess::try_from(*pid) else {
                continue;
            };
            let Ok(MacTaskInfo(task)) = MacTaskInfo::try_from(&process) else {
                continue;
            };
            let total = ScaledMachNanos::from(&task).0;
            let started_at = process.info.pbi_start_tvsec;
            let CounterSample(next_counter, cpu) =
                CounterSample::from((backend.counters.get(pid).copied(), started_at, now, total));
            backend.counters.insert(*pid, next_counter);
            samples.insert(
                *pid,
                ProcSample {
                    parent: (process.info.pbi_ppid != 0).then_some(process.info.pbi_ppid),
                    cpu,
                    mem: task.pti_resident_size,
                },
            );
            if let Some(details) = backend.local.get(pid) {
                if details.started_at == started_at {
                    local.push((*pid, LocalProcess::from(details)));
                } else {
                    stale.push(*pid);
                }
            }
        }
        for pid in stale {
            backend.local.remove(&pid);
        }
        backend.counters.retain(|pid, _| pids.contains(pid));
        ProcessSnapshot {
            samples,
            local,
            cpu_ready: false,
        }
    }
}

struct MacLocalProcess {
    started_at: u64,
    shell: String,
    cwd: String,
}

impl From<(&MacProcess, &str)> for MacLocalProcess {
    fn from((process, executable): (&MacProcess, &str)) -> Self {
        Self {
            started_at: process.info.pbi_start_tvsec,
            shell: if executable.is_empty() {
                MacProcessName::from(process).0
            } else {
                executable.to_string()
            },
            cwd: MacProcessCwd::from(process).0,
        }
    }
}

impl From<&MacLocalProcess> for LocalProcess {
    fn from(process: &MacLocalProcess) -> Self {
        let unix_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self {
            shell: process.shell.clone(),
            cwd: process.cwd.clone(),
            uptime_secs: unix_time.saturating_sub(process.started_at),
        }
    }
}

struct MachTimebase(u32, u32);

impl Default for MachTimebase {
    #[allow(deprecated)]
    fn default() -> Self {
        static TIMEBASE: OnceLock<(u32, u32)> = OnceLock::new();
        let (numer, denom) = *TIMEBASE.get_or_init(|| {
            let mut info = libc::mach_timebase_info_data_t { numer: 0, denom: 0 };
            let status = unsafe { libc::mach_timebase_info(&mut info) };
            if status == 0 && info.numer > 0 && info.denom > 0 {
                (info.numer, info.denom)
            } else {
                (1, 1)
            }
        });
        Self(numer, denom)
    }
}

struct ScaledMachNanos(u128);

impl From<(MachTimebase, u64)> for ScaledMachNanos {
    fn from((timebase, ticks): (MachTimebase, u64)) -> Self {
        if timebase.1 == 0 {
            return Self(u128::from(ticks));
        }
        Self(u128::from(ticks).saturating_mul(u128::from(timebase.0)) / u128::from(timebase.1))
    }
}

impl From<&libc::proc_taskinfo> for ScaledMachNanos {
    fn from(task: &libc::proc_taskinfo) -> Self {
        Self::from((
            MachTimebase::default(),
            task.pti_total_user.saturating_add(task.pti_total_system),
        ))
    }
}

#[derive(Clone, Copy)]
struct ProcessCounter {
    started_at: u64,
    sampled_at: Instant,
    cpu_time: u128,
}

struct CounterSample(ProcessCounter, f32);

impl From<(Option<ProcessCounter>, u64, Instant, u128)> for CounterSample {
    fn from(
        (previous, started_at, sampled_at, cpu_time): (Option<ProcessCounter>, u64, Instant, u128),
    ) -> Self {
        let next = ProcessCounter {
            started_at,
            sampled_at,
            cpu_time,
        };
        let Some(prev) = previous else {
            return Self(next, 0.0);
        };
        if prev.started_at != started_at {
            return Self(next, 0.0);
        }
        let elapsed = sampled_at.saturating_duration_since(prev.sampled_at);
        let used = cpu_time.saturating_sub(prev.cpu_time);
        if elapsed.is_zero() {
            return Self(next, 0.0);
        }
        Self(next, used as f32 * 100.0 / elapsed.as_nanos() as f32)
    }
}

struct MacProcess {
    pid: u32,
    info: libc::proc_bsdinfo,
}

impl TryFrom<u32> for MacProcess {
    type Error = ();

    fn try_from(pid: u32) -> Result<Self, Self::Error> {
        let mut info = unsafe { mem::zeroed::<libc::proc_bsdinfo>() };
        let size = mem::size_of::<libc::proc_bsdinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                pid as i32,
                libc::PROC_PIDTBSDINFO,
                0,
                &mut info as *mut _ as *mut libc::c_void,
                size,
            )
        };
        if read == size {
            Ok(Self { pid, info })
        } else {
            Err(())
        }
    }
}

struct AllMacPids(Vec<u32>);

impl From<()> for AllMacPids {
    fn from((): ()) -> Self {
        let count = unsafe { libc::proc_listallpids(ptr::null_mut(), 0) };
        if count <= 0 {
            return Self(Vec::new());
        }
        let mut pids = vec![0u32; count as usize];
        let size = (pids.len() * mem::size_of::<u32>()) as i32;
        let read = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
        if read <= 0 {
            return Self(Vec::new());
        }
        pids.truncate((read as usize).min(pids.len()));
        pids.retain(|pid| *pid != 0);
        Self(pids)
    }
}

struct ChildMacPids(Vec<u32>);

impl From<u32> for ChildMacPids {
    fn from(pid: u32) -> Self {
        let count = unsafe { libc::proc_listchildpids(pid as i32, ptr::null_mut(), 0) };
        if count <= 0 {
            return Self(Vec::new());
        }
        let mut pids = vec![0u32; count as usize];
        let size = (pids.len() * mem::size_of::<u32>()) as i32;
        let read = unsafe { libc::proc_listchildpids(pid as i32, pids.as_mut_ptr().cast(), size) };
        if read <= 0 {
            return Self(Vec::new());
        }
        pids.truncate((read as usize).min(pids.len()));
        pids.retain(|child| *child != 0);
        Self(pids)
    }
}

struct MacTaskInfo(libc::proc_taskinfo);

impl TryFrom<&MacProcess> for MacTaskInfo {
    type Error = ();

    fn try_from(process: &MacProcess) -> Result<Self, Self::Error> {
        let mut task = unsafe { mem::zeroed::<libc::proc_taskinfo>() };
        let size = mem::size_of::<libc::proc_taskinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                process.pid as i32,
                libc::PROC_PIDTASKINFO,
                0,
                &mut task as *mut _ as *mut libc::c_void,
                size,
            )
        };
        if read == size {
            Ok(Self(task))
        } else {
            Err(())
        }
    }
}

struct CCharString(String);

impl<const N: usize> From<&[libc::c_char; N]> for CCharString {
    fn from(value: &[libc::c_char; N]) -> Self {
        let bytes = unsafe { slice::from_raw_parts(value.as_ptr().cast::<u8>(), N) };
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        Self(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }
}

struct MacProcessName(String);

impl From<&MacProcess> for MacProcessName {
    fn from(process: &MacProcess) -> Self {
        let name = CCharString::from(&process.info.pbi_name).0;
        if name.is_empty() {
            Self(CCharString::from(&process.info.pbi_comm).0)
        } else {
            Self(name)
        }
    }
}

struct MacExecutable<'a>(&'a str);

impl<'a> From<(&MacProcess, &'a mut [u8])> for MacExecutable<'a> {
    fn from((process, buffer): (&MacProcess, &'a mut [u8])) -> Self {
        let read = unsafe {
            libc::proc_pidpath(
                process.pid as i32,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
            )
        };
        if read <= 0 {
            return Self("");
        }
        Self(str::from_utf8(&buffer[..read as usize]).unwrap_or_default())
    }
}

struct MacProcessCwd(String);

impl From<&MacProcess> for MacProcessCwd {
    fn from(process: &MacProcess) -> Self {
        let mut paths = unsafe { mem::zeroed::<libc::proc_vnodepathinfo>() };
        let size = mem::size_of::<libc::proc_vnodepathinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                process.pid as i32,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                &mut paths as *mut _ as *mut libc::c_void,
                size,
            )
        };
        if read != size {
            return Self(String::new());
        }
        let path = paths.pvi_cdir.vip_path.as_ptr().cast::<libc::c_char>();
        let bytes = unsafe { slice::from_raw_parts(path.cast::<u8>(), libc::MAXPATHLEN as usize) };
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        Self(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::process;
    use std::time::Duration;

    use super::*;

    #[test]
    fn process_counter_compares_cpu_nanoseconds_to_elapsed_nanoseconds() {
        let now = Instant::now();
        let counter = ProcessCounter {
            started_at: 10,
            sampled_at: now,
            cpu_time: 500_000_000,
        };
        let CounterSample(counter, cpu) = CounterSample::from((
            Some(counter),
            10,
            now + Duration::from_secs(1),
            1_000_000_000,
        ));
        assert_eq!(cpu, 50.0);
        let CounterSample(counter, cpu) = CounterSample::from((
            Some(counter),
            10,
            now + Duration::from_secs(3),
            5_000_000_000,
        ));
        assert_eq!(cpu, 200.0);
        let CounterSample(_, cpu) =
            CounterSample::from((Some(counter), 11, now + Duration::from_secs(4), 100_000_000));
        assert_eq!(cpu, 0.0);
    }

    #[test]
    fn native_sampler_reads_the_current_process() {
        let pid = process::id();
        assert!(AllMacPids::from(()).0.contains(&pid));
        assert!(MacTaskInfo::try_from(&MacProcess::try_from(pid).unwrap()).is_ok());
        let base = MachTimebase::default();
        assert!(base.0 > 0);
        assert!(base.1 > 0);
    }

    #[test]
    fn scale_mach_ticks_converts_timebase_without_overflow() {
        assert_eq!(
            ScaledMachNanos::from((MachTimebase(125, 3), 24_000_000)).0,
            1_000_000_000
        );
        assert_eq!(
            ScaledMachNanos::from((MachTimebase(1, 1), 500_000_000)).0,
            500_000_000
        );
        assert_eq!(
            ScaledMachNanos::from((MachTimebase(125, 3), u64::MAX / 2)).0,
            u128::from(u64::MAX / 2) * 125 / 3
        );
        assert_eq!(ScaledMachNanos::from((MachTimebase(125, 0), 42)).0, 42);
    }
}
