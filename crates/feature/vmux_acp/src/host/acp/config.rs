use bevy::prelude::*;
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_ecs::agent::AgentRequestReady;

use crate::host::event::AgentRequestInput;
use crate::host::model_selection::{
    AcpSessionConfigRequestCounter, AgentPreferences, Kind, ModelSelectionSet, RememberMode,
    RememberModel, RememberModels, RememberModes,
};
use crate::host::runtime::{AcpSessionConfigState, PendingAcpSessionConfig};
use vmux_api::command_bar::{StartSelectMode, StartSelectModel};
use vmux_api::protocol::{
    AcpModeOption, AgentCommandResult, AgentListModels, AgentSelectModel, AgentSetEffort,
    ClientMessage,
};
use vmux_api::session::RemoteModelState;
use vmux_ecs::page::PageReady;
use vmux_ecs::service::{ServiceMessageSet, ServiceRequest};
use vmux_session::Route as SessionRoute;
use vmux_session::event::{ModelOptionEntry, SelectMode, SelectModel, SetAgentEffort};
use vmux_session::host::SessionViews;
use vmux_session::{AgentId, Session, SessionId};

mod catalog;
mod surface;

pub(in crate::host) struct ConfigPlugin;

impl bevy::prelude::Plugin for ConfigPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_ecs::agent::AgentRequestDispatchPlugin>() {
            app.add_plugins(vmux_ecs::agent::AgentRequestDispatchPlugin);
        }
        app.add_plugins((
            crate::host::model_selection::ModelSelectionPlugin,
            catalog::CatalogPlugin,
            surface::SurfacePlugin,
        ));
        app.add_message::<AgentRequestInput>()
            .add_message::<ServiceRequest>()
            .add_message::<SessionConfigSelectRequest>()
            .add_message::<AcpSetSessionConfigRequest>()
            .add_plugins(UiEventPlugin::<(
                SelectModel,
                SetAgentEffort,
                SelectMode,
                PageReady,
            )>::default())
            .add_plugins(UiEventPlugin::<(StartSelectModel, StartSelectMode)>::default())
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
                    apply_session_selection.before(ModelSelectionSet),
                    apply_last_used_model
                        .after(crate::host::runtime::AcpSessionConfigSet)
                        .after(ModelSelectionSet),
                    send_session_requests
                        .after(apply_last_used_model)
                        .after(apply_session_selection),
                    remember_model_lists.before(ModelSelectionSet),
                    remember_mode_lists.before(ModelSelectionSet),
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

