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
pub struct EmbeddedHost {
    pub host: String,
    pub default_document: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EmbeddedHosts(pub Vec<EmbeddedHost>);

impl From<Vec<EmbeddedHost>> for EmbeddedHosts {
    fn from(entries: Vec<EmbeddedHost>) -> Self {
        Self(entries)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SchemeRoute {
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

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "browser-process", derive(bevy_ecs::prelude::Resource))]
pub struct EmbeddedPageEnvConfig {
    pub scheme: String,
    pub(crate) scheme_prefix: String,
    pub hosts: EmbeddedHosts,
    #[serde(default)]
    pub scheme_routes: Vec<SchemeRoute>,
    #[serde(default)]
    pub bridge_origins: Vec<String>,
}

impl From<(String, EmbeddedHosts)> for EmbeddedPageEnvConfig {
    fn from((scheme, hosts): (String, EmbeddedHosts)) -> Self {
        let scheme = scheme.trim().to_string();
        let scheme_prefix = format!("{scheme}://");
        Self {
            scheme,
            scheme_prefix,
            hosts,
            scheme_routes: Vec::new(),
            bridge_origins: Vec::new(),
        }
    }
}

impl From<(&str, EmbeddedHosts)> for EmbeddedPageEnvConfig {
    fn from((scheme, hosts): (&str, EmbeddedHosts)) -> Self {
        Self::from((scheme.to_string(), hosts))
    }
}

pub(crate) struct ExtensionFreeContext(pub(crate) bool);

impl From<(&EmbeddedPageEnvConfig, &str)> for ExtensionFreeContext {
    fn from((config, url): (&EmbeddedPageEnvConfig, &str)) -> Self {
        Self(
            config
                .scheme_routes
                .iter()
                .find(|route| {
                    !route.scheme.is_empty()
                        && url
                            .strip_prefix(&route.scheme)
                            .is_some_and(|rest| rest.starts_with("://"))
                })
                .is_some_and(|route| route.extension_free),
        )
    }
}

impl Default for EmbeddedPageEnvConfig {
    fn default() -> Self {
        Self::from((compile_time_cef_embedded_scheme(), EmbeddedHosts::default()))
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

pub fn url_is_trusted_embedded_page(url: &str, scheme_prefix: &str, hosts: &EmbeddedHosts) -> bool {
    match embedded_page_host(url, scheme_prefix) {
        Some(host) => hosts.0.iter().any(|entry| entry.host == host),
        None => false,
    }
}

pub fn has_embedded_scheme_with(url: &str, config: &EmbeddedPageEnvConfig) -> bool {
    if raw_media_request(url).is_some() {
        return false;
    }
    url_has_embedded_scheme(url, config.scheme_prefix.as_str())
        || config
            .scheme_routes
            .iter()
            .find(|route| {
                !route.scheme.is_empty()
                    && url
                        .strip_prefix(&route.scheme)
                        .is_some_and(|rest| rest.starts_with("://"))
            })
            .is_some_and(|route| route.trusted_ipc)
}

pub fn is_trusted_embedded_page_with(url: &str, config: &EmbeddedPageEnvConfig) -> bool {
    if raw_media_request(url).is_some() {
        return false;
    }
    if config
        .scheme_routes
        .iter()
        .find(|route| {
            !route.scheme.is_empty()
                && url
                    .strip_prefix(&route.scheme)
                    .is_some_and(|rest| rest.starts_with("://"))
        })
        .is_some_and(|route| route.trusted_ipc)
    {
        return true;
    }
    url_is_trusted_embedded_page(url, config.scheme_prefix.as_str(), &config.hosts)
}

pub fn is_bridge_allowed_origin_with(url: &str, config: &EmbeddedPageEnvConfig) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty()
        && config
            .bridge_origins
            .iter()
            .any(|allowed| allowed == authority)
}

pub fn ipc_allowed_browser_with(url: &str, config: &EmbeddedPageEnvConfig) -> bool {
    is_trusted_embedded_page_with(url, config) || is_bridge_allowed_origin_with(url, config)
}

pub fn embedded_page_host_of_with(url: &str, config: &EmbeddedPageEnvConfig) -> Option<String> {
    if let Some(route) = config.scheme_routes.iter().find(|route| {
        !route.scheme.is_empty()
            && url
                .strip_prefix(&route.scheme)
                .is_some_and(|rest| rest.starts_with("://"))
    }) {
        return Some(route.host.clone());
    }
    embedded_page_host(url, config.scheme_prefix.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowlisted_hosts() -> EmbeddedHosts {
        EmbeddedHosts(vec![
            EmbeddedHost {
                host: "history".to_string(),
                default_document: "index.html".to_string(),
            },
            EmbeddedHost {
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
        let config = EmbeddedPageEnvConfig::default();
        assert!(!is_bridge_allowed_origin_with(
            "https://chat.mistral.ai/",
            &config
        ));
        assert!(!is_bridge_allowed_origin_with(
            "https://chromewebstore.google.com/",
            &config
        ));
        assert_eq!(
            embedded_page_host_of_with("file:///tmp/a.rs", &config),
            None
        );
        assert_eq!(embedded_page_host_of_with("git://git/", &config), None);
    }

    #[test]
    fn configured_bridge_origins_and_scheme_routes_govern_authorization() {
        let config = EmbeddedPageEnvConfig {
            bridge_origins: vec!["chat.mistral.ai".to_string()],
            scheme_routes: vec![SchemeRoute {
                scheme: "file".to_string(),
                host: "files".to_string(),
                default_document: "files/index.html".to_string(),
                trusted_ipc: true,
                extension_free: true,
                register_handler: true,
                strip_self_host: false,
            }],
            ..EmbeddedPageEnvConfig::from(("vmux", allowlisted_hosts()))
        };
        assert!(is_bridge_allowed_origin_with(
            "https://chat.mistral.ai/chat",
            &config
        ));
        assert!(!is_bridge_allowed_origin_with(
            "http://chat.mistral.ai/chat",
            &config
        ));
        assert!(!is_bridge_allowed_origin_with(
            "https://evil.example/",
            &config
        ));
        assert!(ExtensionFreeContext::from((&config, "file:///tmp/demo.rs")).0);
        assert!(!ExtensionFreeContext::from((&config, "https://example.com/")).0);
        assert_eq!(
            embedded_page_host_of_with("file:///tmp/demo.rs", &config).as_deref(),
            Some("files")
        );
    }
}
