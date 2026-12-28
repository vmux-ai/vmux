use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AcpSessionConfig, ClientMessage, SharedMessage};
use vmux_contract::layout::tab::{
    Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable,
};
use vmux_contract::team::Profile;
use vmux_ecs::{EntityTarget, PageMetadata, ProcessAnchor};
use vmux_feature::manifest::FeaturePlugin;
use vmux_git::worktree::TabWorktreeReady;
use vmux_git::worktree::ValidatedLinkedWorkspace;
use vmux_transport::{ServiceMessageSet, ServiceRequest};

use super::handoff::PendingHandoff;
use super::prompt_workspace::PromptWorkspace;
use crate::AcpSessionId;
use crate::host::acp::AcpSpawnQueued;
use crate::host::event::{
    AcpAgentInfo, AcpSessionConfigSelectionResult, AcpSessionConfigSnapshot, AcpSessionCreated,
    AcpSessionTitleUpdated, AcpWorkspaceChanged,
};
use crate::policy::AcpWorkspacePolicy;
use vmux_contract::session::surface::{ImportedConversation, SessionView};
use vmux_contract::session::{
    AgentId, QueuedPrompts, Route, RunState, Session, SessionId, TitlePending,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct AcpSessionConfigSet;

pub(super) struct RuntimePlugin;

impl Plugin for RuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            crate::policy::PolicyPlugin,
        ));
        app.add_plugins((
            crate::host::acp::registry::RegistryPlugin,
            crate::host::acp::AgentProviderPlugin,
        ));
        app.add_message::<ServiceRequest>()
            .add_message::<AcpAgentInfo>()
            .add_message::<AcpWorkspaceChanged>()
            .add_message::<AcpSessionConfigSnapshot>()
            .add_message::<AcpSessionConfigSelectionResult>()
            .add_message::<AcpSessionCreated>()
            .add_message::<AcpSessionTitleUpdated>()
            .add_systems(
                Update,
                (
                    info,
                    workspace,
                    (config.in_set(AcpSessionConfigSet), selection).chain(),
                    session,
                    session_title,
                )
                    .after(ServiceMessageSet),
            )
            .add_systems(
                Update,
                input
                    .after(ServiceMessageSet)
                    .after(vmux_ecs::SessionSet::ModelSelection)
                    .before(vmux_ecs::SessionSet::TranscriptReady),
            )
            .add_observer(close_on_remove);
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct AcpSessionConfigState {
    pub configs: Vec<AcpSessionConfig>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingAcpSessionConfig {
    pub request_id: u64,
    pub config_id: Option<String>,
    pub value: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct InitialAcpSessionConfig {
    pub(super) config_id: Option<String>,
    pub(super) value: String,
}

fn info(
    mut reader: PopulatedMessageReader<AcpAgentInfo>,
    mut sessions: Query<(&SessionId, &AgentId, &mut Profile), With<Session>>,
) {
    for event in reader.read() {
        let name = event.name.trim();
        if name.is_empty() {
            continue;
        }
        for (session_id, agent_id, mut profile) in &mut sessions {
            if session_id.0 == event.sid && profile.name != name {
                let icon = profile.icon.clone();
                *profile = Profile::registry(name, &agent_id.0).with_icon(icon);
            }
        }
    }
}

fn workspace(
    mut reader: PopulatedMessageReader<AcpWorkspaceChanged>,
    sessions: Query<(Entity, &SessionId), With<Session>>,
    session_views: Query<(Entity, &EntityTarget<Session>)>,
    child_of: Query<&ChildOf>,
    mut tabs: Query<(&mut Tab, Option<&mut TabWorkspace>, Option<&TabWorktree>)>,
    mut commands: Commands,
) {
    for event in reader.read() {
        let Ok(validated) = ValidatedLinkedWorkspace::new(
            std::path::Path::new(&event.cwd),
            std::path::Path::new(&event.workspace_cwd),
            &event.branch,
        ) else {
            tracing::warn!(sid = %event.sid, "ignored invalid ACP worktree metadata");
            continue;
        };
        let cwd = validated.cwd;
        let workspace_cwd = validated.workspace_cwd;
        let checkout = validated.checkout;
        for (session_entity, session_id) in &sessions {
            if session_id.0 != event.sid {
                continue;
            }
            commands.queue(vmux_contract::session::mutation::Request::local(
                session_id.clone(),
                vmux_contract::session::mutation::Mutation::change_workspace(cwd.clone()),
            ));
            let Some(stack) = session_views
                .iter()
                .find(|(_, target)| vmux_ecs::EntityTargetOps(**target).entity() == session_entity)
                .map(|(stack, _)| stack)
            else {
                continue;
            };
            let mut current = stack;
            let tab_entity = loop {
                if tabs.contains(current) {
                    break Some(current);
                }
                let Ok(parent) = child_of.get(current) else {
                    break None;
                };
                current = parent.parent();
            };
            let Some(tab_entity) = tab_entity else {
                continue;
            };
            let Ok((mut tab, workspace, managed)) = tabs.get_mut(tab_entity) else {
                continue;
            };
            tab.startup_dir = Some(cwd.to_string_lossy().into_owned());
            let workspace_project_dir = workspace_cwd.to_string_lossy().into_owned();
            if let Some(mut workspace) = workspace {
                workspace.project_dir.clone_from(&workspace_project_dir);
            } else {
                commands.entity(tab_entity).insert(TabWorkspace {
                    project_dir: workspace_project_dir.clone(),
                });
            }
            let keeps_managed = managed.is_some_and(|metadata| {
                metadata.branch == event.branch
                    && std::path::Path::new(&metadata.checkout_dir)
                        .canonicalize()
                        .ok()
                        .as_ref()
                        == Some(&checkout.root)
            });
            let mut entity = commands.entity(tab_entity);
            entity
                .insert(TabDirDecided)
                .remove::<TabWorktreeUnavailable>();
            if !keeps_managed {
                entity.remove::<TabWorktree>().remove::<TabWorktreeReady>();
            } else if let Some(metadata) = managed
                && let Ok(ready) =
                    TabWorktreeReady::new(&cwd, &workspace_project_dir, metadata, &checkout)
            {
                entity.insert(ready);
            } else {
                entity.remove::<TabWorktreeReady>();
            }
        }
    }
}

fn config(
    mut reader: PopulatedMessageReader<AcpSessionConfigSnapshot>,
    mut sessions: Query<(Entity, &SessionId, Option<&mut AcpSessionConfigState>), With<Session>>,
    pending: Query<(Entity, &ChildOf, &PendingAcpSessionConfig)>,
    initial: Query<(Entity, &ChildOf, &InitialAcpSessionConfig)>,
    mut commands: Commands,
) {
    for event in reader.read() {
        for (entity, session_id, current) in &mut sessions {
            if session_id.0 != event.sid {
                continue;
            }
            if event.configs.is_empty() {
                if current.is_some() {
                    commands.entity(entity).remove::<AcpSessionConfigState>();
                }
                for (child, parent, _) in &pending {
                    if parent.parent() == entity {
                        commands.entity(child).despawn();
                    }
                }
                for (child, parent, _) in &initial {
                    if parent.parent() == entity {
                        commands.entity(child).despawn();
                    }
                }
                continue;
            }
            if let Some(mut current) = current {
                for (child, parent, entry) in &pending {
                    if parent.parent() != entity {
                        continue;
                    }
                    let valid = event.configs.iter().any(|config| {
                        config.config_id == entry.config_id
                            && config
                                .values
                                .iter()
                                .any(|option| option.value == entry.value)
                    });
                    if !valid {
                        commands.entity(child).despawn();
                    }
                }
                for config in &event.configs {
                    let exists = initial.iter().any(|(_, parent, entry)| {
                        parent.parent() == entity && entry.config_id == config.config_id
                    });
                    if !exists {
                        commands.spawn((
                            ChildOf(entity),
                            InitialAcpSessionConfig {
                                config_id: config.config_id.clone(),
                                value: config.current_value.clone(),
                            },
                        ));
                    }
                }
                current.configs.clone_from(&event.configs);
            } else {
                commands.entity(entity).insert(AcpSessionConfigState {
                    configs: event.configs.clone(),
                });
                for config in &event.configs {
                    commands.spawn((
                        ChildOf(entity),
                        InitialAcpSessionConfig {
                            config_id: config.config_id.clone(),
                            value: config.current_value.clone(),
                        },
                    ));
                }
            }
        }
    }
}

fn selection(
    mut reader: PopulatedMessageReader<AcpSessionConfigSelectionResult>,
    mut sessions: Query<(Entity, &SessionId, &mut AcpSessionConfigState), With<Session>>,
    pending: Query<(Entity, &ChildOf, &PendingAcpSessionConfig)>,
    mut commands: Commands,
) {
    for event in reader.read() {
        for (entity, session_id, mut state) in &mut sessions {
            if session_id.0 != event.sid {
                continue;
            }
            let Some(child) = pending
                .iter()
                .find(|(_, parent, entry)| {
                    parent.parent() == entity
                        && entry.request_id == event.request_id
                        && entry.config_id == event.config_id
                        && entry.value == event.value
                })
                .map(|(child, _, _)| child)
            else {
                continue;
            };
            commands.entity(child).despawn();
            state.set_changed();
            if event.succeeded
                && let Some(config) = state
                    .configs
                    .iter_mut()
                    .find(|config| config.config_id == event.config_id)
            {
                config.current_value.clone_from(&event.value);
            }
        }
    }
}

fn session(
    mut reader: PopulatedMessageReader<AcpSessionCreated>,
    sessions: Query<(Entity, &SessionId), With<Session>>,
    stacks: Query<(&EntityTarget<Session>, &Children)>,
    mut page_meta: Query<
        (
            &mut PageMetadata,
            Has<vmux_contract::session::surface::SetupView>,
        ),
        With<SessionView>,
    >,
    mut commands: Commands,
) {
    for ev in reader.read() {
        for (session_entity, session_id) in &sessions {
            if session_id.0 != ev.sid {
                continue;
            }
            commands
                .entity(session_entity)
                .insert(AcpSessionId(ev.acp_session_id.clone()));
            let url = Route::Session(session_id.clone()).url();
            for (target, kids) in &stacks {
                if vmux_ecs::EntityTargetOps(*target).entity() != session_entity {
                    continue;
                }
                for kid in kids.iter() {
                    if let Ok((mut meta, setup)) = page_meta.get_mut(kid)
                        && !setup
                        && meta.url != url
                    {
                        meta.url = url.clone();
                    }
                }
            }
        }
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CliContextSent;

fn session_title(
    mut reader: PopulatedMessageReader<AcpSessionTitleUpdated>,
    sessions: Query<&SessionId, (With<Session>, With<TitlePending>)>,
    mut commands: Commands,
) {
    for event in reader.read() {
        let Some(title) = vmux_contract::session::AgentConversationTitle::from_prompt(&event.title)
        else {
            continue;
        };
        for session_id in &sessions {
            if session_id.0 != event.sid {
                continue;
            }
            commands.queue(vmux_contract::session::mutation::Request::local(
                session_id.clone(),
                vmux_contract::session::mutation::Mutation::rename(title.0.clone()),
            ));
        }
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct PreferencesBlocked {
    file: Entity,
    error: String,
}

fn input(
    mut q: Query<(
        Entity,
        &SessionId,
        &AgentId,
        &mut RunState,
        Option<&vmux_contract::session::RunError>,
        Has<AcpSpawnQueued>,
        Has<CliContextSent>,
        Option<&mut PendingHandoff>,
        Option<&mut ImportedConversation>,
        Option<&PreferencesBlocked>,
        Option<&vmux_contract::session::LiveViewPolicy>,
        Option<&vmux_contract::session::Preparation>,
        Option<&vmux_contract::session::Authentication>,
    )>,
    workspace: PromptWorkspace,
    local_policy: crate::host::local_models::LocalAgentPolicy,
    policy: Single<&AcpWorkspacePolicy>,
    modes: crate::host::model_selection::AgentPreferences,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut queues: QueuedPrompts,
    mut commands: Commands,
) {
    for (
        entity,
        session_id,
        agent_id,
        mut state,
        run_error,
        spawn_queued,
        cli_context_sent,
        mut pending,
        mut imported,
        blocked,
        live_view,
        preparation,
        authentication,
    ) in &mut q
    {
        if preparation
            .is_some_and(|p| p.phase != vmux_contract::session::PreparationPhase::Inactive)
            || authentication.is_some_and(|auth| auth.active)
        {
            continue;
        }
        let kind = crate::host::model_selection::Kind::Modes;
        if let Some(blocked) = blocked {
            if modes.file(kind) != Some(blocked.file) {
                continue;
            }
            if modes.ready(kind) {
                if matches!(*state, RunState::Errored)
                    && run_error.is_some_and(|error| error.0 == blocked.error)
                {
                    *state = RunState::Idle;
                    commands
                        .entity(entity)
                        .remove::<vmux_contract::session::RunError>();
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
                commands.entity(entity).insert((
                    vmux_contract::session::RunError(error.clone()),
                    PreferencesBlocked { file, error },
                ));
            }
            continue;
        }
        if !spawn_queued || !queues.ready(entity, matches!(*state, RunState::Idle)) {
            continue;
        }
        if local_policy.reject_if_blocked(entity, &agent_id.0, &mut state, &mut commands) {
            continue;
        }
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
        let context = PromptWorkspace::compose(
            &policy,
            handoff,
            workspace.state(entity),
            include_cli_index,
            live_view.copied(),
        );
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

fn close_on_remove(
    trigger: On<Remove<ProcessAnchor>>,
    sessions: Query<&SessionId, With<Session>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let Ok(session_id) = sessions.get(trigger.event_target()) else {
        return;
    };
    service_requests.write(ServiceRequest(ClientMessage::CloseAgentSession {
        sid: session_id.0.clone(),
    }));
}

#[cfg(test)]
#[path = "runtime_preferences_tests.rs"]
mod preferences_tests;
#[cfg(test)]
mod tests;
