use bevy_ecs::prelude::*;
use serde::Deserialize;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PolicyLoaded;

#[derive(Deserialize)]
pub(crate) struct AgentPolicies {
    pub(crate) acp_registry: AcpRegistryPolicy,
    pub(crate) acp_workspace: AcpWorkspacePolicy,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct AcpRegistryPolicy {
    pub(crate) url: String,
}

#[derive(Component, Clone, Deserialize)]
pub(crate) struct AcpWorkspacePolicy {
    pub(crate) cli_index: String,
    pub(crate) unbound: String,
    pub(crate) pending_worktree: String,
    pub(crate) repository_needs_worktree: String,
}

#[cfg(test)]
impl AcpWorkspacePolicy {
    pub(crate) fn bundled() -> Self {
        crate::Feature::MANIFEST
            .manifest()
            .policies
            .parse::<AgentPolicies>()
            .unwrap()
            .unwrap()
            .acp_workspace
    }
}
