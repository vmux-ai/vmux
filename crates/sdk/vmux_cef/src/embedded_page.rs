use cef_dll_sys::cef_scheme_options_t::{
    CEF_SCHEME_OPTION_CORS_ENABLED, CEF_SCHEME_OPTION_FETCH_ENABLED, CEF_SCHEME_OPTION_LOCAL,
    CEF_SCHEME_OPTION_SECURE, CEF_SCHEME_OPTION_STANDARD,
};

use crate::media_raw::raw_media_request;

pub const EXTENSIONS_SWITCH: &str = "bevy-cef-extensions";
pub const EMBEDDED_CONFIG_SWITCH: &str = "bevy-cef-embedded-config";

pub fn compile_time_cef_embedded_scheme() -> &'static str {
    include_str!(concat!(env!("OUT_DIR"), "/cef_embedded_scheme.txt")).trim()
}

pub fn cef_scheme_flags() -> u32 {
    CEF_SCHEME_OPTION_STANDARD as u32
        | CEF_SCHEME_OPTION_SECURE as u32
        | CEF_SCHEME_OPTION_LOCAL as u32
        | CEF_SCHEME_OPTION_CORS_ENABLED as u32
        | CEF_SCHEME_OPTION_FETCH_ENABLED as u32
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CefEmbeddedHost {
    pub host: String,
    pub default_document: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CefEmbeddedHosts(pub Vec<CefEmbeddedHost>);

impl CefEmbeddedHosts {
    pub fn entry_for_host(&self, host: &str) -> Option<&CefEmbeddedHost> {
        self.0.iter().find(|e| e.host == host)
    }
}

impl From<Vec<CefEmbeddedHost>> for CefEmbeddedHosts {
    fn from(entries: Vec<CefEmbeddedHost>) -> Self {
        Self(entries)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CefSchemeRoute {
    pub scheme: String,
    pub host: String,
    pub default_document: String,
    #[serde(default)]
    pub trusted_ipc: bool,
    #[serde(default)]
    pub extension_free: bool,
    #[serde(default)]
    pub register_handler: bool,
    #[serde(default)]
    pub strip_self_host: bool,
}

impl CefSchemeRoute {
    pub fn scheme_prefix(&self) -> String {
        format!("{}://", self.scheme)
    }

    pub fn matches(&self, url: &str) -> bool {
        !self.scheme.is_empty() && url.starts_with(&self.scheme_prefix())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "browser-process", derive(bevy_ecs::prelude::Resource))]
pub struct CefEmbeddedPageEnvConfig {
    pub scheme: String,
    scheme_prefix: String,
    pub hosts: CefEmbeddedHosts,
    #[serde(default)]
    pub scheme_routes: Vec<CefSchemeRoute>,
    #[serde(default)]
    pub bridge_origins: Vec<String>,
}

impl CefEmbeddedPageEnvConfig {
    pub fn new(scheme: impl Into<String>, hosts: CefEmbeddedHosts) -> Self {
        let scheme = scheme.into().trim().to_string();
        let scheme_prefix = format!("{scheme}://");
        Self {
            scheme,
            scheme_prefix,
            hosts,
            scheme_routes: Vec::new(),
            bridge_origins: Vec::new(),
        }
    }

    pub fn with_scheme_routes(mut self, scheme_routes: Vec<CefSchemeRoute>) -> Self {
        self.scheme_routes = scheme_routes;
        self
    }

    pub fn with_bridge_origins(mut self, bridge_origins: Vec<String>) -> Self {
        self.bridge_origins = bridge_origins;
        self
    }

    pub fn scheme_prefix(&self) -> &str {
        &self.scheme_prefix
    }

    pub fn scheme_route_for(&self, url: &str) -> Option<&CefSchemeRoute> {
        self.scheme_routes.iter().find(|route| route.matches(url))
    }

    pub fn requires_extension_free_context(&self, url: &str) -> bool {
        self.scheme_route_for(url)
            .is_some_and(|route| route.extension_free)
    }

    pub fn is_bridge_allowed_origin(&self, url: &str) -> bool {
        let Some(rest) = url.strip_prefix("https://") else {
            return false;
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        !authority.is_empty()
            && self
                .bridge_origins
                .iter()
                .any(|allowed| allowed == authority)
    }
}

impl Default for CefEmbeddedPageEnvConfig {
    fn default() -> Self {
        Self::new(
            compile_time_cef_embedded_scheme(),
            CefEmbeddedHosts::default(),
        )
    }
}

pub fn url_has_embedded_scheme(url: &str, scheme_prefix: &str) -> bool {
    !scheme_prefix.is_empty() && url.starts_with(scheme_prefix)
}

pub fn embedded_page_host(url: &str, scheme_prefix: &str) -> Option<String> {
    if scheme_prefix.is_empty() {
        return None;
    }
    let rest = url.strip_prefix(scheme_prefix)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

pub fn url_is_trusted_embedded_page(
    url: &str,
    scheme_prefix: &str,
    hosts: &CefEmbeddedHosts,
) -> bool {
    match embedded_page_host(url, scheme_prefix) {
        Some(host) => hosts.entry_for_host(&host).is_some(),
        None => false,
    }
}

pub fn has_embedded_scheme_with(url: &str, config: &CefEmbeddedPageEnvConfig) -> bool {
    if raw_media_request(url).is_some() {
        return false;
    }
    url_has_embedded_scheme(url, config.scheme_prefix())
        || config
            .scheme_route_for(url)
            .is_some_and(|route| route.trusted_ipc)
}

pub fn is_trusted_embedded_page_with(url: &str, config: &CefEmbeddedPageEnvConfig) -> bool {
    if raw_media_request(url).is_some() {
        return false;
    }
    if config
        .scheme_route_for(url)
        .is_some_and(|route| route.trusted_ipc)
    {
        return true;
    }
    url_is_trusted_embedded_page(url, config.scheme_prefix(), &config.hosts)
}

pub fn is_bridge_allowed_origin_with(url: &str, config: &CefEmbeddedPageEnvConfig) -> bool {
    config.is_bridge_allowed_origin(url)
}

pub fn ipc_allowed_browser_with(url: &str, config: &CefEmbeddedPageEnvConfig) -> bool {
    is_trusted_embedded_page_with(url, config) || is_bridge_allowed_origin_with(url, config)
}

pub fn embedded_page_host_of_with(url: &str, config: &CefEmbeddedPageEnvConfig) -> Option<String> {
    if let Some(route) = config.scheme_route_for(url) {
        return Some(route.host.clone());
    }
    embedded_page_host(url, config.scheme_prefix())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowlisted_hosts() -> CefEmbeddedHosts {
        CefEmbeddedHosts(vec![
            CefEmbeddedHost {
                host: "history".to_string(),
                default_document: "index.html".to_string(),
            },
            CefEmbeddedHost {
                host: "terminal".to_string(),
                default_document: "index.html".to_string(),
            },
        ])
    }

    #[test]
    fn embedded_scheme_matches_only_exact_scheme_prefix() {
        assert!(url_has_embedded_scheme("vmux://history/", "vmux://"));
        assert!(url_has_embedded_scheme("vmux://anything/at/all", "vmux://"));
        assert!(!url_has_embedded_scheme("https://evil.com/", "vmux://"));
        assert!(!url_has_embedded_scheme("about:blank", "vmux://"));
        assert!(!url_has_embedded_scheme("vmux:evil", "vmux://"));
        assert!(!url_has_embedded_scheme("", "vmux://"));
    }

    #[test]
    fn embedded_scheme_rejects_empty_prefix() {
        assert!(!url_has_embedded_scheme("vmux://history/", ""));
        assert!(!url_has_embedded_scheme("anything", ""));
    }

    #[test]
    fn trusted_page_requires_scheme_and_allowlisted_host() {
        let hosts = allowlisted_hosts();
        assert!(url_is_trusted_embedded_page(
            "vmux://history/",
            "vmux://",
            &hosts
        ));
        assert!(url_is_trusted_embedded_page(
            "vmux://history/sub/path?x=1",
            "vmux://",
            &hosts
        ));
        assert!(url_is_trusted_embedded_page(
            "vmux://history?x=1",
            "vmux://",
            &hosts
        ));
        assert!(url_is_trusted_embedded_page(
            "vmux://terminal/",
            "vmux://",
            &hosts
        ));
    }

    #[test]
    fn trusted_page_rejects_unknown_host_and_untrusted_origins() {
        let hosts = allowlisted_hosts();
        assert!(!url_is_trusted_embedded_page(
            "vmux://unknown/",
            "vmux://",
            &hosts
        ));
        assert!(!url_is_trusted_embedded_page("vmux://", "vmux://", &hosts));
        assert!(!url_is_trusted_embedded_page(
            "vmux:evil",
            "vmux://",
            &hosts
        ));
        assert!(!url_is_trusted_embedded_page(
            "https://evil.com/",
            "vmux://",
            &hosts
        ));
        assert!(!url_is_trusted_embedded_page(
            "about:blank",
            "vmux://",
            &hosts
        ));
        assert!(!url_is_trusted_embedded_page("", "vmux://", &hosts));
        assert!(!url_is_trusted_embedded_page("vmux://history/", "", &hosts));
    }

    #[test]
    fn embedded_page_host_parses_host_segment() {
        assert_eq!(
            embedded_page_host("vmux://history/", "vmux://").as_deref(),
            Some("history")
        );
        assert_eq!(
            embedded_page_host("vmux://agent/vibe/setup", "vmux://").as_deref(),
            Some("agent")
        );
        assert_eq!(
            embedded_page_host("vmux://command-bar?x=1", "vmux://").as_deref(),
            Some("command-bar")
        );
        assert_eq!(embedded_page_host("vmux://", "vmux://"), None);
        assert_eq!(embedded_page_host("https://evil.com/", "vmux://"), None);
        assert_eq!(embedded_page_host("vmux://history/", ""), None);
    }

    #[test]
    fn default_config_authorizes_no_hardcoded_bridge_origins_or_product_schemes() {
        let config = CefEmbeddedPageEnvConfig::default();
        assert!(!config.is_bridge_allowed_origin("https://chat.mistral.ai/"));
        assert!(!config.is_bridge_allowed_origin("https://chromewebstore.google.com/"));
        assert!(config.scheme_route_for("file:///tmp/a.rs").is_none());
        assert!(config.scheme_route_for("git://git/").is_none());
    }

    #[test]
    fn configured_bridge_origins_and_scheme_routes_govern_authorization() {
        let config = CefEmbeddedPageEnvConfig::new("vmux", allowlisted_hosts())
            .with_bridge_origins(vec!["chat.mistral.ai".to_string()])
            .with_scheme_routes(vec![CefSchemeRoute {
                scheme: "file".to_string(),
                host: "files".to_string(),
                default_document: "files/index.html".to_string(),
                trusted_ipc: true,
                extension_free: true,
                register_handler: true,
                strip_self_host: false,
            }]);
        assert!(config.is_bridge_allowed_origin("https://chat.mistral.ai/chat"));
        assert!(!config.is_bridge_allowed_origin("http://chat.mistral.ai/chat"));
        assert!(!config.is_bridge_allowed_origin("https://evil.example/"));
        assert!(config.requires_extension_free_context("file:///tmp/demo.rs"));
        assert!(!config.requires_extension_free_context("https://example.com/"));
        assert_eq!(
            config
                .scheme_route_for("file:///tmp/demo.rs")
                .map(|r| r.host.as_str()),
            Some("files")
        );
    }
}
