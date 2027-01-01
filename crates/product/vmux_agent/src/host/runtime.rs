use std::path::Path;
use vmux_api::session::SessionRouteUrl;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_api::protocol::SharedMessage;
use vmux_api::protocol::{AcpSessionConfig, ClientMessage};
use vmux_contract::layout::tab::{
    Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable,
};
use vmux_contract::session::surface::{SessionView, SetupView};
use vmux_contract::session::{
    AgentConversationTitle, AgentId, Route, Session, SessionId, TitlePending, mutation,
};
#[cfg(test)]
use vmux_contract::session::{QueuedPrompts, RunState};
use vmux_contract::team::Profile;
use vmux_ecs::{EntityTarget, PageMetadata, ProcessAnchor};
use vmux_git::worktree::{TabWorktreeReady, ValidatedLinkedWorkspace};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_transport::{ServiceMessageSet, ServiceRequest};

use super::acp::AgentProviderPlugin;
use super::acp::registry::RegistryPlugin;
pub(super) use super::prompt_workspace::PreferencesBlocked;
use super::prompt_workspace::PromptInputPlugin;
#[cfg(test)]
use super::prompt_workspace::{PromptContext, SessionWorkspaceState};
use crate::AcpSessionId;
#[cfg(test)]
use crate::host::acp::AcpSpawnQueued;
use crate::host::event::{
    AcpAgentInfo, AcpSessionConfigSelectionResult, AcpSessionConfigSnapshot, AcpSessionCreated,
    AcpSessionTitleUpdated, AcpWorkspaceChanged,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct AcpSessionConfigSet;

pub(super) struct RuntimePlugin;

impl Plugin for RuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            RegistryPlugin,
            AgentProviderPlugin,
            PromptInputPlugin,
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
                *profile = Profile {
                    icon,
                    ..Profile::from((name, agent_id.0.as_str()))
                };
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
        let Ok(validated) = ValidatedLinkedWorkspace::try_from((
            Path::new(&event.cwd),
            Path::new(&event.workspace_cwd),
            event.branch.as_str(),
        )) else {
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
            commands.queue(mutation::Request::from((
                session_id.clone(),
                mutation::Mutation {
                    cwd: Some(cwd.clone()),
                    ..mutation::Mutation::from(mutation::MutationKind::ChangeWorkspace)
                },
            )));
            let Some(stack) = session_views
                .iter()
                .find(|(_, target)| Entity::from(**target) == session_entity)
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
                    && Path::new(&metadata.checkout_dir)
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
                && let Ok(ready) = TabWorktreeReady::try_from((
                    cwd.as_path(),
                    workspace_project_dir.as_str(),
                    metadata,
                    &checkout,
                ))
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
    mut page_meta: Query<(&mut PageMetadata, Has<SetupView>), With<SessionView>>,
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
            let url = String::from(SessionRouteUrl(&Route::Session(session_id.clone()), "vmux"));
            for (target, kids) in &stacks {
                if Entity::from(*target) != session_entity {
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

fn session_title(
    mut reader: PopulatedMessageReader<AcpSessionTitleUpdated>,
    sessions: Query<&SessionId, (With<Session>, With<TitlePending>)>,
    mut commands: Commands,
) {
    for event in reader.read() {
        let Ok(title) = AgentConversationTitle::try_from(event.title.as_str()) else {
            continue;
        };
        for session_id in &sessions {
            if session_id.0 != event.sid {
                continue;
            }
            commands.queue(mutation::Request::from((
                session_id.clone(),
                mutation::Mutation {
                    name: Some(title.0.clone()),
                    ..mutation::Mutation::from(mutation::MutationKind::Rename)
                },
            )));
        }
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
