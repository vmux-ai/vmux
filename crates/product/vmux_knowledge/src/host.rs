use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::page::PageManifestPlugin;
use vmux_store::snapshot::SaveEntity;

pub(crate) use agent::{
    AgentListKnowledge, AgentOutlineKnowledge, AgentPatchKnowledge, AgentReadKnowledge,
    AgentSearchKnowledge, AgentWriteKnowledge,
};

mod agent;
mod bridge;
mod index;

#[vmux_page::page]
pub struct KnowledgePlugin;

impl Plugin for KnowledgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PageManifestPlugin::new(Self::manifest()))
            .add_plugins((
                crate::KnowledgeGraphPlugin,
                crate::KnowledgeToolPlugin,
                agent::KnowledgeAgentPlugin,
                bridge::KnowledgeBridgePlugin,
                index::KnowledgeIndexPlugin,
                WorkspaceStoredPlugin::<ExpandedKnowledgeDirs>::default(),
            ));
    }
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::knowledge"]
#[require(SaveEntity)]
pub struct ExpandedKnowledgeDirs(pub Vec<String>);
