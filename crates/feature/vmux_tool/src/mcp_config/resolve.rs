use std::collections::BTreeMap;

use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use vmux_api::protocol::ManagedMcpServer;

use super::{McpConfigFile, McpConfigScope, McpServerOverride, McpServerSpec, McpTrustStore};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpResolvedServer {
    pub id: String,
    pub spec: McpServerSpec,
    pub source: McpConfigScope,
    pub enabled: bool,
    pub trusted: bool,
    pub repo_root: Option<String>,
    pub digest: Option<String>,
}

impl McpResolvedServer {
    pub fn to_managed_for_agent(
        &self,
        agent_id: &str,
        env_lookup: impl Fn(&str) -> Option<String>,
    ) -> Option<ManagedMcpServer> {
        if !self.enabled || !self.trusted || !self.spec.matches_agent(agent_id) {
            return None;
        }
        Some(self.spec.to_managed(&self.id, env_lookup))
    }

    pub fn detail(&self, external_sources: &str, conflict: bool) -> String {
        let transport = self.spec.transport_label();
        let target = self.spec.target_summary();
        let scope = self.source.label();
        let mut parts = vec![transport.to_string(), scope.to_string()];
        if !target.is_empty() {
            parts.push(target);
        }
        if !self.trusted {
            parts.push("untrusted".to_string());
        } else if !self.enabled {
            parts.push("disabled".to_string());
        }
        if conflict {
            parts.push(format!("conflicts in {external_sources}"));
        } else if !external_sources.is_empty() {
            parts.push(format!("also in {external_sources}"));
        }
        parts.join(" · ")
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct McpLayerInput {
    pub legacy: McpConfigFile,
    pub global: McpConfigFile,
    pub profile: McpConfigFile,
    pub project: McpConfigFile,
    pub primary_local: McpConfigFile,
    pub worktree_local: McpConfigFile,
    pub trust: McpTrustStore,
    pub repo_root: Option<String>,
    pub diagnostics: Vec<String>,
}

impl McpLayerInput {
    pub fn resolve_managed(
        &self,
        agent_id: &str,
        env_lookup: impl Fn(&str) -> Option<String>,
    ) -> (Vec<McpResolvedServer>, Vec<ManagedMcpServer>) {
        let servers = self.resolve();
        let mut managed = Vec::new();
        for server in &servers {
            if let Some(item) = server.to_managed_for_agent(agent_id, &env_lookup) {
                managed.push(item);
            }
        }
        (servers, managed)
    }

    pub fn resolve(&self) -> Vec<McpResolvedServer> {
        let mut resolved = BTreeMap::<String, McpResolvedServer>::new();
        for (layer, scope, trust_gated) in [
            (&self.legacy, McpConfigScope::LegacyTools, false),
            (&self.global, McpConfigScope::Global, false),
            (&self.profile, McpConfigScope::Profile, false),
            (&self.project, McpConfigScope::Project, true),
            (&self.primary_local, McpConfigScope::ProjectLocal, false),
            (&self.worktree_local, McpConfigScope::ProjectLocal, false),
        ] {
            self.apply_layer(&mut resolved, layer, scope, trust_gated);
        }
        resolved.into_values().collect()
    }

    fn apply_layer(
        &self,
        resolved: &mut BTreeMap<String, McpResolvedServer>,
        layer: &McpConfigFile,
        scope: McpConfigScope,
        trust_gated: bool,
    ) {
        for (id, entry) in &layer.servers {
            if id == "vmux" || id.trim().is_empty() {
                continue;
            }
            match entry {
                McpServerOverride::Define(spec) => {
                    if spec.validate().is_err() {
                        continue;
                    }
                    let (trusted, digest, repo_root) = if trust_gated {
                        self.trust.evaluate(&self.repo_root, id, entry)
                    } else {
                        (true, None, None)
                    };
                    resolved.insert(
                        id.clone(),
                        McpResolvedServer {
                            id: id.clone(),
                            enabled: spec.is_enabled(),
                            spec: spec.clone(),
                            source: scope,
                            trusted,
                            repo_root,
                            digest,
                        },
                    );
                }
                McpServerOverride::Enable => {
                    if let Some(existing) = resolved.get_mut(id) {
                        existing.enabled = true;
                        existing.spec.set_enabled(true);
                        existing.source = scope;
                    }
                }
                McpServerOverride::Disable => {
                    if let Some(existing) = resolved.get_mut(id) {
                        existing.enabled = false;
                        existing.spec.set_enabled(false);
                        existing.source = scope;
                    }
                }
                McpServerOverride::Patch(patch) => {
                    let Some(existing) = resolved.get_mut(id) else {
                        continue;
                    };
                    existing.spec.apply_patch(patch);
                    existing.enabled = existing.spec.is_enabled();
                    existing.source = scope;
                    if trust_gated {
                        let (approved, entry_digest, repo_root) =
                            self.trust.evaluate(&self.repo_root, id, entry);
                        existing.trusted = approved;
                        existing.digest = entry_digest;
                        existing.repo_root = repo_root;
                    }
                }
            }
        }
    }
}
