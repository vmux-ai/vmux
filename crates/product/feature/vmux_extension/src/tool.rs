use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Component, Entity, IntoScheduleConfigs, Query};
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{AddedTool, ToolCommand, ToolDispatchSet};

pub struct ExtensionToolPlugin;

impl Plugin for ExtensionToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_systems(Update, encode_install.in_set(ToolDispatchSet));
    }
}

#[vmux_api::agent]
pub(crate) struct AgentBrowserInstallExtension {
    pub(crate) source: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserInstallExtension {
    source: String,
}

fn encode_install(
    mut commands: Commands,
    requests: Query<(Entity, &BrowserInstallExtension), AddedTool<BrowserInstallExtension>>,
) {
    for (entity, args) in &requests {
        let command = if args.source.trim().is_empty() {
            Err("browser_install_extension.source is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentBrowserInstallExtension {
                source: args.source.clone(),
            }))
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}
