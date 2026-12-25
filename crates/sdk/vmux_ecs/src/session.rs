use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use serde::{Deserialize, Serialize};
pub use vmux_api::session::{SessionId, SessionManagerRoute, SessionRoute as Route};

pub use conversation::{
    ConversationAppendReceived, ConversationEvent, Document, DocumentKind, EventIdentity,
    FileHistory, MaterializedEvent, Member, MessageContent, MessageDelivery, OperationCommitted,
    OperationReceived, Retired, SnapshotReceived, Transcript, TranscriptCache, TranscriptReadySet,
    Transcripts,
};
pub use model::{
    AgentFamily, AgentId, ArchiveRequest, BackgroundWorkflow, Cleanup, CleanupRequest,
    CreateRequest, Created, DescriptionUpdateRequest, InitialPromptSubmitted, LiveViewPolicy,
    LiveViewPolicyOps, LocalTask, ProviderArchive, ProviderArchiveCompleted,
    ProviderArchiveRequest, ProviderArchiveWriteRequest, ProviderKind, ProviderSessionId,
    ProviderSessionKey, ProviderSessionRestoreRequest, ProviderSessionTombstone,
    ProviderSessionTombstones, ProviderStage, ProviderStageChangeRequest, RenameRequest, Session,
    SessionDuplicate, SessionMcpScope, SetupPending, SourceUpdatedAt, Stage, StageChangeRequest,
    StageChangedAt, StageDefinition, StageId,
};
pub use plan::{
    Plan, PlanCommitted, PlanId, PlanItem, PlanItemId, PlanRevision, PlanRuntimeBinding, PlanSet,
    PlanSource, PlanSourceItemId, PlanUpdateReceived,
};
pub use queue::{
    EnqueuePrompt, PromptQueue, QueueRoot, QueuedPrompt, QueuedPromptId, QueuedPromptReads,
    QueuedPrompts,
};
pub use run_state::{
    AgentTurnMeta, Authentication, Failure, FailureKind, Preparation, PreparationPhase,
    RunApproval, RunError, RunState,
};
pub use summary::{
    ArchiveState, CatalogSnapshot, ConversationPreview, ProviderSession, SessionAge, SessionFilter,
    SessionFilterPresentation, SessionSummary, SessionSummaryProjection, StageGroup, StageSummary,
    UpdatedComparison, UpdatedFilter,
};

pub mod conversation;
pub mod event;
pub mod history;
pub mod model;
pub mod mutation;
pub mod onboarding;
pub mod plan;
pub mod preferences;
pub mod provider;
mod provider_entries;
pub mod queue;
pub mod remote;
pub mod run_state;
pub mod state;
pub mod summary;
#[cfg(all(host, feature = "headless-host"))]
pub mod surface;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[component(immutable)]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct AgentConversationTitle(pub String);

impl AgentConversationTitle {
    const MAX_CHARS: usize = 44;

    pub fn from_prompt(text: &str) -> Option<Self> {
        let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.is_empty() {
            return None;
        }
        if normalized.chars().count() <= Self::MAX_CHARS {
            return Some(Self(normalized));
        }
        let mut title = normalized
            .chars()
            .take(Self::MAX_CHARS - 1)
            .collect::<String>();
        if let Some((boundary, _)) = title.rmatch_indices(' ').next()
            && boundary >= Self::MAX_CHARS / 2
        {
            title.truncate(boundary);
        }
        let trimmed_len = title.trim_end().len();
        title.truncate(trimmed_len);
        title.push('…');
        Some(Self(title))
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct TranscriptLoading;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct TitlePending;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApprovalCount(pub u32);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ApprovalProjectionSet;
