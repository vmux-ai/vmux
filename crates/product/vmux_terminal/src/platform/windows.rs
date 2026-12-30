#[cfg(target_os = "windows")]
use std::path::Path;
#[cfg(target_os = "windows")]
use std::time::{SystemTime, UNIX_EPOCH};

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
        Self(!backend.0.discovered)
    }
}

#[cfg(target_os = "windows")]
impl From<&mut WindowsProcessSamplerBackend> for SamplerDiscovered {
    fn from(backend: &mut WindowsProcessSamplerBackend) -> Self {
        let snapshot = win32::Win32ProcessSnapshot::from(());
        Self::from((
            &mut backend.0,
            snapshot.entries.as_slice(),
            |pid| String::from(win32::Win32ProcessQuery(pid)),
            |pid| proc_codec::WinProcessMetrics::try_from(win32::Win32ProcessQuery(pid)).ok(),
        ))
    }
}

#[cfg(target_os = "windows")]
impl From<SamplerSnapshotRequest<'_>> for ProcessSnapshot {
    fn from(request: SamplerSnapshotRequest<'_>) -> Self {
        let snapshot = win32::Win32ProcessSnapshot::from(());
        let now_unix_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self::from((
            &mut request.backend.0,
            snapshot.entries.as_slice(),
            request.service_roots,
            request.tree_limit,
            request.now,
            now_unix_secs,
            |pid| proc_codec::WinProcessMetrics::try_from(win32::Win32ProcessQuery(pid)).ok(),
        ))
    }
}
