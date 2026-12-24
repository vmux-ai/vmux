use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::agent::AgentRequestReady;
use vmux_ecs::{SessionSet, UiEvent, UiIpcEventPlugin};

use crate::host::event::AgentRequestInput;
use crate::host::model_selection::{
    AcpSessionConfigRequestCounter, AgentPreferences, Kind, RememberMode, RememberModel,
    RememberModels, RememberModes,
};
use crate::host::runtime::{
    AcpSessionConfigState, InitialAcpSessionConfig, PendingAcpSessionConfig,
};
use vmux_api::command_bar::{StartSelectMode, StartSelectModel};
use vmux_api::protocol::{
    AcpModeOption, AgentCommandResult, AgentListModels, AgentPayload, AgentSelectModel,
    AgentSetEffort, ClientMessage,
};
use vmux_api::session::RemoteModelState;
use vmux_ecs::service::{ServiceMessageSet, ServiceRequest};
use vmux_session::Route as SessionRoute;
use vmux_session::event::{ModelOptionEntry, SelectMode, SelectModel, SetAgentEffort};
use vmux_session::host::SessionViews;
use vmux_session::{AgentId, Session, SessionId};

mod catalog;
mod surface;

pub(in crate::host) struct ConfigPlugin;

impl bevy_app::prelude::Plugin for ConfigPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::host::model_selection::ModelSelectionPlugin,
            catalog::CatalogPlugin,
            surface::SurfacePlugin,
        ));
        app.add_message::<AgentRequestInput>()
            .add_message::<ServiceRequest>()
            .add_message::<SessionConfigSelectRequest>()
            .add_message::<AcpSetSessionConfigRequest>()
            .add_plugins(UiIpcEventPlugin::<(
                SelectModel,
                SetAgentEffort,
                SelectMode,
                StartSelectModel,
                StartSelectMode,
            )>::default())
            .add_observer(select_model)
            .add_observer(select_mode)
            .add_observer(set_effort)
            .add_observer(remove_preference)
            .add_systems(
                Update,
                (
                    answer_remote_model_commands
                        .after(ServiceMessageSet)
                        .after(vmux_ecs::agent::AgentRequestDispatchSet),
                    apply_session_selection.before(SessionSet::ModelSelection),
                    apply_last_used_model
                        .after(crate::host::runtime::AcpSessionConfigSet)
                        .after(SessionSet::ModelSelection),
                    send_session_requests
                        .after(apply_last_used_model)
                        .after(apply_session_selection),
                    remember_model_lists.before(SessionSet::ModelSelection),
                    remember_mode_lists.before(SessionSet::ModelSelection),
                ),
            );
    }
}

#[derive(Message)]
struct SessionConfigSelectRequest {
    sid: String,
    category: &'static str,
    value: String,
}

type PendingSessionConfigQuery<'w, 's> =
    Query<'w, 's, (&'static ChildOf, &'static PendingAcpSessionConfig)>;

struct PendingSessionConfigs<'a, 'w, 's>(&'a PendingSessionConfigQuery<'w, 's>);

impl PendingSessionConfigs<'_, '_, '_> {
    fn category<'a>(
        state: &'a AcpSessionConfigState,
        category: &str,
    ) -> Option<&'a vmux_api::protocol::AcpSessionConfig> {
        state
            .configs
            .iter()
            .find(|config| config.category.as_deref() == Some(category))
    }

    fn display_value<'a>(
        &'a self,
        session: Entity,
        config: &'a vmux_api::protocol::AcpSessionConfig,
    ) -> &'a str {
        self.0
            .iter()
            .find(|(parent, entry)| {
                parent.parent() == session && entry.config_id == config.config_id
            })
            .map(|(_, entry)| entry.value.as_str())
            .unwrap_or(&config.current_value)
    }

    fn has_pending(&self, session: Entity, config_id: &Option<String>) -> bool {
        self.0
            .iter()
            .any(|(parent, entry)| parent.parent() == session && entry.config_id == *config_id)
    }
}

