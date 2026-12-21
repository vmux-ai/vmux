#[cfg(host)]
use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
#[cfg(host)]
use bevy_ecs::system::SystemParam;
use vmux_api::PageIcon;
use vmux_api::avatar::IdenticonSpec;
#[cfg(host)]
use vmux_api::session::ActiveTask;
#[cfg(host)]
use vmux_ecs::page::ActiveTaskProjection;
use vmux_ecs::{Description, EntityTarget, PageIdentity};
use vmux_session::{AgentConversationTitle, Session, SessionId};
#[cfg(host)]
use vmux_session::{RunState, RunStateOps, Stage, StageDefinition, StageId};

#[cfg(test)]
use vmux_api::ProcessId;
#[cfg(test)]
use vmux_command::CommandBarWorkspaceSnapshot;
#[cfg(test)]
use vmux_ecs::agent::{AgentContinuationRequest, AgentSessionRoot};
#[cfg(test)]
use vmux_ecs::launcher::HostsLauncher;
#[cfg(test)]
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget, PendingPrompt};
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
    ChatAttachmentProjection, ChatBranchesProjection, ChatBranchesProjectionMut,
    ChatComposerContext, ChatHistoryQuery, ChatHistoryResult, ChatMediaProjection,
    ChatResumeProjection, ChatResumeProjectionMut, ChatSnapshotProjection, ChatSynced,
    ChatTranscriptProjection, ChatTranscriptProjectionMut, ChatTranscriptProjectionOps,
    SessionView, SessionViews, TranscriptPage, TranscriptTail,
};
#[cfg(host)]
use start::StartPlugin;
pub use start::{StartRequest, StartRequestOps};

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
        if !app.is_plugin_added::<crate::QueuePlugin>() {
            app.add_plugins(crate::QueuePlugin);
        }
        if !app.is_plugin_added::<vmux_ecs::OperationPlugin>() {
            app.add_plugins(vmux_ecs::OperationPlugin);
        }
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
        .add_systems(Update, report_tab_identity)
        .add_systems(
            PostUpdate,
            project_active_task.in_set(vmux_ecs::address::AddressProjectionSet),
        );
    }
}

impl ChatTranscriptProjectionMut<'_> {
    pub fn replace_tail(&mut self, tail: TranscriptTail) -> bool {
        self.0.tail.clone_from(&tail.items);
        self.0.tail_start = tail.start;
        self.0.state.generation = self.0.state.generation.wrapping_add(1).max(1);
        self.0.state.request_id = 0;
        self.0.state.prepend_revision = 0;
        self.0.state.items = tail.items;
        self.0.state.loaded_start = tail.start;
        self.0.state.total = tail.total;
        self.0.state.loading = false;
        self.refresh_activity();
        true
    }

    pub fn merge_tail(&mut self, tail: TranscriptTail) -> bool {
        if self.0.state.generation != 0
            && self.0.tail_start == tail.start
            && self.0.tail == tail.items
            && self.0.state.total == tail.total
        {
            return false;
        }
        let initialized = self.0.state.generation != 0;
        if initialized && tail.total > self.0.state.total {
            let mut positions = std::collections::HashMap::new();
            for (position, item) in self.0.state.items.iter().enumerate() {
                for id in item.identity_keys() {
                    positions.entry(id).or_insert(position as u32);
                }
            }
            let mut shift = None;
            for (position, item) in tail.items.iter().enumerate() {
                for id in item.identity_keys() {
                    if let Some(previous) = positions.get(&id) {
                        let old = self.0.state.loaded_start.saturating_add(*previous);
                        let new = tail.start.saturating_add(position as u32);
                        if new > old && new - old <= tail.total - self.0.state.total {
                            shift = Some(new - old);
                        }
                        break;
                    }
                }
                if shift.is_some() {
                    break;
                }
            }
            if let Some(shift) = shift {
                self.0.state.loaded_start = self.0.state.loaded_start.saturating_add(shift);
                self.0.state.request_id = self.0.state.request_id.wrapping_add(1);
                self.0.state.loading = false;
            }
        }
        let compatible = initialized
            && tail.total >= self.0.state.total
            && self.0.state.loaded_start <= tail.start
            && tail.start.saturating_sub(self.0.state.loaded_start) as usize
                <= self.0.state.items.len();
        self.0.tail.clone_from(&tail.items);
        self.0.tail_start = tail.start;
        if compatible {
            let keep = tail.start.saturating_sub(self.0.state.loaded_start) as usize;
            self.0.state.items.truncate(keep);
            self.0.state.items.extend(tail.items);
        } else {
            self.0.state.generation = self.0.state.generation.wrapping_add(1).max(1);
            self.0.state.request_id = 0;
            self.0.state.prepend_revision = 0;
            self.0.state.items = tail.items;
            self.0.state.loaded_start = tail.start;
            self.0.state.loading = false;
        }
        self.0.state.total = tail.total;
        if self.0.state.loaded_start == 0 {
            self.0.state.loading = false;
        }
        self.refresh_activity();
        true
    }
}

