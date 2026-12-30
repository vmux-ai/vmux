#[cfg(target_os = "windows")]
use std::path::Path;

#[cfg(target_os = "windows")]
use super::{DefaultShell, SamplerDiscovered, SamplerNeedsDiscovery, SamplerSnapshotRequest};
#[cfg(target_os = "windows")]
use crate::host::process_sampler::ProcessSnapshot;

mod proc_codec;
mod shell;
#[cfg(target_os = "windows")]
mod win32;

#[cfg(target_os = "windows")]
#[derive(Default)]
pub(crate) struct WindowsProcessSamplerBackend(proc_codec::WinSamplerState);

#[cfg(target_os = "windows")]
impl From<()> for DefaultShell {
    fn from((): ()) -> Self {
        let env = shell::WindowsShellEnv::from(shell::ProcessWindowsShellEnv);
        Self(shell::ResolvedWindowsShell::from((&env, Path::is_file)).0)
    }
}

#[cfg(target_os = "windows")]
impl From<&WindowsProcessSamplerBackend> for SamplerNeedsDiscovery {
    fn from(backend: &WindowsProcessSamplerBackend) -> Self {
        Self(backend.0.needs_initial_discovery())
    }
}

#[cfg(target_os = "windows")]
impl From<&mut WindowsProcessSamplerBackend> for SamplerDiscovered {
    fn from(backend: &mut WindowsProcessSamplerBackend) -> Self {
        let snapshot = win32::Win32ProcessSnapshot::capture();
        backend.0.discover_with(
            snapshot.entries(),
            |pid| win32::Win32ProcessQuery(pid).read_executable(),
            |pid| win32::Win32ProcessQuery(pid).read_metrics(),
        );
        Self(())
    }
}

#[cfg(target_os = "windows")]
impl From<SamplerSnapshotRequest<'_>> for ProcessSnapshot {
    fn from(request: SamplerSnapshotRequest<'_>) -> Self {
        let snapshot = win32::Win32ProcessSnapshot::capture();
        let now_unix_secs = proc_codec::WinSamplerState::current_unix_secs();
        request.backend.0.snapshot_with(
            snapshot.entries(),
            request.service_roots,
            request.tree_limit,
            request.now,
            now_unix_secs,
            |pid| win32::Win32ProcessQuery(pid).read_metrics(),
        )
    }
}
