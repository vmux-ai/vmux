use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vmux_api::protocol::{ManagedMcpServer, ManagedMcpTransport};

use super::{
    McpAuthSpec, McpConfigFile, McpConfigScope, McpServerOverride, McpServerSpec, McpTrustStore,
};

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

struct McpHeaderResolver {
    headers: BTreeMap<String, String>,
    header_env: BTreeMap<String, String>,
    bearer_token_env_var: Option<String>,
}

impl McpHeaderResolver {
    fn resolve(&self, env_lookup: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
        let mut resolved = self.headers.clone();
        for (header, variable) in &self.header_env {
            if let Some(value) = env_lookup(variable) {
                resolved.retain(|existing, _| !existing.eq_ignore_ascii_case(header));
                resolved.insert(header.clone(), value);
            }
        }
        if let Some(variable) = self.bearer_token_env_var.as_deref()
            && let Some(value) = env_lookup(variable)
        {
            resolved.retain(|existing, _| !existing.eq_ignore_ascii_case("authorization"));
            resolved.insert("Authorization".to_string(), format!("Bearer {value}"));
        }
        resolved.into_iter().collect()
    }
}

struct ManagedMcpConverter {
    id: String,
    spec: McpServerSpec,
}

impl ManagedMcpConverter {
    fn build(self, env_lookup: impl Fn(&str) -> Option<String>) -> ManagedMcpServer {
        match self.spec {
            McpServerSpec::Stdio {
                command,
                args,
                env,
                cwd,
                disclosure,
                ..
            } => ManagedMcpServer {
                name: self.id,
                transport: ManagedMcpTransport::Stdio,
                command: Some(command),
                args,
                env: env.into_iter().collect(),
                cwd,
                url: None,
                headers: Vec::new(),
                oauth: false,
                disclosure: disclosure.into(),
            },
            McpServerSpec::Http {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                disclosure,
                ..
            } => ManagedMcpServer {
                name: self.id,
                transport: ManagedMcpTransport::Http,
                command: None,
                args: Vec::new(),
                env: Vec::new(),
                cwd: None,
                url: Some(url),
                headers: McpHeaderResolver {
                    headers,
                    header_env,
                    bearer_token_env_var,
                }
                .resolve(env_lookup),
                oauth: matches!(auth, McpAuthSpec::OAuth { .. }),
                disclosure: disclosure.into(),
            },
            McpServerSpec::Sse {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                disclosure,
                ..
            } => ManagedMcpServer {
                name: self.id,
                transport: ManagedMcpTransport::Sse,
                command: None,
                args: Vec::new(),
                env: Vec::new(),
                cwd: None,
                url: Some(url),
                headers: McpHeaderResolver {
                    headers,
                    header_env,
                    bearer_token_env_var,
                }
                .resolve(env_lookup),
                oauth: matches!(auth, McpAuthSpec::OAuth { .. }),
                disclosure: disclosure.into(),
            },
        }
    }
}

impl McpResolvedServer {
    pub fn managed_for_agent(
        &self,
        agent_id: &str,
        env_lookup: impl Fn(&str) -> Option<String>,
    ) -> Option<ManagedMcpServer> {
        if !self.enabled || !self.trusted || !self.spec.matches_agent(agent_id) {
            return None;
        }
        Some(
            ManagedMcpConverter {
                id: self.id.clone(),
                spec: self.spec.clone(),
            }
            .build(env_lookup),
        )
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
        let mut parts = vec![
            self.spec.transport_label().to_string(),
            self.source.label().to_string(),
        ];
        let target = self.spec.target_summary();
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct McpLayerInput {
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
            if let Some(item) = server.managed_for_agent(agent_id, &env_lookup) {
                managed.push(item);
            }
        }
        (servers, managed)
    }

    pub fn resolve(&self) -> Vec<McpResolvedServer> {
        let mut resolved = BTreeMap::<String, McpResolvedServer>::new();
        for (layer, scope, trust_gated) in [
            (&self.global, McpConfigScope::Global, false),
            (&self.profile, McpConfigScope::Profile, false),
            (&self.project, McpConfigScope::Project, true),
            (&self.primary_local, McpConfigScope::ProjectLocal, true),
            (&self.worktree_local, McpConfigScope::ProjectLocal, true),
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
            if id != id.trim() || McpConfigFile::validate_server_id(id).is_err() {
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
                        let re_enabled = !existing.enabled;
                        existing.enabled = true;
                        existing.spec.set_enabled(true);
                        existing.source = scope;
                        if trust_gated && re_enabled && existing.trusted {
                            let effective = McpServerOverride::Define(existing.spec.clone());
                            (existing.trusted, existing.digest, existing.repo_root) =
                                self.trust.evaluate(&self.repo_root, id, &effective);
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
                            self.trust.evaluate(&self.repo_root, id, &effective);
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
        let resolved = input.resolve();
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
        let raw_patch_digest = McpTrustStore::digest_entry(&patch_entry).unwrap();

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
        input.trust.trust(
            "/repos/app".to_string(),
            "repo-tool".to_string(),
            raw_patch_digest,
        );

        let before = input.resolve();
        let server = before.iter().find(|s| s.id == "repo-tool").unwrap();
        assert!(!server.trusted);
        let effective_digest = server.digest.clone().unwrap();

        input.trust.trust(
            "/repos/app".to_string(),
            "repo-tool".to_string(),
            effective_digest,
        );
        let approved = input.resolve();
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
        let tampered = input.resolve();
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

        let before = input.resolve();
        assert!(
            before
                .iter()
                .all(|s| s.id != "bad__id" && s.id != "bad\0id")
        );
        let server = before.iter().find(|s| s.id == "github").unwrap();
        assert!(!server.trusted);
        let digest = server.digest.clone().unwrap();

        input
            .trust
            .trust("/repos/app".to_string(), "github".to_string(), digest);
        let approved = input.resolve();
        assert!(approved.iter().find(|s| s.id == "github").unwrap().trusted);

        input.global.servers.insert(
            "github".to_string(),
            McpServerOverride::Define(stdio("npx-tampered", false)),
        );
        let changed = input.resolve();
        assert!(!changed.iter().find(|s| s.id == "github").unwrap().trusted);
    }
}
