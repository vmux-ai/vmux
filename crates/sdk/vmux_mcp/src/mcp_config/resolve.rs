use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vmux_api::protocol::{ManagedMcpServer, ManagedMcpTransport};

use super::file::TrustEvaluation;
use super::{
    AgentMatch, AuthSpec, ConfigFile, ConfigScope, ServerEnabledSet, ServerOverride,
    ServerPatchApplied, ServerSpec, TrustStore, ValidatedServerId,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedServer {
    pub id: String,
    pub spec: ServerSpec,
    pub source: ConfigScope,
    pub enabled: bool,
    pub trusted: bool,
    pub repo_root: Option<String>,
    pub digest: Option<String>,
}

pub(crate) struct ManagedServerQuery<'a, F>(
    pub(crate) &'a ResolvedServer,
    pub(crate) &'a str,
    pub(crate) F,
);

impl<F: Fn(&str) -> Option<String>> From<ManagedServerQuery<'_, F>> for Option<ManagedMcpServer> {
    fn from(ManagedServerQuery(server, agent_id, env_lookup): ManagedServerQuery<'_, F>) -> Self {
        if !server.enabled || !server.trusted || !AgentMatch::from((&server.spec, agent_id)).0 {
            return None;
        }
        let item = match &server.spec {
            ServerSpec::Stdio {
                command,
                args,
                env,
                cwd,
                disclosure,
                ..
            } => ManagedMcpServer {
                name: server.id.clone(),
                transport: ManagedMcpTransport::Stdio,
                command: Some(command.clone()),
                args: args.clone(),
                env: env.clone().into_iter().collect(),
                cwd: cwd.clone(),
                url: None,
                headers: Vec::new(),
                oauth: false,
                disclosure: (*disclosure).into(),
            },
            ServerSpec::Http {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                disclosure,
                ..
            }
            | ServerSpec::Sse {
                url,
                headers,
                header_env,
                bearer_token_env_var,
                auth,
                disclosure,
                ..
            } => {
                let transport = if matches!(server.spec, ServerSpec::Http { .. }) {
                    ManagedMcpTransport::Http
                } else {
                    ManagedMcpTransport::Sse
                };
                let mut resolved_headers = headers.clone();
                for (header, variable) in header_env {
                    if let Some(value) = env_lookup(variable) {
                        resolved_headers
                            .retain(|existing, _| !existing.eq_ignore_ascii_case(header));
                        resolved_headers.insert(header.clone(), value);
                    }
                }
                if let Some(variable) = bearer_token_env_var.as_deref()
                    && let Some(value) = env_lookup(variable)
                {
                    resolved_headers
                        .retain(|existing, _| !existing.eq_ignore_ascii_case("authorization"));
                    resolved_headers.insert("Authorization".to_string(), format!("Bearer {value}"));
                }
                ManagedMcpServer {
                    name: server.id.clone(),
                    transport,
                    command: None,
                    args: Vec::new(),
                    env: Vec::new(),
                    cwd: None,
                    url: Some(url.clone()),
                    headers: resolved_headers.into_iter().collect(),
                    oauth: matches!(auth, AuthSpec::OAuth { .. }),
                    disclosure: (*disclosure).into(),
                }
            }
        };
        Some(item)
    }
}

