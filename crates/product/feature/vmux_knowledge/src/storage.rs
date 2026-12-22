#[cfg(feature = "host")]
pub(crate) use agent_config::AgentConfigPaths;
pub use snapshot::{RawNote, RawSnapshot};
pub use vault::{KnowledgeVault, VaultIo};

#[cfg(feature = "host")]
mod agent_config;
mod memories;
mod snapshot;
mod vault;
