use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::channel::AsyncChannel;
use vmux_ecs::session::history::Received as HistoryReceived;
use vmux_ecs::session::provider::{
    Capability as CatalogCapability, Generation as CatalogGeneration, Origin as CatalogOrigin,
    Source as CatalogSource,
};
use vmux_ecs::session::{AgentFamily, AgentId, ProviderSession, ProviderSessionKey};
use vmux_job::BlockingTask;

use super::archive;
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

#[derive(SystemParam)]
pub(super) struct NativeSources<'w, 's> {
    pub(super) entries: Query<'w, 's, (Entity, &'static SourceKind), With<CatalogSource>>,
    pub(super) commands: Commands<'w, 's>,
}

impl NativeSources<'_, '_> {
    pub(super) fn entity(&mut self, kind: SourceKind) -> Entity {
        if let Some((entity, _)) = self.entries.iter().find(|(_, found)| **found == kind) {
            return entity;
        }
        self.commands.spawn(kind.bundle()).id()
    }

    pub(super) fn queue(&mut self, kind: SourceKind) {
        let entity = self.entity(kind);
        self.commands
            .entity(entity)
            .insert((ScanRequested, CatalogCapability::Pending));
    }

    pub(super) fn archives(&mut self, kind: SourceKind) {
        let entity = self.entity(kind);
        self.commands
            .entity(entity)
            .insert(archive::RefreshRequested);
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ScanTask {
    pub(super) task: BlockingTask<Result<Vec<ProviderSession>, String>>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ConversationLoadPending;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct FailedConversationRead;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct FailedConversationReadRequested;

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

#[derive(Component, Clone, Default)]
pub(super) struct NativeReaders(pub(super) Arc<Mutex<Option<conversation::ProcessReader>>>);

#[derive(Component)]
pub(super) struct ConversationWatchPaths(pub(super) Vec<PathBuf>);

impl conversation::ReadResult {
    pub(super) fn empty(cursor: Option<u64>) -> Self {
        Self {
            path: None,
            watch_paths: Vec::new(),
            history: HistoryReceived::messages(Vec::new(), cursor.is_none()),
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

impl SourceKind {
    pub(super) const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Vibe];

    pub(super) fn bundle(
        self,
    ) -> (
        CatalogSource,
        CatalogOrigin,
        CatalogCapability,
        CatalogGeneration,
        AgentId,
        Name,
        Self,
    ) {
        let id = <&str>::from(self);
        (
            CatalogSource,
            CatalogOrigin::Native,
            CatalogCapability::Unprobed,
            CatalogGeneration(0),
            AgentId(id.into()),
            Name::new(AgentFamily::from(self).name(id)),
            self,
        )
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
            SourceKind::Codex => AgentFamily::of("codex"),
            SourceKind::Claude => AgentFamily::of("claude"),
            SourceKind::Vibe => AgentFamily::of("vibe"),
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
