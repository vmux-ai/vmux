#![allow(non_snake_case, clippy::type_complexity)]
#![cfg_attr(not(feature = "app"), allow(dead_code))]

extern crate self as vmux_session;

#[cfg(host)]
use bevy_app::{App, Plugin, Update};
#[cfg(host)]
use bevy_ecs::prelude::IntoScheduleConfigs;

#[cfg(all(host, feature = "app"))]
pub use catalog::SessionCatalog;
pub use catalog::{
    ArchiveState, CatalogSnapshot, ProviderSession, SessionAge, SessionSummary,
    SessionSummaryProjection, StageSummary,
};
#[cfg(host)]
pub use conversation::{
    ConversationAppendReceived, ConversationEvent, Document, DocumentKind, EventIdentity,
    MaterializedEvent, Member, MessageContent, MessageDelivery, OperationCommitted,
    OperationReceived, SnapshotReceived, Transcript, TranscriptReadySet, Transcripts,
};
#[cfg(host)]
pub use history::{MoreRequest as ConversationHistoryMoreRequest, Window as ConversationHistory};
#[cfg(feature = "app")]
pub use host::SessionClientPlugin;
#[cfg(feature = "app")]
pub use host::SessionClientPlugin as SessionPlugin;
#[cfg(host)]
pub use model::ProviderSessionTombstones;
pub use model::{
    AgentFamily, AgentId, ArchiveRequest, BackgroundWorkflow, Cleanup, CleanupRequest,
    CreateRequest, Created, DescriptionUpdateRequest, InitialPromptSubmitted, LiveViewPolicy,
    LiveViewPolicyOps, LocalTask, ProviderArchive, ProviderArchiveCompleted,
    ProviderArchiveRequest, ProviderArchiveWriteRequest, ProviderKind, ProviderSessionId,
    ProviderSessionKey, ProviderSessionRestoreRequest, ProviderSessionTombstone, ProviderStage,
    ProviderStageChangeRequest, RenameRequest, Session, SessionDuplicate, SessionMcpScope,
    SetupPending, SourceUpdatedAt, Stage, StageChangeRequest, StageChangedAt, StageDefinition,
    StageId,
};
#[cfg(host)]
pub use plan::{
    Plan, PlanChanges, PlanCommitted, PlanId, PlanItem, PlanItemId, PlanPlugin, PlanProjection,
    PlanRevision, PlanRuntimeBinding, PlanSet, PlanSource, PlanSourceItemId, PlanUpdateReceived,
};
pub use queue::{
    PromptQueue, QueuePlugin, QueuedPrompt, QueuedPromptId, QueuedPromptReads, QueuedPrompts,
};
pub use route::Route;
pub use run_state::{
    AgentTurnMeta, Authentication, Failure, FailureKind, Preparation, PreparationPhase,
    RunApproval, RunError, RunState,
};
#[cfg(host)]
pub use runtime::SessionHostPlugin;
#[cfg(host)]
pub use runtime::SessionHostPlugin as DomainPlugin;
pub use session::{
    AgentConversationTitle, ApprovalCount, ApprovalProjectionSet, TitlePending, TranscriptLoading,
};
#[cfg(all(host, feature = "thumbnail"))]
pub use thumbnail::MediaThumbnail;
pub use title::ConversationTitle;
pub use vmux_api::session::SessionId;

#[cfg(host)]
pub struct SessionDomainPlugin;

#[cfg(host)]
impl Plugin for SessionDomainPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            mutation::MutationPlugin,
            model::EntityPlugin,
            model::MetadataPlugin,
            model::StagePlugin,
        ))
        .configure_sets(
            Update,
            ApprovalProjectionSet.in_set(vmux_ecs::SessionSet::ApprovalProjection),
        );
    }
}

#[cfg(any(host, feature = "app"))]
#[vmux_feature::manifest]
pub struct Feature;

#[cfg(any(feature = "app", feature = "ui"))]
pub mod activity;
#[cfg(any(feature = "app", feature = "ui"))]
pub mod event;
#[cfg(feature = "app")]
pub mod host;
#[cfg(any(feature = "app", feature = "ui"))]
pub mod manager;
#[cfg(any(feature = "app", feature = "ui"))]
pub mod onboarding;
#[cfg(feature = "preferences")]
pub mod preferences;
pub mod queue;
pub mod run_state;
#[cfg(feature = "app")]
pub mod selector;
pub mod session;
#[cfg(any(feature = "app", feature = "ui"))]
pub mod state;
#[cfg(any(feature = "app", feature = "ui"))]
pub mod tab;

#[cfg(all(ui, feature = "ui"))]
pub mod ui;

mod catalog;
#[cfg(host)]
mod conversation;
#[cfg(host)]
pub mod history;
mod model;
#[cfg(host)]
pub mod mutation;
#[cfg(host)]
pub mod plan;
#[cfg(any(
    all(host, any(feature = "app", feature = "thumbnail")),
    all(ui, feature = "ui")
))]
mod platform;
#[cfg(host)]
pub mod provider;
mod route;
mod route_manager;
#[cfg(all(host, feature = "thumbnail"))]
mod thumbnail;
mod title;

#[cfg(host)]
mod runtime;

#[cfg(test)]
mod tests {
    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;

    fn assert_sparse_set<T: Component>(world: &mut World) {
        let id = world.register_component::<T>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
            "expected {} to use StorageType::SparseSet",
            std::any::type_name::<T>(),
        );
    }

    #[test]
    fn transient_marker_components_use_sparse_set_storage() {
        let mut world = World::new();

        assert_sparse_set::<crate::TranscriptLoading>(&mut world);
        assert_sparse_set::<crate::TitlePending>(&mut world);
        assert_sparse_set::<crate::RunApproval>(&mut world);
        assert_sparse_set::<crate::RunError>(&mut world);
        assert_sparse_set::<crate::SetupPending>(&mut world);
        assert_sparse_set::<crate::SessionDuplicate>(&mut world);

        #[cfg(host)]
        {
            assert_sparse_set::<crate::conversation::Retired>(&mut world);
            assert_sparse_set::<crate::history::Applied>(&mut world);
            assert_sparse_set::<crate::provider::Opened>(&mut world);
        }

        #[cfg(feature = "preferences")]
        assert_sparse_set::<crate::preferences::Ready>(&mut world);

        #[cfg(all(host, feature = "app"))]
        {
            assert_sparse_set::<crate::host::PendingAgentChoice>(&mut world);
            assert_sparse_set::<crate::host::ChatSynced>(&mut world);
        }
    }
}
