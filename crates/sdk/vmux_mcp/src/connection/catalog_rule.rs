use std::collections::BTreeMap;

use crate::Disclosure;
use crate::mcp_config::{AuthSpec, ServerOverride, ServerSpec};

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
            disclosure: Disclosure::Compact,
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

pub(crate) struct CatalogResourceAuthorized(pub(crate) bool);

impl From<(&CatalogServerRule, &str)> for CatalogResourceAuthorized {
    fn from((rule, resource): (&CatalogServerRule, &str)) -> Self {
        let Ok(stored) = url::Url::parse(resource) else {
            return Self(false);
        };
        let Ok(requested) = url::Url::parse(&rule.url) else {
            return Self(false);
        };
        Self(stored.scheme() == "https" && requested.scheme() == "https" && stored == requested)
    }
}

impl PartialEq<ServerSpec> for CatalogServerRule {
    fn eq(&self, spec: &ServerSpec) -> bool {
        let ServerSpec::Http {
            url,
            headers,
            header_env,
            bearer_token_env_var: None,
            auth,
            enabled: true,
            agents,
            disclosure: Disclosure::Compact,
        } = spec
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

impl PartialEq<ServerOverride> for CatalogServerRule {
    fn eq(&self, entry: &ServerOverride) -> bool {
        let ServerOverride::Define(spec) = entry else {
            return false;
        };
        self == spec
    }
}
