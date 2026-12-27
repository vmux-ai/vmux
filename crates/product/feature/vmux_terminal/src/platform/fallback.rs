use std::time::Instant;

use super::TerminalPlatform;
use crate::host::cli::{ProcessTerminalEnv, TerminalEnvConfig};
use crate::host::process_sampler::ProcessSnapshot;

pub(crate) struct Host;

#[derive(Default)]
pub(crate) struct FallbackProcessSamplerBackend;

impl TerminalPlatform for Host {
    type ProcessSamplerBackend = FallbackProcessSamplerBackend;

    fn default_shell() -> String {
        TerminalEnvConfig::from(ProcessTerminalEnv)
            .shell
            .unwrap_or_else(|| "/bin/sh".to_string())
    }

    fn needs_initial_discovery(_backend: &Self::ProcessSamplerBackend) -> bool {
        false
    }

    fn discover(_backend: &mut Self::ProcessSamplerBackend) {}

    fn snapshot(
        _backend: &mut Self::ProcessSamplerBackend,
        _service_roots: Vec<u32>,
        _tree_limit: usize,
        _now: Instant,
    ) -> ProcessSnapshot {
        ProcessSnapshot::default()
    }
}
