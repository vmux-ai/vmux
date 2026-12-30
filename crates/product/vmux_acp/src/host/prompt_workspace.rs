use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::SharedMessage;
use vmux_contract::layout::space::{FocusedSpace, SpaceHierarchy};
use vmux_contract::layout::tab::{Tab, TabWorkspace};
use vmux_contract::session::surface::ImportedConversation;
use vmux_contract::session::{
    AgentId, Authentication, LiveViewPolicy, Preparation, PreparationPhase, QueuedPrompts,
    RunError, RunState, Session, SessionId,
};
use vmux_contract::space::{PendingProject, RepositoryNeedsWorktree};
use vmux_ecs::EntityTarget;
use vmux_transport::{ServiceMessageSet, ServiceRequest};

use super::handoff::PendingHandoff;
use super::local_models::LocalAgentAllowed;
use super::model_selection::{AgentPreferences, Kind};
use crate::AgentSettings;
use crate::host::acp::AcpSpawnQueued;
use crate::host::acp::environment::AcpEnvConfig;
use crate::policy::AcpWorkspacePolicy;

const LIVE_TERMINAL_DIRECTIVE: &str = "VMUX LIVE VIEW: Interactive terminal mode is ON. Run user-visible commands via `vmux terminal run` so the user can watch or take over. Control `vmux` CLI calls (ask, project, knowledge, space, bookmark, layout, browser, mcp) still run quietly in the background.";
const SESSION_TITLE_DIRECTIVE: &str = "VMUX SESSION TITLE: On the first turn, call `set_session_title` once with a concise 3-6 word summary title (under 40 characters, matching the user's language) so tabs and breadcrumbs stay scannable. If `set_session_title` is unavailable, skip it silently without mentioning it.";

pub(super) struct PromptInputPlugin;

