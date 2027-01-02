use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use vmux_path::BoundedRegular;

use super::proc_codec::{ProcCmdline, ProcStat, ProcStatus, ProcUptime};
use crate::host::process_sampler::{LocalProcess, ProcSample, ProcessSnapshot};
use crate::platform::SamplerDiscovered;

pub(super) struct ProcTreeSampler {
    proc_dir: ProcDir,
    ticks_per_sec: u64,
    page_size: u64,
    owner_uid: Option<u32>,
    pub(super) discovered: bool,
    local: HashMap<u32, LinuxLocalProcess>,
    counters: HashMap<u32, ProcessCounter>,
}

impl From<(PathBuf, u64, u64, Option<u32>)> for ProcTreeSampler {
    fn from(
        (proc_root, ticks_per_sec, page_size, owner_uid): (PathBuf, u64, u64, Option<u32>),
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
}

impl From<&mut ProcTreeSampler> for SamplerDiscovered {
    fn from(sampler: &mut ProcTreeSampler) -> Self {
        sampler.discovered = true;
        sampler.local.clear();
        for pid in Vec::<u32>::from(&sampler.proc_dir) {
            if let Ok(entry) =
                LinuxLocalProcess::try_from((&sampler.proc_dir, pid, sampler.owner_uid))
            {
                sampler.local.insert(pid, entry);
            }
        }
        Self(())
    }
}

impl From<(&mut ProcTreeSampler, Vec<u32>, usize, Instant)> for ProcessSnapshot {
    fn from(
        (sampler, service_roots, tree_limit, now): (&mut ProcTreeSampler, Vec<u32>, usize, Instant),
    ) -> Self {
        let tree = ProcTree::from(&sampler.proc_dir);
        let mut children = HashMap::<u32, Vec<u32>>::new();
        for (&pid, stat) in &tree.stats {
            if stat.ppid != 0 {
                children.entry(stat.ppid).or_default().push(pid);
            }
        }
        let mut pids = sampler.local.keys().copied().collect::<HashSet<_>>();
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
        let system_uptime = ProcUptime::from(&sampler.proc_dir).seconds;
        let mut samples = HashMap::new();
        let (mut local, mut stale) = (Vec::new(), Vec::new());
        for pid in &pids {
            let Some(stat) = tree.stats.get(pid) else {
                continue;
            };
            let status = ProcStatus::try_from((&sampler.proc_dir, *pid)).ok();
            let cpu_nanos = u128::from(stat.utime.saturating_add(stat.stime))
                .saturating_mul(1_000_000_000)
                / u128::from(sampler.ticks_per_sec.max(1));
            let next_counter = ProcessCounter {
                starttime: stat.starttime,
                sampled_at: now,
                cpu_nanos,
            };
            let cpu = match sampler.counters.get(pid).copied() {
                Some(counter) if counter.starttime == stat.starttime => {
                    let elapsed = now.saturating_duration_since(counter.sampled_at);
                    if elapsed.is_zero() {
                        0.0
                    } else {
                        cpu_nanos.saturating_sub(counter.cpu_nanos) as f32 * 100.0
                            / elapsed.as_nanos() as f32
                    }
                }
                _ => 0.0,
            };
            sampler.counters.insert(*pid, next_counter);
            let parent = status
                .as_ref()
                .and_then(|s| s.ppid)
                .filter(|&ppid| ppid != 0)
                .or((stat.ppid != 0).then_some(stat.ppid));
            let mem = status
                .as_ref()
                .and_then(|s| s.vm_rss_bytes)
                .unwrap_or_else(|| stat.rss_pages.saturating_mul(sampler.page_size));
            samples.insert(*pid, ProcSample { parent, cpu, mem });
            if let Some(details) = sampler.local.get(pid) {
                if details.starttime == stat.starttime {
                    local.push((
                        *pid,
                        LocalProcess::from((details, system_uptime, sampler.ticks_per_sec)),
                    ));
                } else {
                    stale.push(*pid);
                }
            }
        }
        for pid in stale {
            sampler.local.remove(&pid);
        }
        sampler.counters.retain(|pid, _| pids.contains(pid));
        Self {
            samples,
            local,
            cpu_ready: false,
        }
    }
}

struct ProcTree {
    stats: HashMap<u32, ProcStat>,
}

impl From<&ProcDir> for ProcTree {
    fn from(proc_dir: &ProcDir) -> Self {
        let mut stats = HashMap::new();
        for pid in Vec::<u32>::from(proc_dir) {
            if let Ok(stat) = ProcStat::try_from((proc_dir, pid)) {
                stats.insert(pid, stat);
            }
        }
        Self { stats }
    }
}

struct ProcDir(PathBuf);

impl ProcDir {
    const MAX_STAT_BYTES: u64 = 16 * 1024;
    const MAX_STATUS_BYTES: u64 = 64 * 1024;
    const MAX_CMDLINE_BYTES: u64 = 256 * 1024;
    const MAX_UPTIME_BYTES: u64 = 1024;
}

impl From<&ProcDir> for Vec<u32> {
    fn from(proc_dir: &ProcDir) -> Self {
        let Ok(entries) = fs::read_dir(&proc_dir.0) else {
            return Self::new();
        };
        let mut pids = Self::new();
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
}

impl TryFrom<(&ProcDir, u32)> for ProcStat {
    type Error = ();

