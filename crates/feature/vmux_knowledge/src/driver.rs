#[cfg(host)]
pub(crate) use markdown::LinkCodec;
pub use markdown::MarkdownMetadata;
#[cfg(host)]
pub use snapshot::{RawNote, RawSnapshot};
#[cfg(host)]
pub use vault::{Frontmatter, KnowledgeVault};
pub use vmux_markdown::{DocumentLink, LinkSyntax};

#[cfg(all(host, feature = "host"))]
mod agent_config;
mod markdown;
#[cfg(all(host, feature = "host"))]
pub(crate) mod rename;
#[cfg(host)]
mod snapshot;
#[cfg(host)]
mod vault;