impl Plugin for PromptInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (sync_state, prepare_input, gate_offline_input, send_input)
                .chain()
                .after(ServiceMessageSet)
                .after(vmux_ecs::SessionSet::ModelSelection)
                .before(vmux_ecs::SessionSet::TranscriptReady),
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AcpWorkspaceState {
    Bound,
    Unbound,
    PendingWorktree,
    RepositoryNeedsWorktree,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SessionWorkspaceState(pub(super) Option<AcpWorkspaceState>);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct PreferencesBlocked {
    file: Entity,
    error: String,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct InputReady;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CliContextSent;

pub(super) struct PromptContext(pub(super) Option<String>);

impl
    From<(
        &AcpWorkspacePolicy,
        Option<String>,
        Option<AcpWorkspaceState>,
        bool,
        Option<LiveViewPolicy>,
    )> for PromptContext
{
    fn from(
        (policy, handoff, state, include_cli_index, live_view): (
            &AcpWorkspacePolicy,
            Option<String>,
            Option<AcpWorkspaceState>,
            bool,
            Option<LiveViewPolicy>,
        ),
    ) -> Self {
        let workspace_policy = match state {
            Some(AcpWorkspaceState::Bound) | None => None,
            Some(AcpWorkspaceState::Unbound) => Some(policy.unbound.as_str()),
            Some(AcpWorkspaceState::PendingWorktree) => Some(policy.pending_worktree.as_str()),
            Some(AcpWorkspaceState::RepositoryNeedsWorktree) => {
                Some(policy.repository_needs_worktree.as_str())
            }
        };
        let mut context = Vec::new();
        if include_cli_index && !policy.cli_index.trim().is_empty() {
            context.push(policy.cli_index.clone());
        }
        if include_cli_index {
            context.push(SESSION_TITLE_DIRECTIVE.to_string());
        }
        if live_view.is_some_and(|policy| policy.terminal) {
            context.push(LIVE_TERMINAL_DIRECTIVE.to_string());
        }
        if let Some(handoff) = handoff {
            context.push(handoff);
        }
        if let Some(workspace_policy) = workspace_policy {
            context.push(workspace_policy.to_string());
        }
        Self((!context.is_empty()).then(|| context.join("\n\n")))
    }
}

fn sync_state(
    sessions: Query<(Entity, Option<&SessionWorkspaceState>), With<Session>>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    child_of: Query<&ChildOf>,
    session_views: Query<(Entity, &EntityTarget<Session>)>,
    tabs: Query<(
        &Tab,
        Has<TabWorkspace>,
        Has<PendingProject>,
        Has<RepositoryNeedsWorktree>,
    )>,
    mut commands: Commands,
) {
    let projects_root = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path().map(Path::to_path_buf))
        .ok();
    for (session, existing) in &sessions {
        let state = session_views
            .iter()
            .find(|(_, target)| vmux_ecs::EntityTargetOps(**target).entity() == session)
            .and_then(|(mut current, _)| {
                loop {
                    if let Ok((tab, has_workspace, pending, needs_worktree)) = tabs.get(current) {
                        let resolved = match tab.startup_dir.as_deref() {
                            Some(directory)
                                if projects_root
                                    .as_deref()
                                    .is_some_and(|root| Path::new(directory) == root) =>
                            {
                                AcpWorkspaceState::Unbound
                            }
                            Some(_) if needs_worktree => AcpWorkspaceState::RepositoryNeedsWorktree,
                            Some(_) => AcpWorkspaceState::Bound,
                            None if has_workspace => AcpWorkspaceState::Bound,
                            None if pending => AcpWorkspaceState::PendingWorktree,
                            None => AcpWorkspaceState::Unbound,
                        };
                        return Some(resolved);
                    }
                    current = child_of.get(current).ok()?.parent();
                }
            });
        let next = SessionWorkspaceState(state);
        if existing != Some(&next) {
            commands.entity(session).insert(next);
        }
    }
}

fn prepare_input(
    mut q: Query<(
        Entity,
        &mut RunState,
        Option<&RunError>,
        Has<AcpSpawnQueued>,
        Option<&PreferencesBlocked>,
        Option<&Preparation>,
        Option<&Authentication>,
        Has<InputReady>,
    )>,
    modes: AgentPreferences,
    queues: QueuedPrompts,
    mut commands: Commands,
) {
    let kind = Kind::Modes;
    for (entity, mut state, run_error, spawn_queued, blocked, preparation, authentication, ready) in
        &mut q
    {
        if preparation.is_some_and(|p| p.phase != PreparationPhase::Inactive)
            || authentication.is_some_and(|auth| auth.active)
        {
            if ready {
                commands.entity(entity).remove::<InputReady>();
            }
            continue;
        }
        if let Some(blocked) = blocked {
            if modes.file(kind) != Some(blocked.file) {
                if ready {
                    commands.entity(entity).remove::<InputReady>();
                }
                continue;
            }
            if modes.ready(kind) {
                if matches!(*state, RunState::Errored)
                    && run_error.is_some_and(|error| error.0 == blocked.error)
                {
                    *state = RunState::Idle;
                    commands.entity(entity).remove::<RunError>();
                }
                commands.entity(entity).remove::<PreferencesBlocked>();
            }
        }
        if !modes.ready(kind) {
            if spawn_queued
                && queues.ready(entity, matches!(*state, RunState::Idle))
                && let Some((file, error)) = modes.load_error(kind)
            {
                *state = RunState::Errored;
                let error = error.to_string();
                commands
                    .entity(entity)
                    .insert((RunError(error.clone()), PreferencesBlocked { file, error }));
            }
            if ready {
                commands.entity(entity).remove::<InputReady>();
            }
            continue;
        }
        if spawn_queued && queues.ready(entity, matches!(*state, RunState::Idle)) {
            if !ready {
                commands.entity(entity).insert(InputReady);
            }
        } else if ready {
            commands.entity(entity).remove::<InputReady>();
        }
    }
}

fn gate_offline_input(
    mut q: Query<(Entity, &AgentId, &mut RunState), With<InputReady>>,
    targets: Query<(Entity, &EntityTarget<Session>)>,
    spaces: SpaceHierarchy,
    focused_space: FocusedSpace,
    settings: Query<&AgentSettings>,
    env: Option<Res<AcpEnvConfig>>,
    mut commands: Commands,
) {
    let settings = settings.iter().next();
    for (entity, agent_id, mut state) in &mut q {
        let offline = targets
            .iter()
            .find(|(_, target)| vmux_ecs::EntityTargetOps(**target).entity() == entity)
            .map(|(stack, _)| spaces.offline_only(stack))
            .unwrap_or_else(|| focused_space.offline_only());
        if !offline {
            continue;
        }
        let config = settings.and_then(|s| s.acp.iter().find(|cfg| cfg.id == agent_id.0));
        if LocalAgentAllowed::from((agent_id.0.as_str(), config, env.as_deref())).0 {
            continue;
        }
        *state = RunState::Errored;
        commands
            .entity(entity)
            .remove::<InputReady>()
            .insert(RunError(vmux_i18n::translate(
                "space-offline-blocked-error",
            )));
    }
}

fn send_input(
    mut q: Query<
        (
            Entity,
            &SessionId,
            &AgentId,
            &mut RunState,
            Has<CliContextSent>,
            Option<&mut PendingHandoff>,
            Option<&mut ImportedConversation>,
            Option<&LiveViewPolicy>,
            Option<&SessionWorkspaceState>,
        ),
        With<InputReady>,
    >,
    policy: Single<&AcpWorkspacePolicy>,
    modes: AgentPreferences,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut queues: QueuedPrompts,
    mut commands: Commands,
) {
    for (
        entity,
        session_id,
        agent_id,
        mut state,
        cli_context_sent,
        mut pending,
        mut imported,
        live_view,
        workspace_state,
    ) in &mut q
    {
        commands.entity(entity).remove::<InputReady>();
        let Some((_, text, attachments)) = queues.take_next(entity) else {
            continue;
        };
        let handoff = pending.as_deref_mut().filter(|p| !p.sent).map(|p| {
            p.sent = true;
            p.context.clone()
        });
        if handoff.is_some()
            && let Some(imported) = imported.as_deref_mut()
            && imported.first_prompt.is_none()
        {
            imported.first_prompt = Some(text.clone());
        }
        let include_cli_index = !cli_context_sent;
        if include_cli_index {
            commands.entity(entity).insert(CliContextSent);
        }
        let context = PromptContext::from((
            *policy,
            handoff,
            workspace_state.and_then(|state| state.0),
            include_cli_index,
            live_view.copied(),
        ))
        .0;
        let preferred_mode = modes
            .mode(&agent_id.0)
            .filter(|m| !m.is_empty())
            .map(str::to_string);
        let msg = SharedMessage::AgentInput {
            sid: session_id.0.clone(),
            text,
            context,
            attachments,
            preferred_mode,
        };
        service_requests.write(ServiceRequest(msg.into()));
        *state = RunState::Streaming;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_injects_live_terminal_directive_only_when_terminal_live_view_is_on() {
        let policy = AcpWorkspacePolicy::bundled();
        let quiet = PromptContext::from((
            &policy,
            None,
            Some(AcpWorkspaceState::Bound),
            false,
            Some(LiveViewPolicy::default()),
        ))
        .0;
        assert!(quiet.is_none());

        let editor_only = PromptContext::from((
            &policy,
            None,
            Some(AcpWorkspaceState::Bound),
            false,
            Some(LiveViewPolicy {
                editor: true,
                ..LiveViewPolicy::default()
            }),
        ))
        .0;
        assert!(editor_only.is_none());

        let terminal_live = PromptContext::from((
            &policy,
            None,
            Some(AcpWorkspaceState::Bound),
            false,
            Some(LiveViewPolicy {
                terminal: true,
                ..LiveViewPolicy::default()
            }),
        ))
        .0
        .expect("live terminal directive included");
        assert!(terminal_live.contains("vmux terminal run"));
    }
}