impl From<&ResolvedServer> for String {
    fn from(server: &ResolvedServer) -> Self {
        let mut parts = vec![<&'static str>::from(&server.spec).to_string()];
        let target = Self::from(&server.spec);
        if !target.is_empty() {
            parts.push(target);
        }
        match &server.spec {
            ServerSpec::Http {
                bearer_token_env_var,
                auth,
                ..
            }
            | ServerSpec::Sse {
                bearer_token_env_var,
                auth,
                ..
            } => {
                if let Some(var) = bearer_token_env_var.as_deref().filter(|v| !v.is_empty()) {
                    parts.push(format!("${var}"));
                } else if matches!(auth, AuthSpec::OAuth { .. }) {
                    parts.push("OAuth".to_string());
                }
            }
            ServerSpec::Stdio { .. } => {}
        }
        parts.join(" · ")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerInput {
    pub global: ConfigFile,
    pub profile: ConfigFile,
    pub project: ConfigFile,
    pub primary_local: ConfigFile,
    pub worktree_local: ConfigFile,
    pub trust: TrustStore,
    pub repo_root: Option<String>,
    pub diagnostics: Vec<String>,
}

pub(crate) struct ManagedServersQuery<'a, F>(
    pub(crate) &'a [ResolvedServer],
    pub(crate) &'a str,
    pub(crate) F,
);

impl<F: Fn(&str) -> Option<String>> From<ManagedServersQuery<'_, F>> for Vec<ManagedMcpServer> {
    fn from(
        ManagedServersQuery(servers, agent_id, env_lookup): ManagedServersQuery<'_, F>,
    ) -> Self {
        let mut managed = Vec::new();
        for server in servers {
            if let Some(item) =
                Option::<ManagedMcpServer>::from(ManagedServerQuery(server, agent_id, &env_lookup))
            {
                managed.push(item);
            }
        }
        managed
    }
}

impl From<&LayerInput> for Vec<ResolvedServer> {
    fn from(input: &LayerInput) -> Self {
        let mut resolved = BTreeMap::<String, ResolvedServer>::new();
        for (layer, scope, trust_gated) in [
            (&input.global, ConfigScope::Global, false),
            (&input.profile, ConfigScope::Profile, false),
            (&input.project, ConfigScope::Project, true),
            (&input.primary_local, ConfigScope::ProjectLocal, true),
            (&input.worktree_local, ConfigScope::ProjectLocal, true),
        ] {
            for (id, entry) in &layer.servers {
                if id != id.trim() || ValidatedServerId::try_from(id.as_str()).is_err() {
                    continue;
                }
                match entry {
                    ServerOverride::Define(spec) => {
                        if <()>::try_from(spec).is_err() {
                            continue;
                        }
                        let (trusted, digest, repo_root) = if trust_gated {
                            let TrustEvaluation(trusted, digest, repo_root) = TrustEvaluation::from(
                                (&input.trust, &input.repo_root, id.as_str(), entry),
                            );
                            (trusted, digest, repo_root)
                        } else {
                            (true, None, None)
                        };
                        resolved.insert(
                            id.clone(),
                            ResolvedServer {
                                id: id.clone(),
                                enabled: bool::from(spec),
                                spec: spec.clone(),
                                source: scope,
                                trusted,
                                repo_root,
                                digest,
                            },
                        );
                    }
                    ServerOverride::Enable => {
                        if let Some(existing) = resolved.get_mut(id) {
                            let re_enabled = !existing.enabled;
                            existing.enabled = true;
                            let _ = ServerEnabledSet::from((&mut existing.spec, true));
                            existing.source = scope;
                            if trust_gated && re_enabled && existing.trusted {
                                let effective = ServerOverride::Define(existing.spec.clone());
                                let TrustEvaluation(trusted, digest, repo_root) =
                                    TrustEvaluation::from((
                                        &input.trust,
                                        &input.repo_root,
                                        id.as_str(),
                                        &effective,
                                    ));
                                (existing.trusted, existing.digest, existing.repo_root) =
                                    (trusted, digest, repo_root);
                            }
                        }
                    }
                    ServerOverride::Disable => {
                        if let Some(existing) = resolved.get_mut(id) {
                            existing.enabled = false;
                            let _ = ServerEnabledSet::from((&mut existing.spec, false));
                            existing.source = scope;
                        }
                    }
                    ServerOverride::Patch(patch) => {
                        let Some(existing) = resolved.get_mut(id) else {
                            continue;
                        };
                        let _ = ServerPatchApplied::from((&mut existing.spec, patch));
                        existing.enabled = bool::from(&existing.spec);
                        existing.source = scope;
                        if trust_gated {
                            let effective = ServerOverride::Define(existing.spec.clone());
                            let TrustEvaluation(trusted, digest, repo_root) = TrustEvaluation::from(
                                (&input.trust, &input.repo_root, id.as_str(), &effective),
                            );
                            (existing.trusted, existing.digest, existing.repo_root) =
                                (trusted, digest, repo_root);
                        }
                    }
                }
            }
        }
        resolved.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Disclosure, ServerEntryDigest, ServerPatch};
    use super::*;

