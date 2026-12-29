use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use vmux_path::BoundedFile;

use super::proc_codec::{ProcCmdline, ProcStat, ProcStatus, ProcUptime};
use crate::host::process_sampler::{LocalProcess, ProcSample, ProcessSnapshot};

pub(super) struct ProcTreeSampler {
    proc_dir: ProcDir,
    ticks_per_sec: u64,
    page_size: u64,
    owner_uid: Option<u32>,
    discovered: bool,
    local: HashMap<u32, LinuxLocalProcess>,
    counters: HashMap<u32, ProcessCounter>,
}

impl ProcTreeSampler {
    pub(super) fn new(
        proc_root: PathBuf,
        ticks_per_sec: u64,
        page_size: u64,
        owner_uid: Option<u32>,
    ) -> Self {
        Self {
            proc_dir: ProcDir(proc_root),
            ticks_per_sec: ticks_per_sec.max(1),
            page_size: page_size.max(1),
            owner_uid,
            discovered: false,
            local: HashMap::new(),
            counters: HashMap::new(),
        }
    }

    pub(super) fn needs_initial_discovery(&self) -> bool {
        !self.discovered
    }

    pub(super) fn discover(&mut self) {
        self.discovered = true;
        self.local.clear();
        for pid in self.proc_dir.list_pids() {
            if let Some(entry) = LinuxLocalProcess::discover(&self.proc_dir, pid, self.owner_uid) {
                self.local.insert(pid, entry);
            }
        }
    }

