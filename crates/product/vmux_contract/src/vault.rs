pub use agent::VaultAgentPlugin;
pub use tool::VaultToolPlugin;

pub const VAULT_PAGE_URL: &str = "vmux://vault/";

#[vmux_api::agent(Copy, Eq)]
pub struct AgentVaultStatus;

mod agent;
mod tool;