type ChatSessions<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static AgentConversationTitle>,
        &'static SessionId,
    ),
    With<Session>,
>;

type ChangedChatSessions<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<Session>,
        Or<(
            Changed<AgentConversationTitle>,
            Changed<SessionId>,
            Changed<Children>,
        )>,
    ),
>;

fn report_tab_identity(
    sessions: ChatSessions,
    changed_sessions: ChangedChatSessions,
    stacks: Query<(Ref<EntityTarget<Session>>, Ref<Children>)>,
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
            reported.icon = Some(PageIcon::favicon(IdenticonSpec::favicon(&id.0)));
            if current != Some(&reported) {
                commands.entity(child).insert(reported);
            }
        }
    }
}

#[cfg(host)]
#[derive(SystemParam)]
struct ActiveTaskChanges<'w, 's> {
    session_entities: Query<'w, 's, (), With<Session>>,
    stage_entities: Query<'w, 's, (), With<StageDefinition>>,
    changed_targets: Query<'w, 's, (), Changed<EntityTarget<Session>>>,
    changed_sessions: Query<
        'w,
        's,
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
    changed_stages:
        Query<'w, 's, (), (With<StageDefinition>, Or<(Changed<StageId>, Changed<Name>)>)>,
    removed_targets: RemovedComponents<'w, 's, EntityTarget<Session>>,
    removed_sessions: RemovedComponents<'w, 's, Session>,
    removed_names: RemovedComponents<'w, 's, Name>,
    removed_descriptions: RemovedComponents<'w, 's, Description>,
    removed_stages: RemovedComponents<'w, 's, Stage>,
    removed_states: RemovedComponents<'w, 's, RunState>,
    removed_stage_definitions: RemovedComponents<'w, 's, StageDefinition>,
    removed_stage_ids: RemovedComponents<'w, 's, StageId>,
}

#[cfg(host)]
impl ActiveTaskChanges<'_, '_> {
    fn is_changed(&mut self) -> bool {
        let mut changed = !self.changed_targets.is_empty()
            || !self.changed_sessions.is_empty()
            || !self.changed_stages.is_empty();
        changed |= Self::drain_removed(&mut self.removed_targets);
        changed |= Self::drain_removed(&mut self.removed_sessions);
        changed |= Self::drain_removed(&mut self.removed_stage_definitions);
        for entity in self.removed_names.read() {
            changed |=
                self.session_entities.contains(entity) || self.stage_entities.contains(entity);
        }
        for entity in self.removed_descriptions.read() {
            changed |= self.session_entities.contains(entity);
        }
        for entity in self.removed_stages.read() {
            changed |= self.session_entities.contains(entity);
        }
        for entity in self.removed_states.read() {
            changed |= self.session_entities.contains(entity);
        }
        for entity in self.removed_stage_ids.read() {
            changed |= self.stage_entities.contains(entity);
        }
        changed
    }

    fn drain_removed<T: Component>(removed: &mut RemovedComponents<T>) -> bool {
        let changed = !removed.is_empty();
        removed.clear();
        changed
    }
}

#[cfg(host)]
fn project_active_task(
    mut changes: ActiveTaskChanges,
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
    if !changes.is_changed() && stale.is_empty() {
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
            runtime: runtime
                .map(|state| RunStateOps(state).status())
                .unwrap_or("inactive")
                .to_string(),
        });
        if current != Some(&next) {
            commands.entity(stack).insert(next);
        }
    }
}
