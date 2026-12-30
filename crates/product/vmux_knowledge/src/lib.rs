#[cfg(feature = "host")]
pub use graph::{
    KnowledgeBacklink, KnowledgeBrokenLink, KnowledgeGraphPlugin, KnowledgeIndex, KnowledgeReady,
    KnowledgeResolvedLink, KnowledgeSearchHit, LiveKnowledge, MaterializeKnowledge,
    RetireKnowledge,
};
#[cfg(feature = "host")]
pub use host::{ExpandedKnowledgeDirs, KnowledgePlugin};
#[cfg(feature = "host")]
pub use markdown::Frontmatter;
pub use markdown::MarkdownMetadata;
#[cfg(feature = "host")]
pub use rename::{
    ApplyKnowledgeRename, KnowledgeRenameComplete, KnowledgeRenamePlugin, KnowledgeRenamePrepared,
    PrepareKnowledgeRename,
};
#[cfg(feature = "host")]
pub use storage::{
    KnowledgeEnvConfig, KnowledgeVault, MemoriesDir, PatchedVaultNote, RawNote, RawSnapshot,
    SkillsDir, UserKnowledgeVault, VaultIo, WrittenVaultNote,
};
#[cfg(feature = "host")]
pub use tool::KnowledgeToolPlugin;
pub use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind, KnowledgeReference};
pub use vmux_markdown::{DocumentLink, LinkSyntax};

#[vmux_manifest::manifest]
pub struct Feature;

#[cfg(feature = "host")]
mod host;
mod markdown;
pub mod outline;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod tool;

#[cfg(feature = "host")]
mod graph;
#[cfg(feature = "host")]
mod rename;
