use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_contract::AgentOpenBeside;
use vmux_ecs::{ProcessAnchor, ToolCallSet};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_tool::{AddedTool, CommandCall, QueryCall, QueryHandled, QueryRequest, ToolInputPlugin};
use vmux_transport::ServiceRequest;

#[vmux_api::agent(Copy, Eq)]
pub(crate) struct AgentVaultStatus;

pub struct VaultToolPlugin;

impl Plugin for VaultToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<VaultStatusTool>::default(),
            ToolInputPlugin::<OpenVaultTool>::default(),
        ))
        .add_message::<QueryRequest>()
        .add_message::<QueryHandled>()
        .add_message::<ServiceRequest>()
        .add_systems(Update, (status, open).in_set(ToolCallSet::Dispatch));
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

fn status(mut commands: Commands, calls: Populated<Entity, AddedTool<VaultStatusTool>>) {
    for request in &calls {
        commands
            .entity(request)
            .insert(QueryCall(AgentRequest::try_from(AgentPayload(
                &AgentVaultStatus,
            ))));
    }
}

fn open(
    mut commands: Commands,
    requests: Populated<
        (Entity, &Name, Option<&ProcessAnchor>, &OpenVaultTool),
        Added<OpenVaultTool>,
    >,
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
        commands.entity(entity).insert(CommandCall(command));
    }
}
