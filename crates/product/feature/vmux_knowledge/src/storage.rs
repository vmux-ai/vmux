#[cfg(feature = "host")]
pub use agent_config::KnowledgeEnvConfig;
#[cfg(feature = "host")]
pub(crate) use agent_config::{AgentConfigPaths, ProcessKnowledgeEnv};
pub use snapshot::{RawNote, RawSnapshot};
pub(crate) use vault::VaultNoteOpener;
pub use vault::{KnowledgeVault, VaultIo};

#[cfg(feature = "host")]
mod agent_config;
mod memories;
mod snapshot;
mod vault;
