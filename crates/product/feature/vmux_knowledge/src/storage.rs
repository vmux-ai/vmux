#[cfg(feature = "host")]
pub use agent_config::KnowledgeEnvConfig;
#[cfg(feature = "host")]
pub(crate) use agent_config::{AgentConfigPaths, ProcessKnowledgeEnv};
pub use snapshot::{RawNote, RawSnapshot};
pub(crate) use vault::{EnsuredVault, EnsuredVaultRepository, OpenedVaultNote};
pub use vault::{
    KnowledgeVault, MemoriesDir, PatchedVaultNote, SkillsDir, UserKnowledgeVault, VaultIo,
    WrittenVaultNote,
};

#[cfg(feature = "host")]
mod agent_config;
mod memories;
mod snapshot;
mod vault;
