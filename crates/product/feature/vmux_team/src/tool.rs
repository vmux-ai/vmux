use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::any_with_component;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_ecs::ToolCallSet;
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{AddedTool, ToolCommand, ToolInputPlugin};

use crate::AgentRenameProfile;

pub struct TeamToolPlugin;

impl Plugin for TeamToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<RenameProfileTool>::default(),
        ))
        .add_systems(
            Update,
            rename_profile
                .pipe(apply_invocations)
                .in_set(ToolCallSet::Dispatch)
                .run_if(any_with_component::<RenameProfileTool>),
        );
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameProfileTool {
    name: String,
}

fn rename_profile(
    requests: Query<(Entity, &RenameProfileTool), AddedTool<RenameProfileTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let name = args.name.trim();
        let command = if name.is_empty() {
            Err("rename_profile.name is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentRenameProfile {
                name: name.to_string(),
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
        commands.entity(entity).insert(ToolCommand(command));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::JsonArguments;
    use vmux_tool::{
        ToolCatalog, ToolCatalogRequest, ToolDispatchError, ToolInvocation, ToolRegistryPlugin,
    };

    struct TeamToolFixture;

    impl TeamToolFixture {
        fn app() -> App {
            let mut app = App::new();
            app.add_plugins((ToolRegistryPlugin, TeamToolPlugin));
            app.update();
            app
        }

        fn definitions() -> Vec<String> {
            let mut app = Self::app();
            let request = app.world_mut().spawn(ToolCatalogRequest).id();
            app.update();
            app.world_mut()
                .entity_mut(request)
                .take::<ToolCatalog>()
                .unwrap()
                .0
                .into_iter()
                .map(|definition| definition.name)
                .collect()
        }

        fn dispatch(arguments: serde_json::Value) -> Result<AgentRequest, String> {
            let mut app = Self::app();
            let request = app
                .world_mut()
                .spawn((
                    Name::new("rename_profile"),
                    JsonArguments(arguments),
                    ToolInvocation,
                ))
                .id();
            app.update();
            if let Some(command) = app.world_mut().entity_mut(request).take::<ToolCommand>() {
                return command.0;
            }
            let error = app
                .world_mut()
                .entity_mut(request)
                .take::<ToolDispatchError>()
                .unwrap();
            Err(error.0)
        }
    }

    #[test]
    fn manifest_registers_team_tools() {
        assert_eq!(TeamToolFixture::definitions(), ["rename_profile"]);
    }

    #[test]
    fn rename_profile_dispatches_trimmed_name() {
        assert_eq!(
            TeamToolFixture::dispatch(serde_json::json!({"name": "  Junichi  "})),
            AgentRequest::try_from(AgentPayload(&AgentRenameProfile {
                name: "Junichi".to_string(),
            }))
        );
        assert!(TeamToolFixture::dispatch(serde_json::json!({"name": "  "})).is_err());
    }
}
