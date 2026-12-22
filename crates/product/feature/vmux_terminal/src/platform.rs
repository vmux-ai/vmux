use std::time::Instant;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

use crate::host::process_sampler::ProcessSnapshot;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

pub(crate) type ProcessSamplerBackend = <Host as TerminalPlatform>::ProcessSamplerBackend;

pub(crate) trait TerminalPlatform {
    type ProcessSamplerBackend: Default + Send + Sync + 'static;

    fn default_shell() -> String;

    fn needs_initial_discovery(backend: &Self::ProcessSamplerBackend) -> bool;

    fn discover(backend: &mut Self::ProcessSamplerBackend);

    fn snapshot(
        backend: &mut Self::ProcessSamplerBackend,
        service_roots: Vec<u32>,
        tree_limit: usize,
        now: Instant,
    ) -> ProcessSnapshot;
}
