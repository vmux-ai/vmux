#[cfg(host)]
use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_api::PageIcon;
use vmux_api::avatar::IdenticonSpec;
#[cfg(host)]
use vmux_api::session::ActiveTask;
#[cfg(host)]
use vmux_contract::address::AddressProjectionSet;
#[cfg(host)]
use vmux_contract::page::ActiveTaskProjection;
use vmux_ecs::{Description, EntityTarget, PageIdentity};
use vmux_session::{AgentConversationTitle, Session, SessionId};
#[cfg(host)]
use vmux_session::{RunState, Stage, StageDefinition, StageId};

#[cfg(test)]
use vmux_api::ProcessId;
#[cfg(test)]
use vmux_contract::PendingPrompt;
#[cfg(test)]
use vmux_contract::agent::{AgentContinuationRequest, AgentSessionRoot};
#[cfg(test)]
use vmux_contract::launcher::HostsLauncher;
#[cfg(test)]
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget};
#[cfg(test)]
use vmux_manifest::command::CommandBarWorkspaceSnapshot;
#[cfg(test)]
use vmux_session::{AgentId, CreateRequest, Created, QueuedPrompts, Route};

#[cfg(host)]
use agent::AgentProjectionPlugin;
pub(crate) use agent::{
    AgentRequestUserChoice, AgentSessionApprove, AgentSessionStatus, AgentSetSessionTitle,
    AgentStartSession,
};
pub use agent::{PendingAgentChoice, USER_CHOICE_REQUESTED};
pub use projections::{
    ChatAttachmentProjection, ChatBranchesProjection, ChatComposerContext, ChatHistoryOutcome,
    ChatHistoryQuery, ChatMediaProjection, ChatResumeProjection, ChatSnapshotProjection,
    ChatSynced, ChatTranscriptProjection, SessionView, SessionViews, TranscriptPage,
    TranscriptTail,
};
pub(crate) use start::PendingStart;
#[cfg(host)]
use start::StartPlugin;
pub use start::StartRequest;

mod agent;
mod projections;
pub(crate) mod start;
#[cfg(test)]
mod tests;

#[cfg(host)]
pub(super) struct ChatHostPlugin;

#[cfg(host)]
impl Plugin for ChatHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AgentProjectionPlugin,
            StartPlugin,
            super::compare::CompareSessionsPlugin,
            super::key::ChatKeyPlugin,
            super::live_view::LiveViewPlugin,
            super::mcp_scope::McpScopePlugin,
            super::media::ChatMediaPlugin,
            super::tool::ChatToolPlugin,
            super::workflow::WorkflowRunPlugin,
            super::composer::ChatComposerPlugin,
            super::prompt::ChatPromptInputPlugin,
        ))
        .init_resource::<ActiveTaskRevision>()
        .add_systems(Update, report_tab_identity)
        .add_systems(
            PostUpdate,
            (
                track_active_task_changes,
                track_active_task_removals,
                project_active_task,
            )
                .chain()
                .in_set(AddressProjectionSet),
        );
    }
}

fn report_tab_identity(
    sessions: Query<(Entity, Option<&AgentConversationTitle>, &SessionId), With<Session>>,
    changed_sessions: Query<
        Entity,
        (
            With<Session>,
            Or<(
                Changed<AgentConversationTitle>,
                Changed<SessionId>,
                Changed<Children>,
            )>,
        ),
    >,
    stacks: Populated<(Ref<EntityTarget<Session>>, Ref<Children>)>,
    views: Query<(Option<&PageIdentity>, Ref<SessionView>)>,
    mut commands: Commands,
) {
    for (target, children) in &stacks {
        let session_entity = vmux_ecs::EntityTargetOps(*target).entity();
        let Ok((_, title, id)) = sessions.get(session_entity) else {
            continue;
        };
        let stack_changed = target.is_added()
            || target.is_changed()
            || children.is_changed()
            || changed_sessions.contains(session_entity);
        for child in children.iter() {
            let Ok((current, view)) = views.get(child) else {
                continue;
            };
            if !stack_changed && !view.is_added() && current.is_some() {
                continue;
            }
            let mut reported = current.cloned().unwrap_or_default();
            if let Some(title) = title {
                reported.title = Some(title.0.clone());
            }
            reported.icon = Some(PageIcon::from(String::from(&IdenticonSpec::from(
                id.0.as_str(),
            ))));
            if current != Some(&reported) {
                commands.entity(child).insert(reported);
            }
        }
    }
}

