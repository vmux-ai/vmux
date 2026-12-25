use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{AgentOpenBeside, ProcessAnchor, ToolCallSet};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, ToolCommand, ToolInputPlugin, ToolQuery, ToolQueryHandled, ToolQueryRequest,
};

#[vmux_api::agent(Copy, Eq)]
pub(crate) struct AgentVaultStatus;

pub struct VaultToolPlugin;

impl Plugin for VaultToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<VaultStatusTool>::default(),
            ToolInputPlugin::<OpenVaultTool>::default(),
        ))
        .add_message::<ToolQueryRequest>()
        .add_message::<ToolQueryHandled>()
        .add_message::<ServiceRequest>()
        .add_systems(
            Update,
            (
                status.run_if(any_with_component::<VaultStatusTool>),
                open.run_if(any_with_component::<OpenVaultTool>),
            )
                .in_set(ToolCallSet::Dispatch),
        );
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct VaultStatusTool {}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum VaultProvider {
    Overview,
    Github,
    CloudFolder,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenVaultTool {
    provider: Option<VaultProvider>,
}

fn status(mut commands: Commands, calls: Query<Entity, AddedTool<VaultStatusTool>>) {
    for request in &calls {
        commands
            .entity(request)
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentVaultStatus,
            ))));
    }
}

fn open(
    mut commands: Commands,
    requests: Query<(Entity, &Name, Option<&ProcessAnchor>, &OpenVaultTool), Added<OpenVaultTool>>,
) {
    for (entity, name, anchor, args) in &requests {
        let command = anchor
            .map(|anchor| anchor.0)
            .ok_or_else(|| {
                format!(
                    "{} requires an agent anchor (not available to this client)",
                    name.as_str()
                )
            })
            .and_then(|anchor| {
                let url = match args.provider.as_ref().unwrap_or(&VaultProvider::Overview) {
                    VaultProvider::Overview => crate::VaultPlugin::url().to_string(),
                    VaultProvider::Github => {
                        format!("{}?provider=github", crate::VaultPlugin::url())
                    }
                    VaultProvider::CloudFolder => {
                        format!("{}?provider=cloud_folder", crate::VaultPlugin::url())
                    }
                };
                AgentRequest::try_from(AgentPayload(&AgentOpenBeside {
                    anchor: Some(anchor),
                    target: None,
                    direction: None,
                    url,
                    focus: true,
                }))
            });
        commands.entity(entity).insert(ToolCommand(command));
    }
}
