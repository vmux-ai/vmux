use std::time::Instant;

use bevy::prelude::App;

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;

use crate::host::process_sampler::ProcessSnapshot;

#[cfg(not(target_os = "macos"))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;

pub(crate) type ProcessSamplerBackend = <Host as TerminalPlatform>::ProcessSamplerBackend;

pub(crate) trait TerminalPlatform {
    type ProcessSamplerBackend: Default + Send + Sync + 'static;

    fn register_terminal_page(app: &mut App);

    fn register_process_monitor_page(app: &mut App);

    fn needs_initial_discovery(backend: &Self::ProcessSamplerBackend) -> bool;

    fn discover(backend: &mut Self::ProcessSamplerBackend);

    fn snapshot(
        backend: &mut Self::ProcessSamplerBackend,
        service_roots: Vec<u32>,
        tree_limit: usize,
        now: Instant,
    ) -> ProcessSnapshot;
}
