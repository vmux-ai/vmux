use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_job::BlockingTask;
use vmux_session::history::Received as HistoryReceived;
use vmux_session::provider::{
    Capability as CatalogCapability, Generation as CatalogGeneration, Origin as CatalogOrigin,
    Source as CatalogSource,
};
use vmux_session::{AgentFamily, AgentId, ProviderSession, ProviderSessionKey};

use super::SourcePaths;
use super::archive;
use super::conversation;
use super::watch_state::{ConversationWatch, SourceChange, SourceChanges};

#[derive(Resource)]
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
    pub(super) change_sender: mpsc::Sender<SourceChange>,
    pub(super) changes: Mutex<mpsc::Receiver<SourceChanges>>,
    pub(super) watched: HashMap<PathBuf, bool>,
    pub(super) watches_dirty: bool,
    pub(super) sources: HashSet<SourceKind>,
    pub(super) watch_codex_activity: bool,
    pub(super) manager: bool,
    pub(super) conversation_watch: Option<ConversationWatch>,
}

pub(super) struct RuntimeOps<'a>(pub(super) &'a Runtime);

impl RuntimeOps<'_> {
    pub(super) fn desired_watches(&self, paths: &SourcePaths) -> HashMap<PathBuf, bool> {
        let mut resolved = HashMap::new();
        for (target, recursive) in super::SourcePathsOps(paths).watches(
            &self.0.sources,
            self.0.watch_codex_activity,
            self.0.manager,
        ) {
            let mut path = target.clone();
            while !path.exists() && path.pop() {}
            if !path.exists() {
                continue;
            }
            let recursive = recursive && path == target;
            resolved
                .entry(path)
                .and_modify(|current| *current |= recursive)
                .or_insert(recursive);
        }
        resolved
    }
}

#[derive(Component)]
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
pub(super) struct ScanTask {
    pub(super) task: BlockingTask<Result<Vec<ProviderSession>, String>>,
}

#[derive(Component)]
pub(super) struct ConversationLoadPending;

#[derive(Component)]
pub(super) struct FailedConversationRead;

#[derive(Component)]
pub(super) struct FailedConversationReadRequested;

#[derive(Component)]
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
pub(super) struct ConversationLoadTask {
    pub(super) revision: i64,
    pub(super) task: BlockingTask<Result<conversation::ReadResult, String>>,
}

#[derive(Component)]
pub(super) struct ConversationReadReady {
    pub(super) revision: i64,
    pub(super) path: Option<PathBuf>,
    pub(super) watch_paths: Vec<PathBuf>,
    pub(super) cursor: u64,
    pub(super) complete: bool,
}

#[derive(Resource, Clone, Default)]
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
        (
            CatalogSource,
            CatalogOrigin::Native,
            CatalogCapability::Unprobed,
            CatalogGeneration(0),
            AgentId(SourceKindOps(&self).id().into()),
            Name::new(
                SourceKindOps(&self)
                    .family()
                    .name(SourceKindOps(&self).id()),
            ),
            self,
        )
    }
}

pub(super) struct SourceKindOps<'a>(pub(super) &'a SourceKind);

impl SourceKindOps<'_> {
    pub(super) fn id(&self) -> &'static str {
        match self.0 {
            SourceKind::Codex => "codex",
            SourceKind::Claude => "claude",
            SourceKind::Vibe => "mistral-vibe",
        }
    }

    pub(super) fn family(&self) -> AgentFamily {
        match self.0 {
            SourceKind::Codex => AgentFamily::of("codex"),
            SourceKind::Claude => AgentFamily::of("claude"),
            SourceKind::Vibe => AgentFamily::of("vibe"),
        }
    }

    pub(super) fn for_family(family: &AgentFamily) -> Option<SourceKind> {
        SourceKind::ALL
            .into_iter()
            .find(|source| SourceKindOps(source).family() == *family)
    }
}
