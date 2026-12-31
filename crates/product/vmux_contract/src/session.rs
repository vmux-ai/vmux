#[cfg(feature = "store")]
use std::error::Error;
#[cfg(feature = "store")]
use std::fmt;

use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use serde::{Deserialize, Serialize};
pub use vmux_api::session::{
    AgentManagerRoute, SessionId, SessionManagerFilter, SessionManagerRoute, SessionRoute as Route,
    SessionRouteUrl,
};
#[cfg(feature = "store")]
use vmux_ecs::{BaseRevision, CreatedAt, Revision, Uuid};
#[cfg(feature = "store")]
use vmux_store::Save;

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
#[cfg(feature = "headless-host")]
pub mod surface;

pub const SETUP_URL: &str = "vmux://start/onboarding/agent";

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[component(immutable)]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(vmux_store::Save))]
#[type_path = "vmux_session"]
pub struct AgentConversationTitle(pub String);

impl AgentConversationTitle {
    const MAX_CHARS: usize = 44;
}

impl TryFrom<&str> for AgentConversationTitle {
    type Error = ();

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if normalized.is_empty() {
            return Err(());
        }
        if normalized.chars().count() <= Self::MAX_CHARS {
            return Ok(Self(normalized));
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
        Ok(Self(title))
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[component(storage = "SparseSet")]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(vmux_store::Save))]
#[type_path = "vmux_session"]
pub struct TitlePending;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApprovalCount(pub u32);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ApprovalProjectionSet;

#[cfg(feature = "store")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionRecordError {
    NonAdvancingRevision,
}

#[cfg(feature = "store")]
impl fmt::Display for RevisionRecordError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonAdvancingRevision => {
                formatter.write_str("committed revision must advance its base")
            }
        }
    }
}

#[cfg(feature = "store")]
impl Error for RevisionRecordError {}

#[cfg(feature = "store")]
#[derive(Component, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_session"]
pub struct Record;

#[cfg(feature = "store")]
#[derive(Bundle)]
pub struct RecordBundle {
    record: Record,
    save: Save,
    owner: ChildOf,
    id: Uuid,
    at: CreatedAt,
    base: BaseRevision,
    committed: Revision,
}

#[cfg(feature = "store")]
impl TryFrom<(Entity, Uuid, Revision, Revision, CreatedAt)> for RecordBundle {
    type Error = RevisionRecordError;

    fn try_from(
        (owner, id, base, committed, at): (Entity, Uuid, Revision, Revision, CreatedAt),
    ) -> Result<Self, Self::Error> {
        if committed <= base {
            return Err(RevisionRecordError::NonAdvancingRevision);
        }
        Ok(Self {
            record: Record,
            save: Save,
            owner: ChildOf(owner),
            id,
            at,
            base: BaseRevision(base.0),
            committed,
        })
    }
}