#[cfg(host)]
#[derive(Resource, Default)]
struct ActiveTaskRevision {
    current: u64,
    seen: u64,
}

#[cfg(host)]
fn track_active_task_changes(
    changed_targets: Query<(), Changed<EntityTarget<Session>>>,
    changed_sessions: Query<
        (),
        (
            With<Session>,
            Or<(
                Changed<Name>,
                Changed<Description>,
                Changed<Stage>,
                Changed<RunState>,
            )>,
        ),
    >,
    changed_stages: Query<(), (With<StageDefinition>, Or<(Changed<StageId>, Changed<Name>)>)>,
    mut removed_targets: RemovedComponents<EntityTarget<Session>>,
    mut removed_sessions: RemovedComponents<Session>,
    mut removed_stage_definitions: RemovedComponents<StageDefinition>,
    mut revision: ResMut<ActiveTaskRevision>,
) {
    let mut changed =
        !changed_targets.is_empty() || !changed_sessions.is_empty() || !changed_stages.is_empty();
    changed |= removed_targets.read().count() > 0;
    changed |= removed_sessions.read().count() > 0;
    changed |= removed_stage_definitions.read().count() > 0;
    if changed {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

#[cfg(host)]
fn track_active_task_removals(
    session_entities: Query<(), With<Session>>,
    stage_entities: Query<(), With<StageDefinition>>,
    mut removed_names: RemovedComponents<Name>,
    mut removed_descriptions: RemovedComponents<Description>,
    mut removed_stages: RemovedComponents<Stage>,
    mut removed_states: RemovedComponents<RunState>,
    mut removed_stage_ids: RemovedComponents<StageId>,
    mut revision: ResMut<ActiveTaskRevision>,
) {
    let mut changed = false;
    for entity in removed_names.read() {
        changed |= session_entities.contains(entity) || stage_entities.contains(entity);
    }
    for entity in removed_descriptions.read() {
        changed |= session_entities.contains(entity);
    }
    for entity in removed_stages.read() {
        changed |= session_entities.contains(entity);
    }
    for entity in removed_states.read() {
        changed |= session_entities.contains(entity);
    }
    for entity in removed_stage_ids.read() {
        changed |= stage_entities.contains(entity);
    }
    if changed {
        revision.current = revision.current.wrapping_add(1).max(1);
    }
}

#[cfg(host)]
fn project_active_task(
    mut revision: ResMut<ActiveTaskRevision>,
    stacks: Query<(
        Entity,
        &EntityTarget<Session>,
        Option<&ActiveTaskProjection>,
    )>,
    stale: Query<Entity, (With<ActiveTaskProjection>, Without<EntityTarget<Session>>)>,
    sessions: Query<(&Name, &Description, &Stage, Option<&RunState>), With<Session>>,
    stages: Query<(&StageId, &Name), With<StageDefinition>>,
    mut commands: Commands,
) {
    let changed = revision.seen != revision.current;
    revision.seen = revision.current;
    if !changed && stale.is_empty() {
        return;
    }
    for entity in &stale {
        commands.entity(entity).remove::<ActiveTaskProjection>();
    }
    for (stack, target, current) in &stacks {
        let session = vmux_ecs::EntityTargetOps(*target).entity();
        let Ok((name, description, stage, runtime)) = sessions.get(session) else {
            if current.is_some() {
                commands.entity(stack).remove::<ActiveTaskProjection>();
            }
            continue;
        };
        let stage_name = stages
            .iter()
            .find_map(|(id, stage_name)| (id == &stage.0).then(|| stage_name.as_str().to_string()))
            .unwrap_or_else(|| stage.0.0.clone());
        let next = ActiveTaskProjection(ActiveTask {
            name: name.as_str().to_string(),
            description: description.0.clone(),
            stage: stage.0.0.clone(),
            stage_name,
            runtime: runtime.map(AsRef::as_ref).unwrap_or("inactive").to_string(),
        });
        if current != Some(&next) {
            commands.entity(stack).insert(next);
        }
    }
}