    fn try_from((proc_dir, pid): (&ProcDir, u32)) -> Result<Self, Self::Error> {
        let path = proc_dir.0.join(pid.to_string()).join("stat");
        let bytes = Vec::<u8>::try_from(BoundedRegular(path.as_ref(), ProcDir::MAX_STAT_BYTES))
            .map_err(|_| ())?;
        let text = String::from_utf8_lossy(&bytes);
        let stat = Self::try_from(text.as_ref()).map_err(|_| ())?;
        (stat.pid == pid).then_some(stat).ok_or(())
    }
}

impl TryFrom<(&ProcDir, u32)> for ProcStatus {
    type Error = ();

    fn try_from((proc_dir, pid): (&ProcDir, u32)) -> Result<Self, Self::Error> {
        let path = proc_dir.0.join(pid.to_string()).join("status");
        let bytes = Vec::<u8>::try_from(BoundedRegular(path.as_ref(), ProcDir::MAX_STATUS_BYTES))
            .map_err(|_| ())?;
        let text = String::from_utf8_lossy(&bytes);
        Self::try_from(text.as_ref()).map_err(|_| ())
    }
}

impl TryFrom<(&ProcDir, u32)> for ProcCmdline {
    type Error = ();

    fn try_from((proc_dir, pid): (&ProcDir, u32)) -> Result<Self, Self::Error> {
        let path = proc_dir.0.join(pid.to_string()).join("cmdline");
        let bytes = Vec::<u8>::try_from(BoundedRegular(path.as_ref(), ProcDir::MAX_CMDLINE_BYTES))
            .map_err(|_| ())?;
        Self::try_from(bytes.as_slice()).map_err(|_| ())
    }
}

impl From<&ProcDir> for ProcUptime {
    fn from(proc_dir: &ProcDir) -> Self {
        let path = proc_dir.0.join("uptime");
        String::try_from(BoundedRegular(path.as_ref(), ProcDir::MAX_UPTIME_BYTES))
            .ok()
            .and_then(|text| Self::try_from(text.as_str()).ok())
            .unwrap_or(Self { seconds: 0 })
    }
}

struct LinuxLocalProcess {
    starttime: u64,
    shell: String,
    cwd: String,
}

impl TryFrom<(&ProcDir, u32, Option<u32>)> for LinuxLocalProcess {
    type Error = ();

    fn try_from((proc_dir, pid, owner_uid): (&ProcDir, u32, Option<u32>)) -> Result<Self, ()> {
        let stat = ProcStat::try_from((proc_dir, pid))?;
        if stat.state == 'Z' {
            return Err(());
        }
        let exe = match fs::read_link(proc_dir.0.join(pid.to_string()).join("exe")) {
            Ok(target) => {
                let value = target.to_string_lossy();
                value
                    .strip_suffix(" (deleted)")
                    .unwrap_or(value.as_ref())
                    .to_string()
            }
            Err(_) => String::new(),
        };
        let cmdline = ProcCmdline::try_from((proc_dir, pid)).ok();
        let argv0 = cmdline
            .as_ref()
            .and_then(|cmd| cmd.args.first())
            .map(String::as_str)
            .unwrap_or("");
        let executable = if exe.is_empty() { argv0 } else { exe.as_str() };
        if LocalProcess::try_from((stat.comm.as_str(), executable)).is_err()
            && LocalProcess::try_from((stat.comm.as_str(), argv0)).is_err()
        {
            return Err(());
        }
        if let Some(expected_uid) = owner_uid
            && let Ok(status) = ProcStatus::try_from((proc_dir, pid))
            && status.uid.is_some_and(|uid| uid != expected_uid)
        {
            return Err(());
        }
        let cwd = fs::read_link(proc_dir.0.join(pid.to_string()).join("cwd"))
            .map(|target| target.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Self {
            starttime: stat.starttime,
            shell: if executable.is_empty() {
                stat.comm
            } else {
                executable.to_string()
            },
            cwd,
        })
    }
}

impl From<(&LinuxLocalProcess, u64, u64)> for LocalProcess {
    fn from((process, system_uptime_secs, ticks_per_sec): (&LinuxLocalProcess, u64, u64)) -> Self {
        let started_secs = process.starttime / ticks_per_sec.max(1);
        Self {
            shell: process.shell.clone(),
            cwd: process.cwd.clone(),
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
        let proc_root = vmux_test::TempDir::new("vmux-proc-root").unwrap();
        let work_dir = vmux_test::TempDir::new("vmux-proc-work").unwrap();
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
            ProcTreeSampler::from((proc_root.path().to_path_buf(), 100, 4096, Some(1000)));
        assert!(!sampler.discovered);
        let _ = SamplerDiscovered::from(&mut sampler);
        assert!(sampler.discovered);

        let t0 = Instant::now();
        let first = ProcessSnapshot::from((&mut sampler, vec![500], 64, t0));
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

        let second =
            ProcessSnapshot::from((&mut sampler, vec![500], 64, t0 + Duration::from_secs(1)));
        assert!((second.samples.get(&100).unwrap().cpu - 50.0).abs() < 0.01);
        assert_eq!(second.samples.get(&200).unwrap().cpu, 0.0);
    }

    #[test]
    fn tree_limit_caps_descendant_expansion_and_oversized_stat_is_ignored() {
        let proc_root = vmux_test::TempDir::new("vmux-proc-limit").unwrap();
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

        let mut sampler = ProcTreeSampler::from((proc_root.path().to_path_buf(), 100, 4096, None));
        let _ = SamplerDiscovered::from(&mut sampler);
        let snap = ProcessSnapshot::from((&mut sampler, Vec::new(), 3, Instant::now()));
        assert_eq!(snap.samples.len(), 3);
        assert!(!snap.samples.contains_key(&99));
    }
}
