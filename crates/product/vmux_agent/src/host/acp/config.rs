use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::agent::{AgentRequestDispatchSet, AgentRequestReady};
use vmux_ecs::{CascadeRemovePlugin, SessionSet, UiEvent, UiIpcEventPlugin};

use crate::host::event::AgentRequestInput;
use crate::host::model_selection::{
    AgentPreferences, ConfigRequestCounter, Kind, ModelSelectionPlugin, RememberMode,
    RememberModel, RememberModels, RememberModes,
};
use crate::host::runtime::{
    AcpSessionConfigSet, AcpSessionConfigState, InitialAcpSessionConfig, PendingAcpSessionConfig,
};
use vmux_api::command_bar::{StartSelectMode, StartSelectModel};
use vmux_api::protocol::{
    AcpModeOption, AgentCommandResult, AgentListModels, AgentPayload, AgentSelectModel,
    AgentSetEffort, ClientMessage,
};
use vmux_api::session::{AgentManagerRoute, RemoteModelState};
use vmux_contract::session::event::{ModelOptionEntry, SelectMode, SelectModel, SetAgentEffort};
use vmux_contract::session::surface::SessionViews;
use vmux_contract::session::{AgentId, Session, SessionId};
use vmux_transport::{ServiceMessageSet, ServiceRequest};

mod catalog;
mod surface;

pub(in crate::host) struct ConfigPlugin;

