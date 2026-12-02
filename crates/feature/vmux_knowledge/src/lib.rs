#[cfg(host)]
pub use driver::{KnowledgeVault, RawNote, RawSnapshot};
#[cfg(host)]
pub use graph::{
    KnowledgeBacklink, KnowledgeBrokenLink, KnowledgeGraph, KnowledgeGraphPlugin, KnowledgeIndex,
    KnowledgeReady, KnowledgeResolvedLink, KnowledgeSearchHit, LiveKnowledge, MaterializeKnowledge,
    RetireKnowledge,
};
#[cfg(all(host, feature = "host"))]
pub use host::KnowledgePlugin;
#[cfg(host)]
pub use markdown::Frontmatter;
pub use markdown::MarkdownMetadata;
#[cfg(all(host, feature = "host"))]
pub use rename::{
    ApplyKnowledgeRename, KnowledgeRenameComplete, KnowledgeRenamePlugin, KnowledgeRenamePrepared,
    PrepareKnowledgeRename,
};
#[cfg(all(host, feature = "host"))]
pub use tool::KnowledgeToolPlugin;
pub use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind, KnowledgeReference};
pub use vmux_markdown::{DocumentLink, LinkSyntax};

pub struct Feature;

impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

#[cfg(host)]
mod driver;
#[cfg(all(host, feature = "host"))]
mod host;
mod markdown;
#[cfg(all(host, feature = "host"))]
mod tool;

#[cfg(host)]
mod graph;
#[cfg(all(host, feature = "host"))]
mod rename;
