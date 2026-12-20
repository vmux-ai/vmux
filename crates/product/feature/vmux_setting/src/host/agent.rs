use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, JsonValue};
use vmux_ecs::agent::{
    AgentCommandResponse, AgentRequestAppExt, AgentRequestMessage, AgentRequestRouteSet,
};
use vmux_feature::settings::SettingsRegistry;

use super::{SettingsDocument, SettingsPatch, SettingsSaveRequest, SettingsSyncSet};

#[vmux_api::agent]
pub(super) struct AgentUpdateSettings {
    pub path: String,
    pub value: JsonValue,
}

#[vmux_api::agent(Copy, Eq)]
pub(super) struct AgentGetSettings;

pub(super) struct AgentSettingsPlugin;

impl Plugin for AgentSettingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_agent_request::<AgentUpdateSettings>().add_systems(
            Update,
            update_settings
                .after(AgentRequestRouteSet)
                .after(SettingsSyncSet::Pull)
                .before(SettingsSyncSet::Push),
        );
    }
}

fn update_settings(
    mut requests: MessageReader<AgentRequestMessage<AgentUpdateSettings>>,
    registry: Res<SettingsRegistry>,
    mut document: ResMut<SettingsDocument>,
    mut save: MessageWriter<SettingsSaveRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let path = request.payload.path.trim();
        if path.is_empty() {
            responses.write(request.reply.response(AgentCommandResult::Error(
                "update_settings.path is empty".to_string(),
            )));
            continue;
        }
        let result = match serde_json::Value::try_from(&request.payload.value) {
            Ok(value) => {
                let patch = SettingsPatch {
                    path: path.to_string(),
                    value,
                    from_agent: request.origin.is_agent(),
                };
                match patch.apply(&registry, &mut document) {
                    Ok(()) => {
                        save.write(SettingsSaveRequest);
                        AgentCommandResult::Ok
                    }
                    Err(message) => AgentCommandResult::Error(message),
                }
            }
            Err(error) => {
                AgentCommandResult::Error(format!("update_settings: invalid JSON value: {error}"))
            }
        };
        responses.write(request.reply.response(result));
    }
}
