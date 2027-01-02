pub use agent_config::AgentEnvConfig;
pub(crate) use agent_config::{AgentConfigPaths, ProcessAgentEnv};
pub use snapshot::{RawNote, RawSnapshot};
pub(crate) use vault::{EnsuredVault, EnsuredVaultRepository};
pub use vault::{
    MemoriesDir, OpenedVaultNote, PatchedVaultNote, SkillsDir, UserVault, Vault, VaultIo,
    WrittenVaultNote,
};

mod agent_config;
mod memories;
mod snapshot;
mod vault;
