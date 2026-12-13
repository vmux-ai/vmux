use bevy_time::{Timer, TimerMode};
#[cfg(target_os = "macos")]
use std::collections::{HashMap, HashSet};
#[cfg(target_os = "macos")]
use std::sync::OnceLock;
use std::time::Duration;
#[cfg(any(target_os = "macos", test))]
use std::time::Instant;

use discovery::DiscoveryGate;
pub(super) use discovery::{LocalProcess, ProcSample, ProcessSnapshot};
#[cfg(not(target_os = "macos"))]
use monitored::MonitoredProcesses;

mod discovery;
#[cfg(not(target_os = "macos"))]
mod monitored;

pub(super) struct ProcessSampler {
    sample_poll: Timer,
    discovery: DiscoveryGate,
    sampled: bool,
    #[cfg(target_os = "macos")]
    discovered: bool,
    #[cfg(target_os = "macos")]
    local: HashMap<u32, MacLocalProcess>,
    #[cfg(target_os = "macos")]
    counters: HashMap<u32, ProcessCounter>,
    #[cfg(not(target_os = "macos"))]
    system: sysinfo::System,
}

impl ProcessSampler {
    const PROCESS_TREE_LIMIT: usize = 4096;
    const SAMPLE_INTERVAL: Duration = Duration::from_secs(5);
    const CPU_WARMUP_INTERVAL: Duration = Duration::from_millis(250);
}

impl Default for ProcessSampler {
    fn default() -> Self {
        Self {
            sample_poll: Timer::new(Self::CPU_WARMUP_INTERVAL, TimerMode::Repeating),
            discovery: DiscoveryGate::default(),
            sampled: false,
            #[cfg(target_os = "macos")]
            discovered: false,
            #[cfg(target_os = "macos")]
            local: HashMap::new(),
            #[cfg(target_os = "macos")]
            counters: HashMap::new(),
            #[cfg(not(target_os = "macos"))]
            system: sysinfo::System::new(),
        }
    }
}

#[cfg(target_os = "macos")]
impl ProcessSampler {
    pub fn refresh(
        &mut self,
        delta: Duration,
        immediate: bool,
        rediscover: bool,
        service_roots: impl IntoIterator<Item = u32>,
    ) -> Option<ProcessSnapshot> {
        self.sample_poll.tick(delta);
        self.discovery.tick(delta, rediscover);
        if !immediate && !self.sample_poll.just_finished() {
            return None;
        }
        if self.discovery.due(!self.discovered) {
            self.discover();
            self.discovery.finish();
        }
        self.sample_poll.reset();
        let mut snapshot = self.snapshot(service_roots);
        snapshot.cpu_ready = self.sampled;
        self.sample_poll.set_duration(if self.sampled {
            Self::SAMPLE_INTERVAL
        } else {
            Self::CPU_WARMUP_INTERVAL
        });
        self.sampled = true;
        Some(snapshot)
    }

    fn discover(&mut self) {
        self.discovered = true;
        self.local.clear();
        let mut executable_buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        for pid in MacProcess::all() {
            let Some(process) = MacProcess::new(pid) else {
                continue;
            };
            let name = process.name();
            let executable = process.executable(&mut executable_buffer);
            if LocalProcess::matches(&name, executable) {
                self.local
                    .insert(pid, MacLocalProcess::read(&process, executable));
            }
        }
    }

