use bevy_ecs::prelude::*;
use vmux_api::inspect::{
    ConnectionStatus, PluginGraphSnapshot, PostMortemSnapshot, RuntimeTargetRow, SnapshotData,
    TracePage,
};

pub const MAX_POST_MORTEM_BYTES: usize = 16 * 1024 * 1024;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MobileInspectOptIn {
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct PostMortemArchive(pub PostMortemSnapshot);

impl
    From<(
        RuntimeTargetRow,
        PluginGraphSnapshot,
        SnapshotData,
        TracePage,
    )> for PostMortemArchive
{
    fn from(
        (mut runtime, graph, snapshot, trace): (
            RuntimeTargetRow,
            PluginGraphSnapshot,
            SnapshotData,
            TracePage,
        ),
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
}

impl TryFrom<&PostMortemArchive> for Vec<u8> {
    type Error = String;

    fn try_from(archive: &PostMortemArchive) -> Result<Self, Self::Error> {
        let bytes = serde_json::to_vec(&archive.0).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_POST_MORTEM_BYTES {
            return Err("post-mortem snapshot exceeds 16 MiB limit".to_string());
        }
        Ok(bytes)
    }
}

impl TryFrom<&[u8]> for PostMortemArchive {
    type Error = String;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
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
