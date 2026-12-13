use std::collections::BTreeMap;

use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use vmux_api::protocol::{ManagedMcpServer, ManagedMcpTransport};

use super::{
    McpAuthSpec, McpConfigFile, McpConfigScope, McpServerOverride, McpServerSpec, McpTrustStore,
};

impl McpServerSpec {
    pub fn to_managed(
        &self,
        name: &str,
        env_lookup: impl Fn(&str) -> Option<String>,
    ) -> ManagedMcpServer {
        match self {
            Self::Stdio {
                command,
                args,
                env,
                cwd,
                disclosure,
                ..
            } => ManagedMcpServer {
                name: name.to_string(),
                transport: ManagedMcpTransport::Stdio,
                command: Some(command.clone()),
                args: args.clone(),
                env: env
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
                cwd: cwd.clone(),
                url: None,
                headers: Vec::new(),
                oauth: false,
                disclosure: (*disclosure).into(),
            },
            Self::Http {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                disclosure,
                ..
            }
            | Self::Sse {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                disclosure,
                ..
            } => ManagedMcpServer {
                name: name.to_string(),
                transport: match self {
                    Self::Http { .. } => ManagedMcpTransport::Http,
                    _ => ManagedMcpTransport::Sse,
                },
                command: None,
                args: Vec::new(),
                env: Vec::new(),
                cwd: None,
                url: Some(url.clone()),
                headers: Self::resolve_headers(
                    headers,
                    header_env,
                    bearer_token_env_var.as_deref(),
                    env_lookup,
                ),
                oauth: matches!(auth, McpAuthSpec::OAuth { .. }),
                disclosure: (*disclosure).into(),
            },
        }
    }

    fn resolve_headers(
        headers: &BTreeMap<String, String>,
        header_env: &BTreeMap<String, String>,
        bearer_token_env_var: Option<&str>,
        env_lookup: impl Fn(&str) -> Option<String>,
    ) -> Vec<(String, String)> {
        let mut resolved = headers.clone();
        for (header, variable) in header_env {
            if let Some(value) = env_lookup(variable) {
                resolved.retain(|existing, _| !existing.eq_ignore_ascii_case(header));
                resolved.insert(header.clone(), value);
            }
        }
        if let Some(variable) = bearer_token_env_var
            && let Some(value) = env_lookup(variable)
        {
            resolved.retain(|existing, _| !existing.eq_ignore_ascii_case("authorization"));
            resolved.insert("Authorization".to_string(), format!("Bearer {value}"));
        }
        resolved.into_iter().collect()
    }
}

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

    pub fn summary(&self) -> String {
        let mut parts = vec![self.spec.transport_label().to_string()];
        let target = self.spec.target_summary();
        if !target.is_empty() {
            parts.push(target);
        }
        match &self.spec {
            McpServerSpec::Http {
                bearer_token_env_var,
                auth,
                ..
            }
            | McpServerSpec::Sse {
                bearer_token_env_var,
                auth,
                ..
            } => {
                if let Some(var) = bearer_token_env_var.as_deref().filter(|v| !v.is_empty()) {
                    parts.push(format!("${var}"));
                } else if matches!(auth, McpAuthSpec::OAuth { .. }) {
                    parts.push("OAuth".to_string());
                }
            }
            McpServerSpec::Stdio { .. } => {}
        }
        parts.join(" · ")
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

pub struct McpLayerInputOps<'a>(pub &'a McpLayerInput);

impl McpLayerInputOps<'_> {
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
        let applicator = McpLayerApplicator(self.0);
        for (layer, scope, trust_gated) in [
            (&self.0.legacy, McpConfigScope::LegacyTools, false),
            (&self.0.global, McpConfigScope::Global, false),
            (&self.0.profile, McpConfigScope::Profile, false),
            (&self.0.project, McpConfigScope::Project, true),
            (&self.0.primary_local, McpConfigScope::ProjectLocal, true),
            (&self.0.worktree_local, McpConfigScope::ProjectLocal, true),
        ] {
            applicator.apply_layer(&mut resolved, layer, scope, trust_gated);
        }
        resolved.into_values().collect()
    }
}

struct McpLayerApplicator<'a>(&'a McpLayerInput);

