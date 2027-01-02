use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc;

use bevy_ecs::prelude::*;
use vmux_contract::session::history::Received as HistoryReceived;
use vmux_contract::session::provider::{
    Capability as CatalogCapability, Generation as CatalogGeneration, Origin as CatalogOrigin,
    Source as CatalogSource,
};
use vmux_contract::session::{AgentFamily, AgentId, ProviderSession, ProviderSessionKey};
use vmux_ecs::channel::{AsyncChannel, ChannelSender};
use vmux_job::WorkerTask;

use super::conversation;
use super::watch_state::{ConversationWatch, SourceChange, SourceChanges};

#[derive(Component)]
pub(super) struct ActivationDirty(pub(super) bool);

impl Default for ActivationDirty {
    fn default() -> Self {
        Self(true)
    }
}

#[derive(Component)]
pub(super) struct SourceWatch;

#[derive(Component)]
pub(super) struct Runtime {
    pub(super) conversation_rx: AsyncChannel<SourceChange>,
    pub(super) pending_changes: SourceChanges,
    pub(super) watched: HashMap<PathBuf, bool>,
    pub(super) watches_dirty: bool,
    pub(super) sources: HashSet<SourceKind>,
    pub(super) watch_codex_activity: bool,
    pub(super) manager: bool,
    pub(super) conversation_watch: Option<ConversationWatch>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ScanRequested;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ScanTask {
    pub(super) task: WorkerTask<Result<Vec<ProviderSession>, String>>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ConversationLoadPending;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct FailedConversationRead;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct FailedReadRequested;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ConversationRefreshRequested(pub(super) i64);

#[derive(Component)]
pub(super) struct ConversationRevision(pub(super) i64);

#[derive(Component)]
pub(super) struct ConversationCursor(pub(super) u64);

#[derive(Component)]
pub(super) struct ConversationFile(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct ConversationSourceScope(pub(super) ProviderSessionKey);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ConversationLoadRevision(pub(super) i64);

#[derive(Component)]
pub(super) struct ConversationReadOutcome(
    pub(super) Option<Result<conversation::ReadResult, String>>,
);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ConversationReadReady {
    pub(super) revision: i64,
    pub(super) path: Option<PathBuf>,
    pub(super) watch_paths: Vec<PathBuf>,
    pub(super) cursor: u64,
    pub(super) complete: bool,
}

pub(super) struct VibeReadRequest {
    pub(super) root: PathBuf,
    pub(super) sid: String,
    pub(super) reply: mpsc::SyncSender<Result<serde_json::Value, String>>,
}

#[derive(Component, Clone)]
pub(super) struct NativeReaders(pub(super) ChannelSender<VibeReadRequest>);

#[derive(Component)]
pub(super) struct ConversationWatchPaths(pub(super) Vec<PathBuf>);

impl From<Option<u64>> for conversation::ReadResult {
    fn from(cursor: Option<u64>) -> Self {
        Self {
            path: None,
            watch_paths: Vec::new(),
            history: HistoryReceived::from((Vec::new(), cursor.is_none())),
            cursor: cursor.unwrap_or_default(),
            complete: true,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::host::external) enum SourceKind {
    Codex,
    Claude,
    Vibe,
}

#[derive(Bundle)]
pub(in crate::host::external) struct SourceBundle {
    source: CatalogSource,
    origin: CatalogOrigin,
    capability: CatalogCapability,
    generation: CatalogGeneration,
    agent_id: AgentId,
    name: Name,
    kind: SourceKind,
}

impl SourceKind {
    pub(super) const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Vibe];
}

impl From<SourceKind> for SourceBundle {
    fn from(kind: SourceKind) -> Self {
        let id = <&str>::from(kind);
        Self {
            source: CatalogSource,
            origin: CatalogOrigin::Native,
            capability: CatalogCapability::Unprobed,
            generation: CatalogGeneration(0),
            agent_id: AgentId(id.into()),
            name: Name::new({
                let family = AgentFamily::from(kind);
                Option::<&str>::from(&family).unwrap_or(id).to_string()
            }),
            kind,
        }
    }
}

impl From<SourceKind> for &'static str {
    fn from(kind: SourceKind) -> Self {
        match kind {
            SourceKind::Codex => "codex",
            SourceKind::Claude => "claude",
            SourceKind::Vibe => "mistral-vibe",
        }
    }
}

impl From<SourceKind> for AgentFamily {
    fn from(kind: SourceKind) -> Self {
        match kind {
            SourceKind::Codex => AgentFamily::from("codex"),
            SourceKind::Claude => AgentFamily::from("claude"),
            SourceKind::Vibe => AgentFamily::from("vibe"),
        }
    }
}

impl TryFrom<&AgentFamily> for SourceKind {
    type Error = ();

    fn try_from(family: &AgentFamily) -> Result<Self, Self::Error> {
        Self::ALL
            .into_iter()
            .find(|source| AgentFamily::from(*source) == *family)
            .ok_or(())
    }
}