    pub(super) fn snapshot(
        &mut self,
        service_roots: Vec<u32>,
        tree_limit: usize,
        now: Instant,
    ) -> ProcessSnapshot {
        let tree = ProcTree::load(&self.proc_dir);
        let pids = tree.select_pids(self.local.keys().copied(), service_roots, tree_limit);
        let system_uptime = self.proc_dir.read_uptime_secs();
        let mut samples = HashMap::new();
        let (mut local, mut stale) = (Vec::new(), Vec::new());
        for pid in &pids {
            let Some(stat) = tree.stats.get(pid) else {
                continue;
            };
            let status = self.proc_dir.read_status(*pid);
            let cpu = self.record_cpu(*pid, stat, now);
            let parent = status
                .as_ref()
                .and_then(|s| s.ppid)
                .filter(|&ppid| ppid != 0)
                .or((stat.ppid != 0).then_some(stat.ppid));
            let mem = status
                .as_ref()
                .and_then(|s| s.vm_rss_bytes)
                .unwrap_or_else(|| stat.rss_pages.saturating_mul(self.page_size));
            samples.insert(*pid, ProcSample { parent, cpu, mem });
            if let Some(details) = self.local.get(pid) {
                if details.starttime == stat.starttime {
                    local.push((*pid, details.snapshot(system_uptime, self.ticks_per_sec)));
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

    fn record_cpu(&mut self, pid: u32, stat: &ProcStat, now: Instant) -> f32 {
        let cpu_nanos = ProcessCounter::ticks_to_nanos(
            stat.utime.saturating_add(stat.stime),
            self.ticks_per_sec,
        );
        let (next_counter, cpu) = match self.counters.get(&pid).copied() {
            Some(counter) => counter.sample(stat.starttime, now, cpu_nanos),
            None => (ProcessCounter::new(stat.starttime, now, cpu_nanos), 0.0),
        };
        self.counters.insert(pid, next_counter);
        cpu
    }
}

struct ProcTree {
    stats: HashMap<u32, ProcStat>,
}

impl ProcTree {
    fn load(proc_dir: &ProcDir) -> Self {
        Self {
            stats: proc_dir.read_all_stats(),
        }
    }

    fn select_pids(
        &self,
        local_roots: impl IntoIterator<Item = u32>,
        service_roots: Vec<u32>,
        tree_limit: usize,
    ) -> HashSet<u32> {
        let mut children = HashMap::<u32, Vec<u32>>::new();
        for (&pid, stat) in &self.stats {
            if stat.ppid != 0 {
                children.entry(stat.ppid).or_default().push(pid);
            }
        }
        let mut pids = local_roots.into_iter().collect::<HashSet<_>>();
        pids.extend(service_roots);
        let mut pending = pids.iter().copied().collect::<Vec<_>>();
        while let Some(pid) = pending.pop() {
            let Some(descendants) = children.get(&pid) else {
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

struct ProcDir(PathBuf);

impl ProcDir {
    const MAX_STAT_BYTES: u64 = 16 * 1024;
    const MAX_STATUS_BYTES: u64 = 64 * 1024;
    const MAX_CMDLINE_BYTES: u64 = 256 * 1024;
    const MAX_UPTIME_BYTES: u64 = 1024;

    fn list_pids(&self) -> Vec<u32> {
        let Ok(entries) = fs::read_dir(&self.0) else {
            return Vec::new();
        };
        let mut pids = Vec::new();
        for entry in entries.flatten() {
            if let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
                .filter(|&pid| pid > 0)
            {
                pids.push(pid);
            }
        }
        pids
    }

    fn read_all_stats(&self) -> HashMap<u32, ProcStat> {
        let mut stats = HashMap::new();
        for pid in self.list_pids() {
            if let Some(stat) = self.read_stat(pid) {
                stats.insert(pid, stat);
            }
        }
        stats
    }

    fn read_stat(&self, pid: u32) -> Option<ProcStat> {
        let path = self.0.join(pid.to_string()).join("stat");
        let bytes = BoundedFile::read_regular(&path, Self::MAX_STAT_BYTES).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let stat = ProcStat::try_from(text.as_ref()).ok()?;
        (stat.pid == pid).then_some(stat)
    }

    fn read_status(&self, pid: u32) -> Option<ProcStatus> {
        let path = self.0.join(pid.to_string()).join("status");
        let bytes = BoundedFile::read_regular(&path, Self::MAX_STATUS_BYTES).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        ProcStatus::try_from(text.as_ref()).ok()
    }

    fn read_cmdline(&self, pid: u32) -> Option<ProcCmdline> {
        let path = self.0.join(pid.to_string()).join("cmdline");
        let bytes = BoundedFile::read_regular(&path, Self::MAX_CMDLINE_BYTES).ok()?;
        ProcCmdline::try_from(bytes.as_slice()).ok()
    }

    fn read_exe(&self, pid: u32) -> String {
        let path = self.0.join(pid.to_string()).join("exe");
        let Ok(target) = fs::read_link(path) else {
            return String::new();
        };
        let value = target.to_string_lossy();
        value
            .strip_suffix(" (deleted)")
            .unwrap_or(value.as_ref())
            .to_string()
    }

    fn read_cwd(&self, pid: u32) -> String {
        let path = self.0.join(pid.to_string()).join("cwd");
        fs::read_link(path)
            .map(|target| target.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn read_uptime_secs(&self) -> u64 {
        let path = self.0.join("uptime");
        BoundedFile::read_regular_to_string(&path, Self::MAX_UPTIME_BYTES)
            .ok()
            .and_then(|text| ProcUptime::try_from(text.as_str()).ok())
            .map_or(0, |uptime| uptime.seconds)
    }
}

struct LinuxLocalProcess {
    starttime: u64,
    shell: String,
    cwd: String,
}

impl LinuxLocalProcess {
    fn discover(proc_dir: &ProcDir, pid: u32, owner_uid: Option<u32>) -> Option<Self> {
        let stat = proc_dir.read_stat(pid)?;
        if stat.state == 'Z' {
            return None;
        }
        let exe = proc_dir.read_exe(pid);
        let cmdline = proc_dir.read_cmdline(pid);
        let argv0 = cmdline
            .as_ref()
            .and_then(|cmd| cmd.args.first())
            .map(String::as_str)
            .unwrap_or("");
        let executable = if exe.is_empty() { argv0 } else { exe.as_str() };
        if !LocalProcess::matches(&stat.comm, executable)
            && !LocalProcess::matches(&stat.comm, argv0)
        {
            return None;
        }
        if let Some(expected_uid) = owner_uid
            && let Some(status) = proc_dir.read_status(pid)
            && status.uid.is_some_and(|uid| uid != expected_uid)
        {
            return None;
        }
        Some(Self {
            starttime: stat.starttime,
            shell: if executable.is_empty() {
                stat.comm
            } else {
                executable.to_string()
            },
            cwd: proc_dir.read_cwd(pid),
        })
    }

    fn snapshot(&self, system_uptime_secs: u64, ticks_per_sec: u64) -> LocalProcess {
        let started_secs = self.starttime / ticks_per_sec.max(1);
        LocalProcess {
            shell: self.shell.clone(),
            cwd: self.cwd.clone(),
            uptime_secs: system_uptime_secs.saturating_sub(started_secs),
        }
    }
}

#[derive(Clone, Copy)]
struct ProcessCounter {
    starttime: u64,
    sampled_at: Instant,
    cpu_nanos: u128,
}

impl ProcessCounter {
    fn new(starttime: u64, sampled_at: Instant, cpu_nanos: u128) -> Self {
        Self {
            starttime,
            sampled_at,
            cpu_nanos,
        }
    }

    fn ticks_to_nanos(ticks: u64, ticks_per_sec: u64) -> u128 {
        u128::from(ticks).saturating_mul(1_000_000_000) / u128::from(ticks_per_sec.max(1))
    }

    fn sample(self, starttime: u64, sampled_at: Instant, cpu_nanos: u128) -> (Self, f32) {
        if self.starttime != starttime {
            return (Self::new(starttime, sampled_at, cpu_nanos), 0.0);
        }
        let elapsed = sampled_at.saturating_duration_since(self.sampled_at);
        let used = cpu_nanos.saturating_sub(self.cpu_nanos);
        let next = Self::new(starttime, sampled_at, cpu_nanos);
        if elapsed.is_zero() {
            return (next, 0.0);
        }
        (next, used as f32 * 100.0 / elapsed.as_nanos() as f32)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use std::path::Path;
    use std::time::Duration;

    use super::*;

    struct FakeProcEntry<'a> {
        pid: u32,
        comm: &'a str,
        state: char,
        ppid: u32,
        utime: u64,
        stime: u64,
        starttime: u64,
        rss_pages: u64,
        cmdline: Option<&'a str>,
        status: Option<&'a str>,
        cwd_target: Option<&'a Path>,
        exe_target: Option<&'a Path>,
    }

    fn write_proc_entry(root: &Path, entry: &FakeProcEntry<'_>) {
        let dir = root.join(entry.pid.to_string());
        fs::create_dir_all(&dir).unwrap();
        let stat = format!(
            "{} ({}) {} {} 1 1 0 -1 0 0 0 0 0 {} {} 0 0 20 0 1 0 {} 0 {}",
            entry.pid,
            entry.comm,
            entry.state,
            entry.ppid,
            entry.utime,
            entry.stime,
            entry.starttime,
            entry.rss_pages
        );
        fs::write(dir.join("stat"), stat).unwrap();
        if let Some(cmdline) = entry.cmdline {
            fs::write(dir.join("cmdline"), cmdline).unwrap();
        }
        if let Some(status) = entry.status {
            fs::write(dir.join("status"), status).unwrap();
        }
        #[cfg(unix)]
        {
            if let Some(cwd) = entry.cwd_target {
                let link = dir.join("cwd");
                let _ = fs::remove_file(&link);
                symlink(cwd, link).unwrap();
            }
            if let Some(exe) = entry.exe_target {
                let link = dir.join("exe");
                let _ = fs::remove_file(&link);
                symlink(exe, link).unwrap();
            }
        }
    }

    #[test]
    fn tempdir_proc_tree_discovers_local_processes_and_samples_cpu_mem_children_and_cwd() {
        let proc_root = vmux_test::TestTempDir::new("vmux-proc-root").unwrap();
        let work_dir = vmux_test::TestTempDir::new("vmux-proc-work").unwrap();
        fs::write(proc_root.path().join("uptime"), "1000.50 4000.00\n").unwrap();
        fs::create_dir_all(proc_root.path().join("non_numeric")).unwrap();

        write_proc_entry(
            proc_root.path(),
            &FakeProcEntry {
                pid: 100,
                comm: "vmux_desktop",
                state: 'S',
                ppid: 1,
                utime: 50,
                stime: 25,
                starttime: 20_000,
                rss_pages: 100,
                cmdline: Some("/usr/local/bin/vmux_desktop\0--profile\0dev\0"),
                status: Some("PPid:\t1\nUid:\t1000\t1000\t1000\t1000\nVmRSS:\t2048 kB\n"),
                cwd_target: Some(work_dir.path()),
                exe_target: Some(Path::new("/usr/local/bin/vmux_desktop (deleted)")),
            },
        );
        write_proc_entry(
            proc_root.path(),
            &FakeProcEntry {
                pid: 200,
                comm: "Web Content",
                state: 'R',
                ppid: 100,
                utime: 10,
                stime: 10,
                starttime: 25_000,
                rss_pages: 50,
                cmdline: Some("/usr/bin/child\0"),
                status: None,
                cwd_target: None,
                exe_target: None,
            },
        );
        write_proc_entry(
            proc_root.path(),
            &FakeProcEntry {
                pid: 300,
                comm: "vmux_desktop",
                state: 'S',
                ppid: 1,
                utime: 1,
                stime: 1,
                starttime: 20_000,
                rss_pages: 10,
                cmdline: Some("/usr/local/bin/vmux_desktop\0"),
                status: Some("PPid:\t1\nUid:\t2000\t2000\t2000\t2000\nVmRSS:\t512 kB\n"),
                cwd_target: None,
                exe_target: None,
            },
        );
        write_proc_entry(
            proc_root.path(),
            &FakeProcEntry {
                pid: 400,
                comm: "vmux_service",
                state: 'Z',
                ppid: 1,
                utime: 0,
                stime: 0,
                starttime: 10_000,
                rss_pages: 0,
                cmdline: None,
                status: Some("PPid:\t1\nUid:\t1000\n"),
                cwd_target: None,
                exe_target: None,
            },
        );
        write_proc_entry(
            proc_root.path(),
            &FakeProcEntry {
                pid: 500,
                comm: "bash",
                state: 'S',
                ppid: 1,
                utime: 5,
                stime: 5,
                starttime: 30_000,
                rss_pages: 25,
                cmdline: Some("/bin/bash\0"),
                status: Some("PPid:\t1\nUid:\t1000\nVmRSS:\t1024 kB\n"),
                cwd_target: None,
                exe_target: None,
            },
        );

        let mut sampler =
            ProcTreeSampler::new(proc_root.path().to_path_buf(), 100, 4096, Some(1000));
        assert!(sampler.needs_initial_discovery());
        sampler.discover();
        assert!(!sampler.needs_initial_discovery());

        let t0 = Instant::now();
        let first = sampler.snapshot(vec![500], 64, t0);
        assert_eq!(first.local.len(), 1);
        assert_eq!(first.local[0].0, 100);
        assert_eq!(first.local[0].1.shell, "/usr/local/bin/vmux_desktop");
        assert_eq!(first.local[0].1.uptime_secs, 800);
        #[cfg(unix)]
        assert_eq!(first.local[0].1.cwd, work_dir.path().to_string_lossy());
        assert_eq!(first.samples.get(&100).unwrap().mem, 2048 * 1024);
        assert_eq!(first.samples.get(&100).unwrap().parent, Some(1));
        assert_eq!(first.samples.get(&200).unwrap().mem, 50 * 4096);
        assert_eq!(first.samples.get(&200).unwrap().parent, Some(100));
        assert_eq!(first.samples.get(&500).unwrap().mem, 1024 * 1024);
        assert!(!first.samples.contains_key(&300));
        assert!(!first.samples.contains_key(&400));

        write_proc_entry(
            proc_root.path(),
            &FakeProcEntry {
                pid: 100,
                comm: "vmux_desktop",
                state: 'S',
                ppid: 1,
                utime: 100,
                stime: 25,
                starttime: 20_000,
                rss_pages: 100,
                cmdline: Some("/usr/local/bin/vmux_desktop\0"),
                status: Some("PPid:\t1\nUid:\t1000\nVmRSS:\t2048 kB\n"),
                cwd_target: None,
                exe_target: None,
            },
        );
        write_proc_entry(
            proc_root.path(),
            &FakeProcEntry {
                pid: 200,
                comm: "reused",
                state: 'S',
                ppid: 100,
                utime: 999,
                stime: 999,
                starttime: 99_999,
                rss_pages: 50,
                cmdline: None,
                status: None,
                cwd_target: None,
                exe_target: None,
            },
        );

        let second = sampler.snapshot(vec![500], 64, t0 + Duration::from_secs(1));
        assert!((second.samples.get(&100).unwrap().cpu - 50.0).abs() < 0.01);
        assert_eq!(second.samples.get(&200).unwrap().cpu, 0.0);
    }

    #[test]
    fn tree_limit_caps_descendant_expansion_and_oversized_stat_is_ignored() {
        let proc_root = vmux_test::TestTempDir::new("vmux-proc-limit").unwrap();
        write_proc_entry(
            proc_root.path(),
            &FakeProcEntry {
                pid: 10,
                comm: "vmux",
                state: 'S',
                ppid: 1,
                utime: 0,
                stime: 0,
                starttime: 100,
                rss_pages: 10,
                cmdline: Some("/usr/bin/vmux\0"),
                status: None,
                cwd_target: None,
                exe_target: None,
            },
        );
        for child in 11..=15 {
            write_proc_entry(
                proc_root.path(),
                &FakeProcEntry {
                    pid: child,
                    comm: "worker",
                    state: 'S',
                    ppid: 10,
                    utime: 0,
                    stime: 0,
                    starttime: 200,
                    rss_pages: 5,
                    cmdline: None,
                    status: None,
                    cwd_target: None,
                    exe_target: None,
                },
            );
        }
        let oversized_dir = proc_root.path().join("99");
        fs::create_dir_all(&oversized_dir).unwrap();
        fs::write(oversized_dir.join("stat"), vec![b'a'; 20_000]).unwrap();

        let mut sampler = ProcTreeSampler::new(proc_root.path().to_path_buf(), 100, 4096, None);
        sampler.discover();
        let snap = sampler.snapshot(Vec::new(), 3, Instant::now());
        assert_eq!(snap.samples.len(), 3);
        assert!(!snap.samples.contains_key(&99));
    }
}
