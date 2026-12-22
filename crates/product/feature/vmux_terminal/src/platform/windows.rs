#[cfg(target_os = "windows")]
use std::time::Instant;

#[cfg(target_os = "windows")]
use super::TerminalPlatform;
#[cfg(target_os = "windows")]
use crate::host::process_sampler::ProcessSnapshot;

mod proc_codec;
mod shell;
#[cfg(target_os = "windows")]
mod win32;

#[cfg(target_os = "windows")]
pub(crate) struct Host;

#[cfg(target_os = "windows")]
#[derive(Default)]
pub(crate) struct WindowsProcessSamplerBackend(proc_codec::WinSamplerState);

#[cfg(target_os = "windows")]
impl TerminalPlatform for Host {
    type ProcessSamplerBackend = WindowsProcessSamplerBackend;

    fn default_shell() -> String {
        shell::WindowsShellEnv::from_process_env().resolve_default()
    }

    fn needs_initial_discovery(backend: &Self::ProcessSamplerBackend) -> bool {
        backend.0.needs_initial_discovery()
    }

    fn discover(backend: &mut Self::ProcessSamplerBackend) {
        let snapshot = win32::Win32ProcessSnapshot::capture();
        backend.0.discover_with(
            snapshot.entries(),
            |pid| win32::Win32ProcessQuery(pid).read_executable(),
            |pid| win32::Win32ProcessQuery(pid).read_metrics(),
        );
    }

    fn snapshot(
        backend: &mut Self::ProcessSamplerBackend,
        service_roots: Vec<u32>,
        tree_limit: usize,
        now: Instant,
    ) -> ProcessSnapshot {
        let snapshot = win32::Win32ProcessSnapshot::capture();
        let now_unix_secs = proc_codec::WinSamplerState::current_unix_secs();
        backend.0.snapshot_with(
            snapshot.entries(),
            service_roots,
            tree_limit,
            now,
            now_unix_secs,
            |pid| win32::Win32ProcessQuery(pid).read_metrics(),
        )
    }
}
