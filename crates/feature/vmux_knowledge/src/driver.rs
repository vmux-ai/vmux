pub use markdown::{MarkdownMetadata, WikiLink};
#[cfg(host)]
pub use snapshot::{RawNote, RawSnapshot};
#[cfg(host)]
pub use vault::{Frontmatter, KnowledgeVault};

#[cfg(all(host, feature = "host"))]
mod agent_config;
mod markdown;
#[cfg(all(host, feature = "host"))]
pub(crate) mod rename;
#[cfg(host)]
mod snapshot;
#[cfg(host)]
mod vault;
