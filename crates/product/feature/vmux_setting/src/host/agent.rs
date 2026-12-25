use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, JsonValue};
use vmux_ecs::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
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
        app.add_plugins(AgentRequestRoutePlugin::<AgentUpdateSettings>::default())
            .add_systems(
                Update,
                update_settings
                    .pipe(apply_updates)
                    .after(AgentRequestRouteSet)
                    .after(SettingsSyncSet::Pull)
                    .before(SettingsSyncSet::Push)
                    .run_if(on_message::<AgentRequestMessage<AgentUpdateSettings>>),
            );
    }
}

fn update_settings(
    mut requests: MessageReader<AgentRequestMessage<AgentUpdateSettings>>,
    registry: Res<SettingsRegistry>,
    mut document: ResMut<SettingsDocument>,
) -> (bool, Vec<AgentCommandResponse>) {
    let mut should_save = false;
    let mut responses = Vec::new();
    for request in requests.read() {
        let path = request.payload.path.trim();
        if path.is_empty() {
            responses.push(request.reply.response(AgentCommandResult::Error(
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
                        should_save = true;
                        AgentCommandResult::Ok
                    }
                    Err(message) => AgentCommandResult::Error(message),
                }
            }
            Err(error) => {
                AgentCommandResult::Error(format!("update_settings: invalid JSON value: {error}"))
            }
        };
        responses.push(request.reply.response(result));
    }
    (should_save, responses)
}

fn apply_updates(
    In((should_save, outcomes)): In<(bool, Vec<AgentCommandResponse>)>,
    mut save: MessageWriter<SettingsSaveRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    if should_save {
        save.write(SettingsSaveRequest);
    }
    for response in outcomes {
        responses.write(response);
    }
}
