use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::AgentCommandResult;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
    CommandOrigin,
};
use vmux_manifest::settings::{
    SettingsDocument, SettingsPatch, SettingsPatchApplied, SettingsRegistry, SettingsSaveRequest,
    SettingsSyncSet,
};

use crate::settings_tool::AgentUpdateSettings;

pub(super) struct SettingsUpdatePlugin;

impl Plugin for SettingsUpdatePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(AgentRequestRoutePlugin::<AgentUpdateSettings>::default())
            .add_systems(
                Update,
                update_settings
                    .pipe(apply_updates)
                    .after(AgentRequestRouteSet)
                    .after(SettingsSyncSet::Pull)
                    .before(SettingsSyncSet::Push),
            );
    }
}

fn update_settings(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentUpdateSettings>>,
    registries: Query<&SettingsRegistry>,
    mut documents: Query<&mut SettingsDocument>,
) -> (bool, Vec<AgentCommandResponse>) {
    let mut should_save = false;
    let mut responses = Vec::new();
    let Some(registry) = registries.iter().next() else {
        for request in requests.read() {
            responses.push(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error("settings registry unavailable".to_string()),
            )));
        }
        return (false, responses);
    };
    let Some(mut document) = documents.iter_mut().next() else {
        for request in requests.read() {
            responses.push(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error("settings unavailable".to_string()),
            )));
        }
        return (false, responses);
    };
    for request in requests.read() {
        let path = request.payload.path.trim();
        if path.is_empty() {
            responses.push(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error("update_settings.path is empty".to_string()),
            )));
            continue;
        }
        let result = match serde_json::Value::try_from(&request.payload.value) {
            Ok(value) => {
                let patch = SettingsPatch {
                    path: path.to_string(),
                    value,
                    from_agent: matches!(request.origin, CommandOrigin::Agent { .. }),
                };
                match SettingsPatchApplied::try_from((registry, &mut *document, patch)) {
                    Ok(SettingsPatchApplied) => {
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
        responses.push(AgentCommandResponse::from((request.reply, result)));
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
