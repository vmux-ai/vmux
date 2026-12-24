use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description, LastActivatedAt, Order, Terminal};

use crate::model::SourceUpdatedAt;
use crate::{
    AgentConversationTitle, AgentId, ConversationEvent, MessageContent, ProviderArchive,
    ProviderKind, ProviderSessionId, ProviderStage, RunState, Session, SessionDuplicate, SessionId,
    Stage, StageChangedAt, StageDefinition, StageId,
};

#[derive(SystemParam)]
pub(super) struct CatalogChanges<'w, 's> {
    sessions: Query<
        'w,
        's,
        (),
        (
            With<Session>,
            Or<(
                Changed<SessionId>,
                Changed<Name>,
                Changed<Description>,
                Changed<Cwd>,
                Changed<Stage>,
                Changed<CreatedAt>,
                Changed<LastActivatedAt>,
                Changed<StageChangedAt>,
                Changed<ArchivedAt>,
                Changed<AgentId>,
                Changed<vmux_ecs::team::Profile>,
                Changed<RunState>,
                Changed<AgentConversationTitle>,
                Changed<ProviderKind>,
                Changed<ProviderSessionId>,
            )>,
        ),
    >,
    stages: Query<
        'w,
        's,
        (),
        (
            With<StageDefinition>,
            Or<(
                Changed<StageId>,
                Changed<Name>,
                Changed<Order>,
                Changed<Terminal>,
            )>,
        ),
    >,
    events: Query<
        'w,
        's,
        (),
        (
            With<ConversationEvent>,
            Or<(Added<ConversationEvent>, Changed<MessageContent>)>,
        ),
    >,
    provider_stages: Query<
        'w,
        's,
        (),
        (
            With<ProviderStage>,
            Or<(
                Added<ProviderStage>,
                Changed<ProviderKind>,
                Changed<ProviderSessionId>,
                Changed<Stage>,
                Changed<StageChangedAt>,
                Changed<SourceUpdatedAt>,
            )>,
        ),
    >,
    provider_archives: Query<
        'w,
        's,
        (),
        (
            With<ProviderArchive>,
            Or<(
                Added<ProviderArchive>,
                Changed<ProviderKind>,
                Changed<ProviderSessionId>,
                Changed<SourceUpdatedAt>,
                Changed<ArchivedAt>,
            )>,
        ),
    >,
    duplicates: Query<'w, 's, (), Or<(Added<SessionDuplicate>, Changed<SessionDuplicate>)>>,
    plan_summaries: Query<'w, 's, (), (With<Session>, Changed<vmux_api::session::PlanSummary>)>,
    removed_sessions: RemovedComponents<'w, 's, Session>,
    removed_ids: RemovedComponents<'w, 's, SessionId>,
    removed_names: RemovedComponents<'w, 's, Name>,
    removed_descriptions: RemovedComponents<'w, 's, Description>,
    removed_cwds: RemovedComponents<'w, 's, Cwd>,
    removed_stages: RemovedComponents<'w, 's, Stage>,
    removed_created_at: RemovedComponents<'w, 's, CreatedAt>,
    removed_activated_at: RemovedComponents<'w, 's, LastActivatedAt>,
    removed_stage_changed_at: RemovedComponents<'w, 's, StageChangedAt>,
    removed_stage_definitions: RemovedComponents<'w, 's, StageDefinition>,
    removed_stage_ids: RemovedComponents<'w, 's, StageId>,
    removed_orders: RemovedComponents<'w, 's, Order>,
    removed_terminal: RemovedComponents<'w, 's, Terminal>,
    removed_archived_at: RemovedComponents<'w, 's, ArchivedAt>,
    removed_agents: RemovedComponents<'w, 's, AgentId>,
    removed_profiles: RemovedComponents<'w, 's, vmux_ecs::team::Profile>,
    removed_states: RemovedComponents<'w, 's, RunState>,
    removed_titles: RemovedComponents<'w, 's, AgentConversationTitle>,
    removed_events: RemovedComponents<'w, 's, ConversationEvent>,
    removed_messages: RemovedComponents<'w, 's, MessageContent>,
    removed_provider_stages: RemovedComponents<'w, 's, ProviderStage>,
    removed_provider_archives: RemovedComponents<'w, 's, ProviderArchive>,
    removed_duplicates: RemovedComponents<'w, 's, SessionDuplicate>,
    removed_provider_kinds: RemovedComponents<'w, 's, ProviderKind>,
    removed_provider_ids: RemovedComponents<'w, 's, ProviderSessionId>,
    removed_plan_summaries: RemovedComponents<'w, 's, vmux_api::session::PlanSummary>,
}

impl CatalogChanges<'_, '_> {
    pub(super) fn any(&mut self) -> bool {
        let mut any = !self.sessions.is_empty()
            || !self.stages.is_empty()
            || !self.events.is_empty()
            || !self.provider_stages.is_empty()
            || !self.provider_archives.is_empty()
            || !self.duplicates.is_empty()
            || !self.plan_summaries.is_empty();
        any |= self.removed_sessions.read().count() > 0;
        any |= self.removed_ids.read().count() > 0;
        any |= self.removed_names.read().count() > 0;
        any |= self.removed_descriptions.read().count() > 0;
        any |= self.removed_cwds.read().count() > 0;
        any |= self.removed_stages.read().count() > 0;
        any |= self.removed_created_at.read().count() > 0;
        any |= self.removed_activated_at.read().count() > 0;
        any |= self.removed_stage_changed_at.read().count() > 0;
        any |= self.removed_stage_definitions.read().count() > 0;
        any |= self.removed_stage_ids.read().count() > 0;
        any |= self.removed_orders.read().count() > 0;
        any |= self.removed_terminal.read().count() > 0;
        any |= self.removed_archived_at.read().count() > 0;
        any |= self.removed_agents.read().count() > 0;
        any |= self.removed_profiles.read().count() > 0;
        any |= self.removed_states.read().count() > 0;
        any |= self.removed_titles.read().count() > 0;
        any |= self.removed_events.read().count() > 0;
        any |= self.removed_messages.read().count() > 0;
        any |= self.removed_provider_stages.read().count() > 0;
        any |= self.removed_provider_archives.read().count() > 0;
        any |= self.removed_duplicates.read().count() > 0;
        any |= self.removed_provider_kinds.read().count() > 0;
        any |= self.removed_provider_ids.read().count() > 0;
        any |= self.removed_plan_summaries.read().count() > 0;
        any
    }
}
