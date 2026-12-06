use bevy_ecs::prelude::*;
use vmux_api::inspect::{ConnectionStatus, PostMortemSnapshot, TraceQuery};

use crate::graph::read_graph;
use crate::redaction::RedactionRegistry;
use crate::snapshot::capture_data;
use crate::trace::query_trace_ring;
use crate::{RuntimeIdentity, TraceRing, TraceSession};

pub const MAX_POST_MORTEM_BYTES: usize = 16 * 1024 * 1024;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MobileInspectOptIn {
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct PostMortemArchive(pub PostMortemSnapshot);

impl PostMortemArchive {
    pub fn capture(world: &mut World) -> Self {
        let mut runtime = {
            let mut query = world.query::<&RuntimeIdentity>();
            query
                .iter(world)
                .next()
                .map(RuntimeIdentity::row)
                .unwrap_or_else(|| RuntimeIdentity::local_cli().row())
        };
        runtime.status = ConnectionStatus::OfflineSnapshot;
        let runtimes = vec![runtime.clone()];
        let graph = read_graph(world, &runtimes);
        let redaction = world
            .get_resource::<RedactionRegistry>()
            .cloned()
            .unwrap_or_default();
        let snapshot = capture_data(world, format!("postmortem-{}", runtime.id), &redaction);
        let trace = match (
            world.get_resource::<TraceRing>(),
            world.get_resource::<TraceSession>(),
        ) {
            (Some(ring), Some(session)) => query_trace_ring(ring, session, &TraceQuery::default()),
            _ => Default::default(),
        };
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
