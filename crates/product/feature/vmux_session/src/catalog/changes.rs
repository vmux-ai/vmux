use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_contract::Terminal;
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description, LastActivatedAt, Order};

use crate::model::SourceUpdatedAt;
use crate::{
    AgentConversationTitle, AgentId, ConversationEvent, MessageContent, ProviderArchive,
    ProviderKind, ProviderSessionId, ProviderStage, RunState, Session, SessionDuplicate, SessionId,
    Stage, StageChangedAt, StageDefinition, StageId,
};

#[derive(SystemParam)]
pub(super) struct QueryUpdates<'w, 's> {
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
                Changed<vmux_contract::team::Profile>,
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
}

impl QueryUpdates<'_, '_> {
    pub(super) fn any(&self) -> bool {
        !self.sessions.is_empty()
            || !self.stages.is_empty()
            || !self.events.is_empty()
            || !self.provider_stages.is_empty()
            || !self.provider_archives.is_empty()
            || !self.duplicates.is_empty()
            || !self.plan_summaries.is_empty()
    }
}

#[derive(SystemParam)]
pub(super) struct SessionRemovals<'w, 's> {
    sessions: RemovedComponents<'w, 's, Session>,
    ids: RemovedComponents<'w, 's, SessionId>,
    names: RemovedComponents<'w, 's, Name>,
    descriptions: RemovedComponents<'w, 's, Description>,
    cwds: RemovedComponents<'w, 's, Cwd>,
    stages: RemovedComponents<'w, 's, Stage>,
    created_at: RemovedComponents<'w, 's, CreatedAt>,
    activated_at: RemovedComponents<'w, 's, LastActivatedAt>,
    stage_changed_at: RemovedComponents<'w, 's, StageChangedAt>,
}

impl SessionRemovals<'_, '_> {
    pub(super) fn any(&mut self) -> bool {
        let mut any = false;
        any |= self.sessions.read().count() > 0;
        any |= self.ids.read().count() > 0;
        any |= self.names.read().count() > 0;
        any |= self.descriptions.read().count() > 0;
        any |= self.cwds.read().count() > 0;
        any |= self.stages.read().count() > 0;
        any |= self.created_at.read().count() > 0;
        any |= self.activated_at.read().count() > 0;
        any |= self.stage_changed_at.read().count() > 0;
        any
    }
}

#[derive(SystemParam)]
pub(super) struct DetailRemovals<'w, 's> {
    archived_at: RemovedComponents<'w, 's, ArchivedAt>,
    agents: RemovedComponents<'w, 's, AgentId>,
    profiles: RemovedComponents<'w, 's, vmux_contract::team::Profile>,
    states: RemovedComponents<'w, 's, RunState>,
    titles: RemovedComponents<'w, 's, AgentConversationTitle>,
    events: RemovedComponents<'w, 's, ConversationEvent>,
    messages: RemovedComponents<'w, 's, MessageContent>,
    plan_summaries: RemovedComponents<'w, 's, vmux_api::session::PlanSummary>,
}

impl DetailRemovals<'_, '_> {
    pub(super) fn any(&mut self) -> bool {
        let mut any = false;
        any |= self.archived_at.read().count() > 0;
        any |= self.agents.read().count() > 0;
        any |= self.profiles.read().count() > 0;
        any |= self.states.read().count() > 0;
        any |= self.titles.read().count() > 0;
        any |= self.events.read().count() > 0;
        any |= self.messages.read().count() > 0;
        any |= self.plan_summaries.read().count() > 0;
        any
    }
}

#[derive(SystemParam)]
pub(super) struct StageProviderRemovals<'w, 's> {
    stage_definitions: RemovedComponents<'w, 's, StageDefinition>,
    stage_ids: RemovedComponents<'w, 's, StageId>,
    orders: RemovedComponents<'w, 's, Order>,
    terminal: RemovedComponents<'w, 's, Terminal>,
    provider_stages: RemovedComponents<'w, 's, ProviderStage>,
    provider_archives: RemovedComponents<'w, 's, ProviderArchive>,
    duplicates: RemovedComponents<'w, 's, SessionDuplicate>,
    provider_kinds: RemovedComponents<'w, 's, ProviderKind>,
    provider_ids: RemovedComponents<'w, 's, ProviderSessionId>,
}

impl StageProviderRemovals<'_, '_> {
    pub(super) fn any(&mut self) -> bool {
        let mut any = false;
        any |= self.stage_definitions.read().count() > 0;
        any |= self.stage_ids.read().count() > 0;
        any |= self.orders.read().count() > 0;
        any |= self.terminal.read().count() > 0;
        any |= self.provider_stages.read().count() > 0;
        any |= self.provider_archives.read().count() > 0;
        any |= self.duplicates.read().count() > 0;
        any |= self.provider_kinds.read().count() > 0;
        any |= self.provider_ids.read().count() > 0;
        any
    }
}
