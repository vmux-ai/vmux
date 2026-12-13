use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, JsonValue};
use vmux_ecs::agent::{
    AgentCommandResponse, AgentRequestAppExt, AgentRequestMessage, AgentRequestRouteSet,
};

use super::{AppSettings, SettingsSaveRequest};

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
        app.add_agent_request::<AgentUpdateSettings>()
            .add_systems(Update, update_settings.after(AgentRequestRouteSet));
    }
}

fn update_settings(
    mut requests: MessageReader<AgentRequestMessage<AgentUpdateSettings>>,
    mut settings: ResMut<AppSettings>,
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
        if request.origin.is_agent() && AgentSettingGuard(path).is_restricted() {
            responses.write(request.reply.response(AgentCommandResult::Error(format!(
                "update_settings: {path} can only be changed in Settings"
            ))));
            continue;
        }
        let result = match serde_json::Value::try_from(&request.payload.value) {
            Ok(value) => {
                let mut updated = (*settings).clone();
                match crate::AppSettingsMut(&mut updated).apply_update(path, value) {
                    Ok(()) => {
                        if request.origin.is_agent()
                            && AgentSettingGuard::changed_restricted(&settings, &updated)
                        {
                            AgentCommandResult::Error(format!(
                                "update_settings: {path} can only be changed in Settings"
                            ))
                        } else {
                            *settings = updated;
                            save.write(SettingsSaveRequest);
                            AgentCommandResult::Ok
                        }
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

struct AgentSettingGuard<'a>(&'a str);

impl AgentSettingGuard<'_> {
    fn is_restricted(&self) -> bool {
        let path = self.0;
        matches!(
            path,
            "agent"
                | "terminal"
                | "editor"
                | "spaces"
                | "auto_update"
                | "update_channel"
                | "recording"
        ) || path.starts_with("agent.acp")
            || path.starts_with("agent.allow_run_placement_override")
            || path.starts_with("terminal.shell")
            || path.starts_with("terminal.themes")
            || path.starts_with("editor.lsp")
            || path.starts_with("recording.")
            || (path.starts_with("spaces.") && path.ends_with(".offline_only"))
    }

    fn changed_restricted(before: &AppSettings, after: &AppSettings) -> bool {
        before.agent.allow_run_placement_override != after.agent.allow_run_placement_override
            || before.agent.acp != after.agent.acp
            || before.terminal.as_ref().map(|t| &t.shell)
                != after.terminal.as_ref().map(|t| &t.shell)
            || serde_json::to_value(before.terminal.as_ref().map(|t| &t.themes)).ok()
                != serde_json::to_value(after.terminal.as_ref().map(|t| &t.themes)).ok()
            || serde_json::to_value(&before.editor.lsp).ok()
                != serde_json::to_value(&after.editor.lsp).ok()
            || before.auto_update != after.auto_update
            || before.update_channel != after.update_channel
            || serde_json::to_value(&before.recording).ok()
                != serde_json::to_value(&after.recording).ok()
            || after.spaces.iter().any(|(id, space)| {
                before
                    .spaces
                    .get(id)
                    .is_some_and(|old| old.offline_only != space.offline_only)
            })
            || before
                .spaces
                .iter()
                .any(|(id, old)| old.offline_only && !after.spaces.contains_key(id))
    }
}
