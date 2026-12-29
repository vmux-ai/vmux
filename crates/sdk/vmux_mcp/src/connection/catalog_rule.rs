use std::collections::BTreeMap;

use crate::mcp_config::{AuthSpec, ConfigScope, ResolvedServer, ServerOverride, ServerSpec};

use super::McpCatalogServer;

impl From<&McpCatalogServer> for ServerSpec {
    fn from(server: &McpCatalogServer) -> Self {
        Self::Http {
            url: server.url.clone(),
            headers: BTreeMap::new(),
            header_env: BTreeMap::new(),
            bearer_token_env_var: None,
            auth: AuthSpec::OAuth {
                scopes: server.scopes.clone(),
            },
            enabled: true,
            agents: Vec::new(),
            disclosure: crate::Disclosure::Compact,
        }
    }
}

pub(crate) struct CatalogServerRule {
    url: String,
    scopes: Vec<String>,
}

impl From<&McpCatalogServer> for CatalogServerRule {
    fn from(server: &McpCatalogServer) -> Self {
        Self {
            url: server.url.clone(),
            scopes: server.scopes.clone(),
        }
    }
}

impl CatalogServerRule {
    pub(crate) fn authorizes(&self, resource: &str) -> bool {
        let Ok(stored) = url::Url::parse(resource) else {
            return false;
        };
        let Ok(requested) = url::Url::parse(&self.url) else {
            return false;
        };
        stored.scheme() == "https" && requested.scheme() == "https" && stored == requested
    }

    pub(crate) fn owns_override(&self, entry: &ServerOverride) -> bool {
        let ServerOverride::Define(ServerSpec::Http {
            url,
            headers,
            header_env,
            bearer_token_env_var: None,
            auth,
            enabled: true,
            agents,
            disclosure: crate::Disclosure::Compact,
        }) = entry
        else {
            return false;
        };
        url == &self.url
            && headers.is_empty()
            && header_env.is_empty()
            && agents.is_empty()
            && (matches!(auth, AuthSpec::None)
                || matches!(auth, AuthSpec::OAuth { scopes } if scopes == &self.scopes))
    }

    pub(crate) fn owns_resolved(&self, server: &ResolvedServer) -> bool {
        if server.source != ConfigScope::Global {
            return false;
        }
        let ServerSpec::Http {
            url,
            headers,
            header_env,
            bearer_token_env_var: None,
            auth,
            enabled: true,
            agents,
            disclosure: crate::Disclosure::Compact,
        } = &server.spec
        else {
            return false;
        };
        url == &self.url
            && headers.is_empty()
            && header_env.is_empty()
            && agents.is_empty()
            && (matches!(auth, AuthSpec::None)
                || matches!(auth, AuthSpec::OAuth { scopes } if scopes == &self.scopes))
    }
}
