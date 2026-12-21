use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_ecs::store::StoreAppExt;

pub(crate) use agent::{
    AgentListKnowledge, AgentOutlineKnowledge, AgentPatchKnowledge, AgentReadKnowledge,
    AgentSearchKnowledge, AgentWriteKnowledge,
};

mod agent;
mod index;

#[vmux_page::page]
pub struct KnowledgePlugin;

impl Plugin for KnowledgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_ecs::page::PageManifestOps(&Self::manifest()).plugin())
            .add_plugins((
                crate::KnowledgeGraphPlugin,
                crate::KnowledgeToolPlugin,
                agent::KnowledgeAgentPlugin,
                index::KnowledgeIndexPlugin,
            ))
            .register_stored::<ExpandedKnowledgeDirs>();
    }
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::knowledge"]
#[require(moonshine_save::prelude::Save)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub(crate) struct ExpandedKnowledgeDirs(Vec<String>);
