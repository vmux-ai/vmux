#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
use super::{DefaultShell, SamplerDiscovered, SamplerNeedsDiscovery, SamplerSnapshotRequest};
#[cfg(target_os = "linux")]
use crate::host::cli::{ProcessTerminalEnv, TerminalEnvConfig};
#[cfg(target_os = "linux")]
use crate::host::process_sampler::ProcessSnapshot;

mod proc_codec;
mod proc_fs;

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
        Self(proc_fs::ProcTreeSampler::from((
            PathBuf::from("/proc"),
            ticks_per_sec,
            page_size,
            Some(uid),
        )))
    }
}

#[cfg(target_os = "linux")]
impl From<()> for DefaultShell {
    fn from((): ()) -> Self {
        Self(
            TerminalEnvConfig::from(ProcessTerminalEnv)
                .shell
                .unwrap_or_else(|| "/bin/sh".to_string()),
        )
    }
}

#[cfg(target_os = "linux")]
impl From<&LinuxProcessSamplerBackend> for SamplerNeedsDiscovery {
    fn from(backend: &LinuxProcessSamplerBackend) -> Self {
        Self(!backend.0.discovered)
    }
}

#[cfg(target_os = "linux")]
impl From<&mut LinuxProcessSamplerBackend> for SamplerDiscovered {
    fn from(backend: &mut LinuxProcessSamplerBackend) -> Self {
        Self::from(&mut backend.0)
    }
}

#[cfg(target_os = "linux")]
impl From<SamplerSnapshotRequest<'_>> for ProcessSnapshot {
    fn from(request: SamplerSnapshotRequest<'_>) -> Self {
        Self::from((
            &mut request.backend.0,
            request.service_roots,
            request.tree_limit,
            request.now,
        ))
    }
}
