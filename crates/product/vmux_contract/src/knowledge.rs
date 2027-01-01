use std::path::PathBuf;

use bevy_ecs::prelude::*;
#[cfg(feature = "knowledge")]
use bevy_reflect::Reflect;
#[cfg(feature = "contracts")]
use vmux_api::knowledge::KnowledgeReference;
#[cfg(feature = "knowledge")]
use vmux_store::snapshot::SaveEntity;

#[cfg(feature = "knowledge")]
pub use agent::KnowledgeAgentPlugin;
#[cfg(feature = "knowledge")]
pub use bridge::KnowledgeBridgePlugin;
#[cfg(feature = "knowledge")]
pub use tool::KnowledgeToolPlugin;

#[cfg(feature = "knowledge")]
mod agent;
#[cfg(feature = "knowledge")]
mod bridge;
#[cfg(feature = "knowledge")]
mod tool;

pub const KNOWLEDGE_PAGE_URL: &str = "vmux://knowledge/";

#[cfg(feature = "knowledge")]
#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::knowledge"]
#[require(SaveEntity)]
pub struct ExpandedKnowledgeDirs(pub Vec<String>);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveKnowledgeVault {
    pub root: PathBuf,
    pub loaded: bool,
    pub revision: u64,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct CreateKnowledgeNoteRequest {
    #[event_target]
    pub entity: Entity,
    pub path: PathBuf,
    pub title: String,
    pub line: Option<u32>,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct KnowledgeNoteCreated {
    #[event_target]
    pub entity: Entity,
    pub result: Result<PathBuf, String>,
    pub line: Option<u32>,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct PrepareVaultRename {
    #[event_target]
    pub entity: Entity,
    pub root: PathBuf,
    pub old: PathBuf,
    pub new: PathBuf,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct VaultRenamePrepared {
    #[event_target]
    pub entity: Entity,
    pub result: Result<(), String>,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct ApplyVaultRename {
    #[event_target]
    pub entity: Entity,
    pub old: PathBuf,
    pub new: PathBuf,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct VaultRenameCompleted {
    #[event_target]
    pub entity: Entity,
    pub result: Result<(), String>,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct CancelVaultRename {
    #[event_target]
    pub entity: Entity,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct KnowledgeCompletionRequest {
    #[event_target]
    pub entity: Entity,
    pub path: PathBuf,
    pub prefix: String,
    pub limit: usize,
    pub replace_from_col: u32,
    pub line: u32,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct KnowledgeCompletionResponse {
    #[event_target]
    pub entity: Entity,
    pub entries: Vec<(String, String)>,
    pub replace_from_col: u32,
    pub line: u32,
}

#[cfg(feature = "contracts")]
#[derive(EntityEvent, Clone, Debug)]
pub struct ResolveNoteGraphRequest {
    #[event_target]
    pub entity: Entity,
    pub path: PathBuf,
    pub links: Vec<(bool, String)>,
}

#[cfg(feature = "contracts")]
#[derive(EntityEvent, Clone, Debug)]
pub struct NoteGraphResolved {
    #[event_target]
    pub entity: Entity,
    pub path: PathBuf,
    pub links: Vec<(PathBuf, String, Option<u32>, bool)>,
    pub references: Vec<KnowledgeReference>,
}