    #[allow(deprecated)]
    fn snapshot(&mut self, service_roots: impl IntoIterator<Item = u32>) -> ProcessSnapshot {
        let mut pids = self.local.keys().copied().collect::<HashSet<_>>();
        pids.extend(service_roots);
        let mut pending = pids.iter().copied().collect::<Vec<_>>();
        while let Some(pid) = pending.pop() {
            for child in MacProcess::children(pid) {
                if pids.len() >= Self::PROCESS_TREE_LIMIT {
                    pending.clear();
                    break;
                }
                if pids.insert(child) {
                    pending.push(child);
                }
            }
        }

        let now = Instant::now();
        let mut samples = HashMap::new();
        let (mut local, mut stale) = (Vec::new(), Vec::new());
        for pid in &pids {
            let Some(process) = MacProcess::new(*pid) else {
                continue;
            };
            let Some(task) = process.task() else {
                continue;
            };
            let total = MachTimebase::of(&task);
            let cpu = self
                .counters
                .entry(*pid)
                .or_insert_with(|| ProcessCounter::new(process.started_at(), now, total))
                .update(process.started_at(), now, total);
            samples.insert(
                *pid,
                ProcSample {
                    parent: process.parent(),
                    cpu,
                    mem: task.pti_resident_size,
                },
            );
            if let Some(details) = self.local.get(pid) {
                if details.started_at == process.started_at() {
                    local.push((*pid, details.snapshot()));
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
}

#[cfg(target_os = "macos")]
struct MacLocalProcess {
    started_at: u64,
    shell: String,
    cwd: String,
}

#[cfg(target_os = "macos")]
impl MacLocalProcess {
    fn read(process: &MacProcess, executable: &str) -> Self {
        Self {
            started_at: process.started_at(),
            shell: if executable.is_empty() {
                process.name()
            } else {
                executable.to_string()
            },
            cwd: process.cwd(),
        }
    }

    fn snapshot(&self) -> LocalProcess {
        LocalProcess {
            shell: self.shell.clone(),
            cwd: self.cwd.clone(),
            uptime_secs: Self::unix_time().saturating_sub(self.started_at),
        }
    }

    fn unix_time() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
}

#[cfg(any(target_os = "macos", test))]
struct MachTimebase(u32, u32);

#[cfg(any(target_os = "macos", test))]
impl MachTimebase {
    #[cfg(target_os = "macos")]
    #[allow(deprecated)]
    fn current() -> Self {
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

    #[cfg(target_os = "macos")]
    fn of(task: &libc::proc_taskinfo) -> u128 {
        Self::current().ticks_to_nanos(task.pti_total_user.saturating_add(task.pti_total_system))
    }

    fn ticks_to_nanos(&self, ticks: u64) -> u128 {
        if self.1 == 0 {
            return u128::from(ticks);
        }
        u128::from(ticks).saturating_mul(u128::from(self.0)) / u128::from(self.1)
    }
}

#[cfg(target_os = "macos")]
struct ProcessCounter {
    started_at: u64,
    sampled_at: Instant,
    cpu_time: u128,
}

#[cfg(target_os = "macos")]
impl ProcessCounter {
    fn new(started_at: u64, sampled_at: Instant, cpu_time: u128) -> Self {
        Self {
            started_at,
            sampled_at,
            cpu_time,
        }
    }

    fn update(&mut self, started_at: u64, sampled_at: Instant, cpu_time: u128) -> f32 {
        if self.started_at != started_at {
            *self = Self::new(started_at, sampled_at, cpu_time);
            return 0.0;
        }
        let elapsed = sampled_at.saturating_duration_since(self.sampled_at);
        let used = cpu_time.saturating_sub(self.cpu_time);
        self.sampled_at = sampled_at;
        self.cpu_time = cpu_time;
        if elapsed.is_zero() {
            return 0.0;
        }
        used as f32 * 100.0 / elapsed.as_nanos() as f32
    }
}

#[cfg(target_os = "macos")]
struct MacProcess {
    pid: u32,
    info: libc::proc_bsdinfo,
}

#[cfg(target_os = "macos")]
impl MacProcess {
    fn new(pid: u32) -> Option<Self> {
        let mut info = unsafe { std::mem::zeroed::<libc::proc_bsdinfo>() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                pid as i32,
                libc::PROC_PIDTBSDINFO,
                0,
                &mut info as *mut _ as *mut libc::c_void,
                size,
            )
        };
        (read == size).then_some(Self { pid, info })
    }

    fn all() -> Vec<u32> {
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        Self::read_pid_list(count, |buffer, size| unsafe {
            libc::proc_listallpids(buffer, size)
        })
    }

    fn children(pid: u32) -> Vec<u32> {
        let count = unsafe { libc::proc_listchildpids(pid as i32, std::ptr::null_mut(), 0) };
        Self::read_pid_list(count, |buffer, size| unsafe {
            libc::proc_listchildpids(pid as i32, buffer, size)
        })
    }

    fn read_pid_list(count: i32, read: impl FnOnce(*mut libc::c_void, i32) -> i32) -> Vec<u32> {
        if count <= 0 {
            return Vec::new();
        }
        let mut pids = vec![0u32; count as usize];
        let size = (pids.len() * std::mem::size_of::<u32>()) as i32;
        let read = read(pids.as_mut_ptr().cast(), size);
        if read <= 0 {
            return Vec::new();
        }
        pids.truncate((read as usize).min(pids.len()));
        pids.retain(|pid| *pid != 0);
        pids
    }

    fn task(&self) -> Option<libc::proc_taskinfo> {
        let mut task = unsafe { std::mem::zeroed::<libc::proc_taskinfo>() };
        let size = std::mem::size_of::<libc::proc_taskinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                self.pid as i32,
                libc::PROC_PIDTASKINFO,
                0,
                &mut task as *mut _ as *mut libc::c_void,
                size,
            )
        };
        (read == size).then_some(task)
    }

    fn parent(&self) -> Option<u32> {
        (self.info.pbi_ppid != 0).then_some(self.info.pbi_ppid)
    }

    fn started_at(&self) -> u64 {
        self.info.pbi_start_tvsec
    }

    fn name(&self) -> String {
        let name = Self::c_chars(&self.info.pbi_name);
        if name.is_empty() {
            Self::c_chars(&self.info.pbi_comm)
        } else {
            name
        }
    }

    fn executable<'a>(&self, buffer: &'a mut [u8]) -> &'a str {
        let read = unsafe {
            libc::proc_pidpath(
                self.pid as i32,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
            )
        };
        if read <= 0 {
            return "";
        }
        std::str::from_utf8(&buffer[..read as usize]).unwrap_or_default()
    }