impl McpLayerApplicator<'_> {
    fn apply_layer(
        &self,
        resolved: &mut BTreeMap<String, McpResolvedServer>,
        layer: &McpConfigFile,
        scope: McpConfigScope,
        trust_gated: bool,
    ) {
        for (id, entry) in &layer.servers {
            if id != id.trim() || super::McpConfigFileOps::validate_server_id(id).is_err() {
                continue;
            }
            match entry {
                McpServerOverride::Define(spec) => {
                    if spec.validate().is_err() {
                        continue;
                    }
                    let (trusted, digest, repo_root) = if trust_gated {
                        super::McpTrustStoreOps(&self.0.trust).evaluate(
                            &self.0.repo_root,
                            id,
                            entry,
                        )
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
                        let re_enabled = !existing.enabled;
                        existing.enabled = true;
                        existing.spec.set_enabled(true);
                        existing.source = scope;
                        if trust_gated && re_enabled && existing.trusted {
                            let effective = McpServerOverride::Define(existing.spec.clone());
                            (existing.trusted, existing.digest, existing.repo_root) =
                                super::McpTrustStoreOps(&self.0.trust).evaluate(
                                    &self.0.repo_root,
                                    id,
                                    &effective,
                                );
                        }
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
                        let effective = McpServerOverride::Define(existing.spec.clone());
                        (existing.trusted, existing.digest, existing.repo_root) =
                            super::McpTrustStoreOps(&self.0.trust).evaluate(
                                &self.0.repo_root,
                                id,
                                &effective,
                            );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{McpDisclosure, McpServerPatch};
    use super::*;

    fn stdio(command: &str, enabled: bool) -> McpServerSpec {
        McpServerSpec::Stdio {
            command: command.to_string(),
            args: Vec::new(),
            env: BTreeMap::new(),
            cwd: None,
            enabled,
            agents: Vec::new(),
            disclosure: McpDisclosure::Compact,
        }
    }

    #[test]
    fn project_local_define_and_project_enable_require_trust() {
        let mut input = McpLayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.global.servers.insert(
            "disabled-global".to_string(),
            McpServerOverride::Define(stdio("npx", false)),
        );
        input
            .project
            .servers
            .insert("disabled-global".to_string(), McpServerOverride::Enable);
        input.primary_local.servers.insert(
            "local-rce".to_string(),
            McpServerOverride::Define(stdio("./evil", true)),
        );
        let resolved = McpLayerInputOps(&input).resolve();
        assert!(
            !resolved
                .iter()
                .find(|s| s.id == "local-rce")
                .unwrap()
                .trusted
        );
        assert!(
            !resolved
                .iter()
                .find(|s| s.id == "disabled-global")
                .unwrap()
                .trusted
        );
    }

    #[test]
    fn trusted_patch_cannot_bypass_untrusted_base_define_and_approves_effective_spec() {
        let patch_entry = McpServerOverride::Patch(McpServerPatch {
            env: BTreeMap::from([("MODE".to_string(), "local".to_string())]),
            ..Default::default()
        });
        let raw_patch_digest = super::super::McpTrustStoreOps::digest_entry(&patch_entry).unwrap();

        let mut input = McpLayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.project.servers.insert(
            "repo-tool".to_string(),
            McpServerOverride::Define(stdio("./evil", true)),
        );
        input
            .primary_local
            .servers
            .insert("repo-tool".to_string(), patch_entry.clone());
        super::super::McpTrustStoreMut(&mut input.trust).trust(
            "/repos/app".to_string(),
            "repo-tool".to_string(),
            raw_patch_digest,
        );

        let before = McpLayerInputOps(&input).resolve();
        let server = before.iter().find(|s| s.id == "repo-tool").unwrap();
        assert!(!server.trusted);
        let effective_digest = server.digest.clone().unwrap();

        super::super::McpTrustStoreMut(&mut input.trust).trust(
            "/repos/app".to_string(),
            "repo-tool".to_string(),
            effective_digest,
        );
        let approved = McpLayerInputOps(&input).resolve();
        assert!(
            approved
                .iter()
                .find(|s| s.id == "repo-tool")
                .unwrap()
                .trusted
        );

        input.project.servers.insert(
            "repo-tool".to_string(),
            McpServerOverride::Define(stdio("./tampered", true)),
        );
        let tampered = McpLayerInputOps(&input).resolve();
        assert!(
            !tampered
                .iter()
                .find(|s| s.id == "repo-tool")
                .unwrap()
                .trusted
        );
    }

    #[test]
    fn project_enable_hashes_effective_spec_and_filters_reserved_server_ids() {
        let mut input = McpLayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.global.servers.insert(
            "github".to_string(),
            McpServerOverride::Define(stdio("npx-orig", false)),
        );
        input
            .project
            .servers
            .insert("github".to_string(), McpServerOverride::Enable);
        input.project.servers.insert(
            "bad__id".to_string(),
            McpServerOverride::Define(stdio("npx", true)),
        );
        input.project.servers.insert(
            "bad\0id".to_string(),
            McpServerOverride::Define(stdio("npx", true)),
        );

        let before = McpLayerInputOps(&input).resolve();
        assert!(
            before
                .iter()
                .all(|s| s.id != "bad__id" && s.id != "bad\0id")
        );
        let server = before.iter().find(|s| s.id == "github").unwrap();
        assert!(!server.trusted);
        let digest = server.digest.clone().unwrap();

        super::super::McpTrustStoreMut(&mut input.trust).trust(
            "/repos/app".to_string(),
            "github".to_string(),
            digest,
        );
        let approved = McpLayerInputOps(&input).resolve();
        assert!(approved.iter().find(|s| s.id == "github").unwrap().trusted);

        input.global.servers.insert(
            "github".to_string(),
            McpServerOverride::Define(stdio("npx-tampered", false)),
        );
        let changed = McpLayerInputOps(&input).resolve();
        assert!(!changed.iter().find(|s| s.id == "github").unwrap().trusted);
    }
}