fn answer_remote_model_commands(
    mut reader: MessageReader<AgentRequestReady>,
    sessions: Query<(Entity, &SessionId, &AcpSessionConfigState), With<Session>>,
    pending: PendingSessionConfigQuery,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let pending = PendingSessionConfigs(&pending);
    for request in reader.read() {
        let result = if let Ok(AgentPayload(Some(payload))) =
            AgentPayload::<Option<AgentListModels>>::try_from(&request.request)
        {
            let remote_state = sessions
                .iter()
                .find(|(_, session_id, _)| session_id.0 == payload.sid)
                .and_then(|(entity, _, state)| {
                    let model = PendingSessionConfigs::category(state, "model")?;
                    let models = model
                        .values
                        .iter()
                        .map(|option| ModelOptionEntry {
                            id: option.value.clone(),
                            name: option.name.clone(),
                            description: option.description.clone().unwrap_or_default(),
                        })
                        .collect();
                    let thought = PendingSessionConfigs::category(state, "thought_level");
                    Some(RemoteModelState {
                        models,
                        selected_id: pending.display_value(entity, model).to_string(),
                        effort_levels: thought
                            .map(|c| c.values.iter().map(|o| o.value.clone()).collect())
                            .unwrap_or_default(),
                        effort: thought
                            .map(|config| pending.display_value(entity, config).to_string())
                            .unwrap_or_default(),
                    })
                });
            match remote_state {
                Some(state) => match serde_json::to_string(&state) {
                    Ok(json) => AgentCommandResult::Text(json),
                    Err(error) => AgentCommandResult::Error(format!("list_models: {error}")),
                },
                None => AgentCommandResult::Error("no such session".to_string()),
            }
        } else if let Some((sid, category, value)) =
            AgentPayload::<Option<AgentSelectModel>>::try_from(&request.request)
                .ok()
                .and_then(|payload| payload.0)
                .map(|p| (p.sid, "model", p.model_id))
                .or_else(|| {
                    AgentPayload::<Option<AgentSetEffort>>::try_from(&request.request)
                        .ok()
                        .and_then(|payload| payload.0)
                        .map(|p| (p.sid, "thought_level", p.level))
                })
        {
            if sessions.iter().any(|(_, id, _)| id.0 == sid) {
                selects.write(SessionConfigSelectRequest {
                    sid,
                    category,
                    value,
                });
                AgentCommandResult::Ok
            } else {
                AgentCommandResult::Error("no such session".to_string())
            }
        } else {
            continue;
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentCommandResponse {
            request_id: request.request_id,
            result,
        }));
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_session_selection(
    mut reader: MessageReader<SessionConfigSelectRequest>,
    mut sessions: Query<(Entity, &SessionId, &AgentId, &mut AcpSessionConfigState), With<Session>>,
    pending: Query<(Entity, &ChildOf, &PendingAcpSessionConfig)>,
    mut counter: Single<&mut AcpSessionConfigRequestCounter>,
    mut remembered_models: MessageWriter<RememberModel>,
    mut remembered_modes: MessageWriter<RememberMode>,
    mut requests: MessageWriter<AcpSetSessionConfigRequest>,
    mut commands: Commands,
) {
    let mut queued_pending: Vec<(Entity, Option<String>, String, Entity)> = Vec::new();
    for request in reader.read() {
        let Some((entity, session_id, agent_id, mut state)) = sessions
            .iter_mut()
            .find(|(_, session_id, _, _)| session_id.0 == request.sid)
        else {
            continue;
        };
        let Some(config) = PendingSessionConfigs::category(&state, request.category).cloned()
        else {
            continue;
        };
        let current_display = queued_pending
            .iter()
            .rev()
            .find(|(o, c, _, _)| *o == entity && *c == config.config_id)
            .map(|(_, _, value, _)| value.as_str())
            .or_else(|| {
                pending
                    .iter()
                    .find(|(_, p, e)| p.parent() == entity && e.config_id == config.config_id)
                    .map(|(_, _, e)| e.value.as_str())
            })
            .unwrap_or(config.current_value.as_str());
        if current_display == request.value
            || !config.values.iter().any(|o| o.value == request.value)
        {
            continue;
        }
        counter.0 = counter.0.wrapping_add(1);
        let request_id = counter.0;
        if request.category == "model" {
            remembered_models.write(RememberModel {
                agent_id: agent_id.0.clone(),
                model_id: request.value.clone(),
            });
        } else if request.category == "mode" {
            remembered_modes.write(RememberMode {
                agent_id: agent_id.0.clone(),
                mode_id: request.value.clone(),
            });
        }
        requests.write(AcpSetSessionConfigRequest {
            sid: session_id.0.clone(),
            request_id,
            config_id: config.config_id.clone(),
            value: request.value.clone(),
        });
        for (child, parent, entry) in &pending {
            if parent.parent() == entity && entry.config_id == config.config_id {
                commands.entity(child).try_despawn();
            }
        }
        for (_, _, _, spawned) in queued_pending
            .iter()
            .filter(|(owner, cfg, _, _)| *owner == entity && *cfg == config.config_id)
        {
            commands.entity(*spawned).try_despawn();
        }
        let spawned = commands.spawn((
            ChildOf(entity),
            PendingAcpSessionConfig {
                request_id,
                config_id: config.config_id.clone(),
                value: request.value.clone(),
            },
        ));
        queued_pending.push((
            entity,
            config.config_id,
            request.value.clone(),
            spawned.id(),
        ));
        state.set_changed();
    }
}

#[derive(Message)]
struct AcpSetSessionConfigRequest {
    sid: String,
    request_id: u64,
    config_id: Option<String>,
    value: String,
}

fn remember_model_lists(
    sessions: Query<
        (Entity, &AgentId, &AcpSessionConfigState),
        (With<Session>, Changed<AcpSessionConfigState>),
    >,
    pending: PendingSessionConfigQuery,
    mut remembered: MessageWriter<RememberModels>,
) {
    let pending = PendingSessionConfigs(&pending);
    for (entity, agent_id, state) in &sessions {
        let Some(model) = PendingSessionConfigs::category(state, "model") else {
            continue;
        };
        let listed = model
            .values
            .iter()
            .map(|option| ModelOptionEntry {
                id: option.value.clone(),
                name: option.name.clone(),
                description: option.description.clone().unwrap_or_default(),
            })
            .collect::<Vec<_>>();
        let current = pending.display_value(entity, model).to_string();
        let url = SessionRoute::manager_for_agent(agent_id);
        remembered.write(RememberModels {
            agent_id: agent_id.0.clone(),
            url,
            selected: current,
            models: listed,
        });
    }
}

fn remember_mode_lists(
    sessions: Query<
        (Entity, &AgentId, &AcpSessionConfigState),
        (With<Session>, Changed<AcpSessionConfigState>),
    >,
    pending: PendingSessionConfigQuery,
    mut remembered: MessageWriter<RememberModes>,
) {
    let pending = PendingSessionConfigs(&pending);
    for (entity, agent_id, state) in &sessions {
        let Some(mode) = PendingSessionConfigs::category(state, "mode") else {
            continue;
        };
        let modes = mode
            .values
            .iter()
            .map(|option| AcpModeOption {
                id: option.value.clone(),
                name: option.name.clone(),
                description: option.description.clone(),
            })
            .collect::<Vec<_>>();
        let url = SessionRoute::manager_for_agent(agent_id);
        remembered.write(RememberModes {
            agent_id: agent_id.0.clone(),
            url,
            selected: pending.display_value(entity, mode).to_string(),
            modes,
        });
    }
}

fn select_model(
    trigger: On<UiEvent<SelectModel>>,
    targets: SessionViews,
    sessions: Query<&SessionId, With<Session>>,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
) {
    let Some(session) = targets.session(trigger.event_target()) else {
        return;
    };
    let Ok(session_id) = sessions.get(session) else {
        return;
    };
    selects.write(SessionConfigSelectRequest {
        sid: session_id.0.clone(),
        category: "model",
        value: trigger.event().payload.model_id.clone(),
    });
}

fn select_mode(
    trigger: On<UiEvent<SelectMode>>,
    targets: SessionViews,
    sessions: Query<&SessionId, With<Session>>,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
) {
    let Some(session) = targets.session(trigger.event_target()) else {
        return;
    };
    let Ok(session_id) = sessions.get(session) else {
        return;
    };
    selects.write(SessionConfigSelectRequest {
        sid: session_id.0.clone(),
        category: "mode",
        value: trigger.event().payload.mode_id.clone(),
    });
}

fn set_effort(
    trigger: On<UiEvent<SetAgentEffort>>,
    targets: SessionViews,
    sessions: Query<&SessionId, With<Session>>,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
) {
    let Some(session) = targets.session(trigger.event_target()) else {
        return;
    };
    let Ok(session_id) = sessions.get(session) else {
        return;
    };
    selects.write(SessionConfigSelectRequest {
        sid: session_id.0.clone(),
        category: "thought_level",
        value: trigger.event().payload.level.trim().to_string(),
    });
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct AppliedPreference;

fn apply_last_used_model(
    mut sessions: Query<
        (Entity, &SessionId, &AgentId, &mut AcpSessionConfigState),
        (With<Session>, Without<AppliedPreference>),
    >,
    pending: PendingSessionConfigQuery,
    initial: Query<(&ChildOf, &InitialAcpSessionConfig)>,
    last_used: AgentPreferences,
    mut counter: Single<&mut AcpSessionConfigRequestCounter>,
    mut requests: MessageWriter<AcpSetSessionConfigRequest>,
    mut commands: Commands,
) {
    if !last_used.ready(Kind::Models) {
        return;
    }
    let pending = PendingSessionConfigs(&pending);
    for (entity, session_id, agent_id, mut state) in &mut sessions {
        commands.entity(entity).insert(AppliedPreference);
        let Some(model_id) = last_used.model(&agent_id.0) else {
            continue;
        };
        if model_id.is_empty() {
            continue;
        }
        let Some(model) = PendingSessionConfigs::category(&state, "model").cloned() else {
            continue;
        };
        let has_pending = pending.has_pending(entity, &model.config_id);
        let display = pending.display_value(entity, &model);
        let initial_value = initial
            .iter()
            .find(|(parent, entry)| parent.parent() == entity && entry.config_id == model.config_id)
            .map(|(_, entry)| entry.value.as_str())
            .unwrap_or(model.current_value.as_str());
        if has_pending || display != initial_value {
            continue;
        }
        if display == model_id || !model.values.iter().any(|option| option.value == model_id) {
            continue;
        }
        counter.0 = counter.0.wrapping_add(1);
        let request_id = counter.0;
        requests.write(AcpSetSessionConfigRequest {
            sid: session_id.0.clone(),
            request_id,
            config_id: model.config_id.clone(),
            value: model_id.to_string(),
        });
        commands.spawn((
            ChildOf(entity),
            PendingAcpSessionConfig {
                request_id,
                config_id: model.config_id,
                value: model_id.to_string(),
            },
        ));
        state.set_changed();
    }
}

fn remove_preference(
    event: On<Remove<AcpSessionConfigState>>,
    pending: Query<(Entity, &ChildOf), With<PendingAcpSessionConfig>>,
    initial: Query<(Entity, &ChildOf), With<InitialAcpSessionConfig>>,
    mut commands: Commands,
) {
    commands
        .entity(event.entity)
        .try_remove::<AppliedPreference>();
    for (child, parent) in &pending {
        if parent.parent() == event.entity {
            commands.entity(child).try_despawn();
        }
    }
    for (child, parent) in &initial {
        if parent.parent() == event.entity {
            commands.entity(child).try_despawn();
        }
    }
}

fn send_session_requests(
    mut requests: MessageReader<AcpSetSessionConfigRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in requests.read() {
        service_requests.write(ServiceRequest(ClientMessage::AcpSetSessionConfig {
            sid: request.sid.clone(),
            request_id: request.request_id,
            config_id: request.config_id.clone(),
            value: request.value.clone(),
        }));
    }
}

#[cfg(test)]
mod tests;
