use super::{DefaultShell, SamplerDiscovered, SamplerNeedsDiscovery, SamplerSnapshotRequest};
use crate::host::cli::{ProcessTerminalEnv, TerminalEnvConfig};
use crate::host::process_sampler::ProcessSnapshot;

#[derive(Default)]
pub(crate) struct FallbackProcessSamplerBackend;

impl From<()> for DefaultShell {
    fn from((): ()) -> Self {
        Self(
            TerminalEnvConfig::from(ProcessTerminalEnv)
                .shell
                .unwrap_or_else(|| "/bin/sh".to_string()),
        )
    }
}

impl From<&FallbackProcessSamplerBackend> for SamplerNeedsDiscovery {
    fn from(_backend: &FallbackProcessSamplerBackend) -> Self {
        Self(false)
    }
}

impl From<&mut FallbackProcessSamplerBackend> for SamplerDiscovered {
    fn from(_backend: &mut FallbackProcessSamplerBackend) -> Self {
        Self(())
    }
}

impl From<SamplerSnapshotRequest<'_>> for ProcessSnapshot {
    fn from(_request: SamplerSnapshotRequest<'_>) -> Self {
        Self::default()
    }
}
