use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_contract::Terminal;
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description, LastActivatedAt, Order};

use crate::model::{ArchiveWritePending, ProviderSessionTombstones, SourceUpdatedAt};
use crate::{
    AgentConversationTitle, AgentId, ConversationEvent, MessageContent, ProviderArchive,
    ProviderKind, ProviderSessionId, ProviderStage, RunState, Session, SessionDuplicate, SessionId,
    Stage, StageChangedAt, StageDefinition, StageId,
};

pub(crate) struct CatalogTrackingPlugin;

impl Plugin for CatalogTrackingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CatalogRevision>().add_systems(
            PostUpdate,
            (
                track_query_updates,
                track_removals,
                track_detail_removals,
                track_stage_removals,
                track_provider_removals,
                track_provider_sources,
            )
                .in_set(CatalogTrackSet),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CatalogTrackSet;

#[derive(Resource, Default)]
pub(crate) struct CatalogRevision {
    pub(crate) current: u64,
    pub(crate) publish_seen: u64,
    pub(crate) scope_seen: u64,
    pub(crate) detail_seen: u64,
    pub(crate) activity_seen: u64,
    pub(crate) repositories_seen: u64,
}

fn track_query_updates(
    sessions: Query<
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
        (),
        (
            With<ConversationEvent>,
            Or<(Added<ConversationEvent>, Changed<MessageContent>)>,
        ),
    >,
    provider_stages: Query<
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
        (),
        (
            With<ProviderArchive>,
            Or<(
                Added<ProviderArchive>,
                Changed<ProviderKind>,
                Changed<ProviderSessionId>,
                Changed<SourceUpdatedAt>,
                Changed<ArchivedAt>,
                Changed<ArchiveWritePending>,
            )>,
        ),
    >,
    duplicates: Query<(), Or<(Added<SessionDuplicate>, Changed<SessionDuplicate>)>>,
    plan_summaries: Query<(), (With<Session>, Changed<vmux_api::session::PlanSummary>)>,
    mut revision: ResMut<CatalogRevision>,
) {
    if !sessions.is_empty()
        || !stages.is_empty()
        || !events.is_empty()
        || !provider_stages.is_empty()
        || !provider_archives.is_empty()
        || !duplicates.is_empty()
        || !plan_summaries.is_empty()
    {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

fn track_removals(
    mut sessions: RemovedComponents<Session>,
    mut ids: RemovedComponents<SessionId>,
    mut names: RemovedComponents<Name>,
    mut descriptions: RemovedComponents<Description>,
    mut cwds: RemovedComponents<Cwd>,
    mut stages: RemovedComponents<Stage>,
    mut created_at: RemovedComponents<CreatedAt>,
    mut revision: ResMut<CatalogRevision>,
) {
    let mut any = false;
    any |= sessions.read().count() > 0;
    any |= ids.read().count() > 0;
    any |= names.read().count() > 0;
    any |= descriptions.read().count() > 0;
    any |= cwds.read().count() > 0;
    any |= stages.read().count() > 0;
    any |= created_at.read().count() > 0;
    if any {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

fn track_detail_removals(
    mut activated_at: RemovedComponents<LastActivatedAt>,
    mut stage_changed_at: RemovedComponents<StageChangedAt>,
    mut archived_at: RemovedComponents<ArchivedAt>,
    mut agents: RemovedComponents<AgentId>,
    mut profiles: RemovedComponents<vmux_contract::team::Profile>,
    mut states: RemovedComponents<RunState>,
    mut titles: RemovedComponents<AgentConversationTitle>,
    mut revision: ResMut<CatalogRevision>,
) {
    let mut any = false;
    any |= activated_at.read().count() > 0;
    any |= stage_changed_at.read().count() > 0;
    any |= archived_at.read().count() > 0;
    any |= agents.read().count() > 0;
    any |= profiles.read().count() > 0;
    any |= states.read().count() > 0;
    any |= titles.read().count() > 0;
    if any {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

fn track_stage_removals(
    mut events: RemovedComponents<ConversationEvent>,
    mut messages: RemovedComponents<MessageContent>,
    mut plan_summaries: RemovedComponents<vmux_api::session::PlanSummary>,
    mut stage_definitions: RemovedComponents<StageDefinition>,
    mut stage_ids: RemovedComponents<StageId>,
    mut orders: RemovedComponents<Order>,
    mut terminal: RemovedComponents<Terminal>,
    mut revision: ResMut<CatalogRevision>,
) {
    let mut any = false;
    any |= events.read().count() > 0;
    any |= messages.read().count() > 0;
    any |= plan_summaries.read().count() > 0;
    any |= stage_definitions.read().count() > 0;
    any |= stage_ids.read().count() > 0;
    any |= orders.read().count() > 0;
    any |= terminal.read().count() > 0;
    if any {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

fn track_provider_removals(
    mut provider_stages: RemovedComponents<ProviderStage>,
    mut provider_archives: RemovedComponents<ProviderArchive>,
    mut duplicates: RemovedComponents<SessionDuplicate>,
    mut provider_kinds: RemovedComponents<ProviderKind>,
    mut provider_ids: RemovedComponents<ProviderSessionId>,
    mut archive_writes: RemovedComponents<ArchiveWritePending>,
    mut revision: ResMut<CatalogRevision>,
) {
    let mut any = false;
    any |= provider_stages.read().count() > 0;
    any |= provider_archives.read().count() > 0;
    any |= duplicates.read().count() > 0;
    any |= provider_kinds.read().count() > 0;
    any |= provider_ids.read().count() > 0;
    any |= archive_writes.read().count() > 0;
    if any {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

fn track_provider_sources(
    mut providers: crate::provider::Entries,
    mut tombstones: ProviderSessionTombstones,
    mut revision: ResMut<CatalogRevision>,
) {
    let providers_changed = providers.is_changed();
    let tombstones_changed = tombstones.is_changed();
    if providers_changed || tombstones_changed {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}