fn answer_remote_model_commands(
    mut reader: MessageReader<AgentRequestReady>,
    sessions: Query<(&SessionId, &AcpSessionConfigState), With<Session>>,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in reader.read() {
        let result = if let Ok(Some(payload)) = request.decode::<AgentListModels>() {
            match remote_model_state(&payload.sid, &sessions) {
                Some(state) => match serde_json::to_string(&state) {
                    Ok(json) => AgentCommandResult::Text(json),
                    Err(error) => AgentCommandResult::Error(format!("list_models: {error}")),
                },
                None => AgentCommandResult::Error("no such session".to_string()),
            }
        } else if let Ok(Some(payload)) = request.decode::<AgentSelectModel>() {
            if !sessions
                .iter()
                .any(|(session_id, _)| session_id.0 == payload.sid)
            {
                AgentCommandResult::Error("no such session".to_string())
            } else {
                selects.write(SessionConfigSelectRequest {
                    sid: payload.sid,
                    category: "model",
                    value: payload.model_id,
                });
                AgentCommandResult::Ok
            }
        } else if let Ok(Some(payload)) = request.decode::<AgentSetEffort>() {
            if sessions
                .iter()
                .any(|(session_id, _)| session_id.0 == payload.sid)
            {
                selects.write(SessionConfigSelectRequest {
                    sid: payload.sid,
                    category: "thought_level",
                    value: payload.level,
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

fn remote_model_state(
    sid: &str,
    sessions: &Query<(&SessionId, &AcpSessionConfigState), With<Session>>,
) -> Option<RemoteModelState> {
    let (_, state) = sessions
        .iter()
        .find(|(session_id, _)| session_id.0 == sid)?;
    let model = state.category("model")?;
    let mut models = Vec::new();
    for option in &model.values {
        models.push(ModelOptionEntry {
            id: option.value.clone(),
            name: option.name.clone(),
            description: option.description.clone().unwrap_or_default(),
        });
    }
    let thought = state.category("thought_level");
    Some(RemoteModelState {
        models,
        selected_id: state.display_value(model).to_string(),
        effort_levels: thought
            .map(|config| {
                config
                    .values
                    .iter()
                    .map(|option| option.value.clone())
                    .collect()
            })
            .unwrap_or_default(),
        effort: thought
            .map(|config| state.display_value(config).to_string())
            .unwrap_or_default(),
    })
}

fn apply_session_selection(
    mut reader: MessageReader<SessionConfigSelectRequest>,
    mut sessions: Query<(&SessionId, &AgentId, &mut AcpSessionConfigState), With<Session>>,
    mut counter: Single<&mut AcpSessionConfigRequestCounter>,
    mut remembered_models: MessageWriter<RememberModel>,
    mut remembered_modes: MessageWriter<RememberMode>,
    mut requests: MessageWriter<AcpSetSessionConfigRequest>,
) {
    for request in reader.read() {
        let Some((session_id, agent_id, mut state)) = sessions
            .iter_mut()
            .find(|(session_id, _, _)| session_id.0 == request.sid)
        else {
            continue;
        };
        let Some(config) = state.category(request.category).cloned() else {
            continue;
        };
        if state.display_value(&config) == request.value
            || !config
                .values
                .iter()
                .any(|option| option.value == request.value)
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
        state
            .pending
            .retain(|pending| pending.config_id != config.config_id);
        state.pending.push(PendingAcpSessionConfig {
            request_id,
            config_id: config.config_id,
            value: request.value.clone(),
        });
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
        (&AgentId, &AcpSessionConfigState),
        (With<Session>, Changed<AcpSessionConfigState>),
    >,
    mut remembered: MessageWriter<RememberModels>,
) {
    for (agent_id, state) in &sessions {
        let Some(model) = state.category("model") else {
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
        let current = state.display_value(model).to_string();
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
        (&AgentId, &AcpSessionConfigState),
        (With<Session>, Changed<AcpSessionConfigState>),
    >,
    mut remembered: MessageWriter<RememberModes>,
) {
    for (agent_id, state) in &sessions {
        let Some(mode) = state.category("mode") else {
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
            selected: state.display_value(mode).to_string(),
            modes,
        });
    }
}

fn select_model(
    trigger: On<UiInput<SelectModel>>,
    targets: SessionViews,
    sessions: Query<&SessionId, With<Session>>,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
) {
    let Some(session) = targets.session(trigger.event().webview) else {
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
    trigger: On<UiInput<SelectMode>>,
    targets: SessionViews,
    sessions: Query<&SessionId, With<Session>>,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
) {
    let Some(session) = targets.session(trigger.event().webview) else {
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
    trigger: On<UiInput<SetAgentEffort>>,
    targets: SessionViews,
    sessions: Query<&SessionId, With<Session>>,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
) {
    let Some(session) = targets.session(trigger.event().webview) else {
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
struct AppliedPreference;

fn apply_last_used_model(
    mut sessions: Query<
        (Entity, &SessionId, &AgentId, &mut AcpSessionConfigState),
        (With<Session>, Without<AppliedPreference>),
    >,
    last_used: AgentPreferences,
    mut counter: Single<&mut AcpSessionConfigRequestCounter>,
    mut requests: MessageWriter<AcpSetSessionConfigRequest>,
    mut commands: Commands,
) {
    if !last_used.ready(Kind::Models) {
        return;
    }
    for (entity, session_id, agent_id, mut state) in &mut sessions {
        commands.entity(entity).insert(AppliedPreference);
        let Some(model_id) = last_used.model(&agent_id.0) else {
            continue;
        };
        if model_id.is_empty() {
            continue;
        }
        let Some(model) = state.category("model").cloned() else {
            continue;
        };
        if state
            .pending
            .iter()
            .any(|pending| pending.config_id == model.config_id)
            || state.display_value(&model) != state.initial_value(&model)
        {
            continue;
        }
        if state.display_value(&model) == model_id
            || !model.values.iter().any(|option| option.value == model_id)
        {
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
        state.pending.push(PendingAcpSessionConfig {
            request_id,
            config_id: model.config_id,
            value: model_id.to_string(),
        });
    }
}

fn remove_preference(event: On<Remove, AcpSessionConfigState>, mut commands: Commands) {
    commands
        .entity(event.entity)
        .try_remove::<AppliedPreference>();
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