    fn cwd(&self) -> String {
        let mut paths = unsafe { std::mem::zeroed::<libc::proc_vnodepathinfo>() };
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
        let read = unsafe {
            libc::proc_pidinfo(
                self.pid as i32,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                &mut paths as *mut _ as *mut libc::c_void,
                size,
            )
        };
        if read != size {
            return String::new();
        }
        let path = paths.pvi_cdir.vip_path.as_ptr().cast::<libc::c_char>();
        let bytes =
            unsafe { std::slice::from_raw_parts(path.cast::<u8>(), libc::MAXPATHLEN as usize) };
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }

    fn c_chars<const N: usize>(value: &[libc::c_char; N]) -> String {
        let bytes = unsafe { std::slice::from_raw_parts(value.as_ptr().cast::<u8>(), N) };
        let end = bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }
}

#[cfg(not(target_os = "macos"))]
impl ProcessSampler {
    pub fn refresh(
        &mut self,
        delta: Duration,
        immediate: bool,
        rediscover: bool,
        service_roots: impl IntoIterator<Item = u32>,
    ) -> Option<ProcessSnapshot> {
        self.sample_poll.tick(delta);
        self.discovery.tick(delta, rediscover);
        if !immediate && !self.sample_poll.just_finished() {
            return None;
        }
        if self.discovery.due(self.system.processes().is_empty()) {
            self.system.refresh_processes_specifics(
                sysinfo::ProcessesToUpdate::All,
                true,
                sysinfo::ProcessRefreshKind::nothing(),
            );
            self.discovery.finish();
        }
        self.sample_poll.reset();
        let monitored = MonitoredProcesses::new(&self.system, service_roots);
        self.system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&monitored.pids),
            true,
            sysinfo::ProcessRefreshKind::nothing()
                .with_memory()
                .with_cpu()
                .with_exe(sysinfo::UpdateKind::OnlyIfNotSet)
                .with_cwd(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        let mut snapshot = monitored.snapshot(&self.system);
        snapshot.cpu_ready = self.sampled;
        self.sample_poll.set_duration(if self.sampled {
            Self::SAMPLE_INTERVAL
        } else {
            Self::CPU_WARMUP_INTERVAL
        });
        self.sampled = true;
        Some(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_discovery_requests_are_throttled() {
        let mut discovery = DiscoveryGate::default();
        discovery.finish();
        discovery.tick(Duration::ZERO, true);

        assert!(!discovery.due(false));
        discovery.last = Some(Instant::now() - DiscoveryGate::REQUEST_MIN_INTERVAL);
        assert!(discovery.due(false));
    }

    #[test]
    fn periodic_discovery_stays_requested_until_sampling() {
        let mut discovery = DiscoveryGate::default();
        discovery.tick(Duration::from_secs(300), false);
        discovery.tick(Duration::ZERO, false);

        assert!(discovery.due(false));
    }

    #[test]
    fn vmux_process_match_uses_process_or_executable_name() {
        assert!(LocalProcess::matches("vmux_desktop Helper", ""));
        assert!(LocalProcess::matches(
            "helper",
            "/Applications/Vmux.app/Contents/MacOS/vmux_service"
        ));
        assert!(!LocalProcess::matches(
            "codex",
            "/Users/test/.vmux/projects/repo/codex"
        ));
        assert!(!LocalProcess::matches("vmux-lookalike", ""));
        assert!(!LocalProcess::matches("helper", "/tmp/not-vmux"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn process_counter_compares_cpu_nanoseconds_to_elapsed_nanoseconds() {
        let now = Instant::now();
        let mut counter = ProcessCounter::new(10, now, 500_000_000);
        assert_eq!(
            counter.update(10, now + Duration::from_secs(1), 1_000_000_000),
            50.0
        );
        assert_eq!(
            counter.update(10, now + Duration::from_secs(3), 5_000_000_000),
            200.0
        );
        assert_eq!(
            counter.update(11, now + Duration::from_secs(4), 100_000_000),
            0.0
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_sampler_reads_the_current_process() {
        let pid = std::process::id();
        assert!(MacProcess::all().contains(&pid));
        assert!(MacProcess::new(pid).unwrap().task().is_some());
        let base = MachTimebase::current();
        assert!(base.0 > 0);
        assert!(base.1 > 0);
    }

    #[test]
    fn scale_mach_ticks_converts_timebase_without_overflow() {
        assert_eq!(
            MachTimebase(125, 3).ticks_to_nanos(24_000_000),
            1_000_000_000
        );
        assert_eq!(MachTimebase(1, 1).ticks_to_nanos(500_000_000), 500_000_000);
        assert_eq!(
            MachTimebase(125, 3).ticks_to_nanos(u64::MAX / 2),
            u128::from(u64::MAX / 2) * 125 / 3
        );
        assert_eq!(MachTimebase(125, 0).ticks_to_nanos(42), 42);
    }
}
