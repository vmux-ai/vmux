#[cfg(not(target_os = "ios"))]
pub use driver::{KnowledgeVault, RawNote, RawSnapshot, VaultIo};
#[cfg(not(target_os = "ios"))]
pub use graph::{
    KnowledgeBacklink, KnowledgeBrokenLink, KnowledgeGraph, KnowledgeGraphPlugin, KnowledgeIndex,
    KnowledgeReady, KnowledgeResolvedLink, KnowledgeSearchHit, LiveKnowledge, MaterializeKnowledge,
    RetireKnowledge,
};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::KnowledgePlugin;
#[cfg(not(target_os = "ios"))]
pub use markdown::Frontmatter;
pub use markdown::MarkdownMetadata;
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use rename::{
    ApplyKnowledgeRename, KnowledgeRenameComplete, KnowledgeRenamePlugin, KnowledgeRenamePrepared,
    PrepareKnowledgeRename,
};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use tool::KnowledgeToolPlugin;
pub use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind, KnowledgeReference};
pub use vmux_markdown::{DocumentLink, LinkSyntax};

#[vmux_feature::manifest]
pub struct Feature;

#[cfg(not(target_os = "ios"))]
mod driver;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
mod markdown;
pub mod outline;
#[cfg(not(target_os = "ios"))]
mod platform;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod tool;

#[cfg(not(target_os = "ios"))]
mod graph;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod rename;