impl Plugin for ConfigPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ModelSelectionPlugin,
            catalog::CatalogPlugin,
            surface::SurfacePlugin,
            CascadeRemovePlugin::<AcpSessionConfigState, AppliedPreference>::default(),
        ))
        .add_observer(despawn_pending);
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
            .add_systems(
                Update,
                (
                    answer_remote_model_commands
                        .after(ServiceMessageSet)
                        .after(AgentRequestDispatchSet),
                    apply_session_selection.before(SessionSet::ModelSelection),
                    apply_last_used_model
                        .after(AcpSessionConfigSet)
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

fn answer_remote_model_commands(
    mut reader: PopulatedMessageReader<AgentRequestReady>,
    sessions: Query<(Entity, &SessionId, &AcpSessionConfigState), With<Session>>,
    pending: Query<(&ChildOf, &PendingAcpSessionConfig)>,
    mut selects: MessageWriter<SessionConfigSelectRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in reader.read() {
        let result = if let Ok(AgentPayload(Some(payload))) =
            AgentPayload::<Option<AgentListModels>>::try_from(&request.request)
        {
            let remote_state = sessions
                .iter()
                .find(|(_, session_id, _)| session_id.0 == payload.sid)
                .and_then(|(entity, _, state)| {
                    let model = state
                        .configs
                        .iter()
                        .find(|c| c.category.as_deref() == Some("model"))?;
                    let models = model
                        .values
                        .iter()
                        .map(|o| ModelOptionEntry {
                            id: o.value.clone(),
                            name: o.name.clone(),
                            description: o.description.clone().unwrap_or_default(),
                        })
                        .collect();
                    let thought = state
                        .configs
                        .iter()
                        .find(|c| c.category.as_deref() == Some("thought_level"));
                    let selected_id = pending
                        .iter()
                        .find(|(p, e)| p.parent() == entity && e.config_id == model.config_id)
                        .map(|(_, e)| e.value.as_str())
                        .unwrap_or(&model.current_value)
                        .to_string();
                    let effort = thought
                        .map(|c| {
                            pending
                                .iter()
                                .find(|(p, e)| p.parent() == entity && e.config_id == c.config_id)
                                .map(|(_, e)| e.value.as_str())
                                .unwrap_or(&c.current_value)
                                .to_string()
                        })
                        .unwrap_or_default();
                    Some(RemoteModelState {
                        models,
                        selected_id,
                        effort_levels: thought
                            .map(|c| c.values.iter().map(|o| o.value.clone()).collect())
                            .unwrap_or_default(),
                        effort,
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

fn apply_session_selection(
    mut reader: PopulatedMessageReader<SessionConfigSelectRequest>,
    mut sessions: Query<(Entity, &SessionId, &AgentId, &mut AcpSessionConfigState), With<Session>>,
    pending: Query<(Entity, &ChildOf, &PendingAcpSessionConfig)>,
    mut counter: Single<&mut ConfigRequestCounter>,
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
        let Some(config) = state
            .configs
            .iter()
            .find(|c| c.category.as_deref() == Some(request.category))
            .cloned()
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
    sessions: Populated<
        (Entity, &AgentId, &AcpSessionConfigState),
        (With<Session>, Changed<AcpSessionConfigState>),
    >,
    pending: Query<(&ChildOf, &PendingAcpSessionConfig)>,
    mut remembered: MessageWriter<RememberModels>,
) {
    for (entity, agent_id, state) in &sessions {
        let Some(model) = state
            .configs
            .iter()
            .find(|c| c.category.as_deref() == Some("model"))
        else {
            continue;
        };
        let listed = model
            .values
            .iter()
            .map(|o| ModelOptionEntry {
                id: o.value.clone(),
                name: o.name.clone(),
                description: o.description.clone().unwrap_or_default(),
            })
            .collect::<Vec<_>>();
        let current = pending
            .iter()
            .find(|(p, e)| p.parent() == entity && e.config_id == model.config_id)
            .map(|(_, e)| e.value.as_str())
            .unwrap_or(&model.current_value)
            .to_string();
        let url = String::from(AgentManagerRoute {
            scheme: "vmux",
            agent: &agent_id.0,
        });
        remembered.write(RememberModels {
            agent_id: agent_id.0.clone(),
            url,
            selected: current,
            models: listed,
        });
    }
}

fn remember_mode_lists(
    sessions: Populated<
        (Entity, &AgentId, &AcpSessionConfigState),
        (With<Session>, Changed<AcpSessionConfigState>),
    >,
    pending: Query<(&ChildOf, &PendingAcpSessionConfig)>,
    mut remembered: MessageWriter<RememberModes>,
) {
    for (entity, agent_id, state) in &sessions {
        let Some(mode) = state
            .configs
            .iter()
            .find(|c| c.category.as_deref() == Some("mode"))
        else {
            continue;
        };
        let modes = mode
            .values
            .iter()
            .map(|o| AcpModeOption {
                id: o.value.clone(),
                name: o.name.clone(),
                description: o.description.clone(),
            })
            .collect::<Vec<_>>();
        let selected = pending
            .iter()
            .find(|(p, e)| p.parent() == entity && e.config_id == mode.config_id)
            .map(|(_, e)| e.value.as_str())
            .unwrap_or(&mode.current_value)
            .to_string();
        let url = String::from(AgentManagerRoute {
            scheme: "vmux",
            agent: &agent_id.0,
        });
        remembered.write(RememberModes {
            agent_id: agent_id.0.clone(),
            url,
            selected,
            modes,
        });
    }
}

fn despawn_pending(
    removed: On<Remove<AcpSessionConfigState>>,
    pending: Query<
        (Entity, &ChildOf),
        Or<(With<PendingAcpSessionConfig>, With<InitialAcpSessionConfig>)>,
    >,
    mut commands: Commands,
) {
    let parent_entity = removed.event_target();
    for (child, parent) in &pending {
        if parent.parent() == parent_entity {
            commands.entity(child).try_despawn();
        }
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
    pending: Query<(&ChildOf, &PendingAcpSessionConfig)>,
    initial: Query<(&ChildOf, &InitialAcpSessionConfig)>,
    last_used: AgentPreferences,
    mut counter: Single<&mut ConfigRequestCounter>,
    mut requests: MessageWriter<AcpSetSessionConfigRequest>,
    mut commands: Commands,
) {
    if !last_used.ready(Kind::Models) {
        return;
    }
    for (entity, session_id, agent_id, mut state) in &mut sessions {
        commands.entity(entity).insert(AppliedPreference);
        let Some(model_id) = last_used.model(&agent_id.0).filter(|id| !id.is_empty()) else {
            continue;
        };
        let Some(model) = state
            .configs
            .iter()
            .find(|c| c.category.as_deref() == Some("model"))
            .cloned()
        else {
            continue;
        };
        let has_pending = pending
            .iter()
            .any(|(p, e)| p.parent() == entity && e.config_id == model.config_id);
        let display = model.current_value.as_str();
        let initial_value = initial
            .iter()
            .find(|(p, e)| p.parent() == entity && e.config_id == model.config_id)
            .map(|(_, e)| e.value.as_str())
            .unwrap_or(model.current_value.as_str());
        if has_pending
            || display != initial_value
            || display == model_id
            || !model.values.iter().any(|o| o.value == model_id)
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

fn send_session_requests(
    mut requests: PopulatedMessageReader<AcpSetSessionConfigRequest>,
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