    fn stdio(command: &str, enabled: bool) -> ServerSpec {
        ServerSpec::Stdio {
            command: command.to_string(),
            args: Vec::new(),
            env: BTreeMap::new(),
            cwd: None,
            enabled,
            agents: Vec::new(),
            disclosure: Disclosure::Compact,
        }
    }

    #[test]
    fn project_local_define_and_project_enable_require_trust() {
        let mut input = LayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.global.servers.insert(
            "disabled-global".to_string(),
            ServerOverride::Define(stdio("npx", false)),
        );
        input
            .project
            .servers
            .insert("disabled-global".to_string(), ServerOverride::Enable);
        input.primary_local.servers.insert(
            "local-rce".to_string(),
            ServerOverride::Define(stdio("./evil", true)),
        );
        let resolved = Vec::<ResolvedServer>::from(&input);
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
        let patch_entry = ServerOverride::Patch(ServerPatch {
            env: BTreeMap::from([("MODE".to_string(), "local".to_string())]),
            ..Default::default()
        });
        let raw_patch_digest = ServerEntryDigest::try_from(&patch_entry).unwrap().0;

        let mut input = LayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.project.servers.insert(
            "repo-tool".to_string(),
            ServerOverride::Define(stdio("./evil", true)),
        );
        input
            .primary_local
            .servers
            .insert("repo-tool".to_string(), patch_entry.clone());
        input
            .trust
            .repositories
            .entry("/repos/app".to_string())
            .or_default()
            .insert("repo-tool".to_string(), raw_patch_digest);

        let before = Vec::<ResolvedServer>::from(&input);
        let server = before.iter().find(|s| s.id == "repo-tool").unwrap();
        assert!(!server.trusted);
        let effective_digest = server.digest.clone().unwrap();

        input
            .trust
            .repositories
            .entry("/repos/app".to_string())
            .or_default()
            .insert("repo-tool".to_string(), effective_digest);
        let approved = Vec::<ResolvedServer>::from(&input);
        assert!(
            approved
                .iter()
                .find(|s| s.id == "repo-tool")
                .unwrap()
                .trusted
        );

        input.project.servers.insert(
            "repo-tool".to_string(),
            ServerOverride::Define(stdio("./tampered", true)),
        );
        let tampered = Vec::<ResolvedServer>::from(&input);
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
        let mut input = LayerInput {
            repo_root: Some("/repos/app".to_string()),
            ..Default::default()
        };
        input.global.servers.insert(
            "github".to_string(),
            ServerOverride::Define(stdio("npx-orig", false)),
        );
        input
            .project
            .servers
            .insert("github".to_string(), ServerOverride::Enable);
        input.project.servers.insert(
            "bad__id".to_string(),
            ServerOverride::Define(stdio("npx", true)),
        );
        input.project.servers.insert(
            "bad\0id".to_string(),
            ServerOverride::Define(stdio("npx", true)),
        );

        let before = Vec::<ResolvedServer>::from(&input);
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
            .repositories
            .entry("/repos/app".to_string())
            .or_default()
            .insert("github".to_string(), digest);
        let approved = Vec::<ResolvedServer>::from(&input);
        assert!(approved.iter().find(|s| s.id == "github").unwrap().trusted);

        input.global.servers.insert(
            "github".to_string(),
            ServerOverride::Define(stdio("npx-tampered", false)),
        );
        let changed = Vec::<ResolvedServer>::from(&input);
        assert!(!changed.iter().find(|s| s.id == "github").unwrap().trusted);
    }
}
