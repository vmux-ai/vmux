use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    ConnectionStatus, PluginGraphSnapshot, PostMortemSnapshot, RuntimeTargetRow, SnapshotData,
    TracePage,
};

pub const MAX_POST_MORTEM_BYTES: usize = 16 * 1024 * 1024;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MobileInspectOptIn {
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct PostMortemArchive(pub PostMortemSnapshot);

impl PostMortemArchive {
    pub fn from_parts(
        mut runtime: RuntimeTargetRow,
        graph: PluginGraphSnapshot,
        snapshot: SnapshotData,
        trace: TracePage,
    ) -> Self {
        runtime.status = ConnectionStatus::OfflineSnapshot;
        runtime.read_only = true;
        Self(PostMortemSnapshot {
            runtime,
            graph,
            snapshot,
            trace,
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(&self.0).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_POST_MORTEM_BYTES {
            return Err("post-mortem snapshot exceeds 16 MiB limit".to_string());
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_POST_MORTEM_BYTES {
            return Err("post-mortem snapshot exceeds 16 MiB limit".to_string());
        }
        let mut parsed: PostMortemSnapshot =
            serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        parsed.runtime.status = ConnectionStatus::OfflineSnapshot;
        parsed.runtime.read_only = true;
        Ok(Self(parsed))
    }
}
