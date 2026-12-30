use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Component, Entity, In, IntoScheduleConfigs, IntoSystem, Query};
use bevy_ecs::schedule::common_conditions::any_with_component;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_ecs::ToolCallSet;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_tool::{AddedTool, CommandCall, ToolInputPlugin};

pub struct ExtensionToolPlugin;

impl Plugin for ExtensionToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<BrowserInstallExtension>::default(),
        ))
        .add_systems(
            Update,
            encode_install
                .pipe(apply_invocations)
                .in_set(ToolCallSet::Dispatch)
                .run_if(any_with_component::<BrowserInstallExtension>),
        );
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
    requests: Query<(Entity, &BrowserInstallExtension), AddedTool<BrowserInstallExtension>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let command = if args.source.trim().is_empty() {
            Err("browser_install_extension.source is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentBrowserInstallExtension {
                source: args.source.clone(),
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn apply_invocations(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, command) in outcomes {
        commands.entity(entity).insert(CommandCall(command));
    }
}
