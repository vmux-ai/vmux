use std::time::Instant;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::FallbackProcessSamplerBackend as ProcessSamplerBackend;
#[cfg(target_os = "linux")]
pub(crate) use linux::LinuxProcessSamplerBackend as ProcessSamplerBackend;
#[cfg(target_os = "macos")]
pub(crate) use macos::MacProcessSamplerBackend as ProcessSamplerBackend;
#[cfg(target_os = "windows")]
pub(crate) use windows::WindowsProcessSamplerBackend as ProcessSamplerBackend;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod windows;

pub(crate) struct DefaultShell(pub(crate) String);

#[derive(Clone, Copy)]
pub(crate) struct SamplerNeedsDiscovery(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct SamplerDiscovered(pub(crate) ());

pub(crate) struct SamplerSnapshotRequest<'a> {
    pub(crate) backend: &'a mut ProcessSamplerBackend,
    pub(crate) service_roots: Vec<u32>,
    pub(crate) tree_limit: usize,
    pub(crate) now: Instant,
}
