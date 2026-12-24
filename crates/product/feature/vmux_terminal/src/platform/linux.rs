#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::time::Instant;

#[cfg(target_os = "linux")]
use super::TerminalPlatform;
#[cfg(target_os = "linux")]
use crate::host::process_sampler::ProcessSnapshot;

mod proc_codec;
mod proc_fs;

#[cfg(target_os = "linux")]
pub(crate) struct Host;

#[cfg(target_os = "linux")]
pub(crate) struct LinuxProcessSamplerBackend(proc_fs::ProcTreeSampler);

#[cfg(target_os = "linux")]
impl Default for LinuxProcessSamplerBackend {
    fn default() -> Self {
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        let ticks_per_sec = u64::try_from(ticks).ok().filter(|&v| v > 0).unwrap_or(100);
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let page_size = u64::try_from(page).ok().filter(|&v| v > 0).unwrap_or(4096);
        let uid = unsafe { libc::geteuid() };
        Self(proc_fs::ProcTreeSampler::new(
            PathBuf::from("/proc"),
            ticks_per_sec,
            page_size,
            Some(uid),
        ))
    }
}

#[cfg(target_os = "linux")]
impl TerminalPlatform for Host {
    type ProcessSamplerBackend = LinuxProcessSamplerBackend;

    fn default_shell() -> String {
        crate::host::cli::TerminalEnvConfig::from(crate::host::cli::ProcessTerminalEnv)
            .shell
            .unwrap_or_else(|| "/bin/sh".to_string())
    }

    fn needs_initial_discovery(backend: &Self::ProcessSamplerBackend) -> bool {
        backend.0.needs_initial_discovery()
    }

    fn discover(backend: &mut Self::ProcessSamplerBackend) {
        backend.0.discover();
    }

    fn snapshot(
        backend: &mut Self::ProcessSamplerBackend,
        service_roots: Vec<u32>,
        tree_limit: usize,
        now: Instant,
    ) -> ProcessSnapshot {
        backend.0.snapshot(service_roots, tree_limit, now)
    }
}
