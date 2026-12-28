use crate::agent_icon::{AgentIcon, AgentIconVariant};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
pub use components::{Favicon, GlobeIcon};

use crate::agent_logo::Logo;

const MAX_EXTERNAL_FAVICON_URL_BYTES: usize = 2048;
const MAX_ENCODED_FAVICON_URL_BYTES: usize = 2736;
const NON_CUSTOM_SCHEMES: &[&str] = &[
    "http",
    "https",
    "ftp",
    "file",
    "ws",
    "wss",
    "data",
    "blob",
    "about",
    "javascript",
    "mailto",
    "tel",
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FaviconScheme(pub String);

pub struct FaviconSource(());

struct ParsedAuthority<'a>(&'a str);

impl<'a> ParsedAuthority<'a> {
    fn host(&self) -> Option<&'a str> {
        let authority = self.0.split(['/', '?', '#', '\\']).next()?;
        let host_port = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        if let Some(bracketed) = host_port.strip_prefix('[') {
            let (inner, tail) = bracketed.split_once(']')?;
            if let Some(port) = tail.strip_prefix(':') {
                if !port.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
            } else if !tail.is_empty() {
                return None;
            }
            if inner.is_empty()
                || !inner
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() || byte == b':' || byte == b'.')
            {
                return None;
            }
            return host_port.get(..inner.len() + 2);
        }
        let (host, port) = match host_port.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        };
        if let Some(port) = port
            && !port.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let valid = !host.is_empty()
            && host.chars().all(|ch| {
                !ch.is_whitespace()
                    && !ch.is_control()
                    && !matches!(
                        ch,
                        '&' | '='
                            | '%'
                            | '?'
                            | '#'
                            | '/'
                            | '\\'
                            | '@'
                            | ':'
                            | '['
                            | ']'
                            | '<'
                            | '>'
                            | '"'
                            | '\''
                            | '`'
                            | '{'
                            | '}'
                            | '|'
                            | '^'
                    )
            });
        valid.then_some(host)
    }
}

struct FaviconUrl<'a>(&'a str);

impl<'a> FaviconUrl<'a> {
    fn host(&self) -> Option<&'a str> {
        let source = self.0.trim();
        let rest = source
            .split_at_checked(8)
            .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("https://"))
            .map(|(_, rest)| rest)
            .or_else(|| {
                source
                    .split_at_checked(7)
                    .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("http://"))
                    .map(|(_, rest)| rest)
            })?;
        ParsedAuthority(rest).host()
    }

    fn vmux(&self) -> Option<String> {
        let trimmed = self.0.trim();
        let (scheme, rest) = trimmed.split_once("://")?;
        let scheme_lower = scheme.to_ascii_lowercase();
        let mut scheme_bytes = scheme_lower.bytes();
        let valid_scheme = scheme_bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
            && scheme_bytes
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !NON_CUSTOM_SCHEMES.contains(&scheme_lower.as_str());
        if !valid_scheme {
            return None;
        }
        let host = rest
            .split(['/', '?', '#'])
            .next()
            .filter(|host| {
                !host.is_empty()
                    && host
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })?
            .to_ascii_lowercase();
        Some(format!(
            "{scheme_lower}://{host}/assets/favicons/{host}.svg"
        ))
    }

    fn is_public_dns_host(host: &str) -> bool {
        if host.is_empty()
            || host.len() > 253
            || !host.contains('.')
            || host.contains("..")
            || host.starts_with('.')
            || host.ends_with('.')
            || host.ends_with(".local")
            || host.ends_with(".internal")
            || host.ends_with(".localhost")
            || host.parse::<std::net::Ipv4Addr>().is_ok()
        {
            return false;
        }
        host.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
    }

    fn proxy_external_url(trimmed: &str, app_scheme: &str) -> Option<String> {
        let scheme = app_scheme.trim().to_ascii_lowercase();
        let mut scheme_bytes = scheme.bytes();
        let valid_scheme = scheme_bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
            && scheme_bytes
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !NON_CUSTOM_SCHEMES.contains(&scheme.as_str());
        if !valid_scheme || trimmed.len() > MAX_EXTERNAL_FAVICON_URL_BYTES {
            return None;
        }
        let host = FaviconUrl(trimmed).host()?.to_ascii_lowercase();
        if !Self::is_public_dns_host(&host) {
            return None;
        }
        Some(format!(
            "{scheme}://favicon/url/{}",
            URL_SAFE_NO_PAD.encode(trimmed.as_bytes())
        ))
    }

    fn resolve(&self, favicon_url: &str, app_scheme: &str) -> Option<String> {
        let effective_scheme = if !app_scheme.trim().is_empty() {
            app_scheme.trim().to_ascii_lowercase()
        } else {
            self.0
                .trim()
                .split_once("://")
                .map(|(scheme, _)| scheme.to_ascii_lowercase())
                .filter(|scheme| {
                    let mut bytes = scheme.bytes();
                    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
                        && bytes.all(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                        })
                        && !NON_CUSTOM_SCHEMES.contains(&scheme.as_str())
                })
                .unwrap_or_default()
        };
        let trimmed = favicon_url.trim();
        if !trimmed.is_empty() && !trimmed.chars().any(char::is_control) {
            if let Some(logo) = Logo::from_registry(trimmed) {
                return Some(logo.source());
            }
            let lower = trimmed.to_ascii_lowercase();
            let custom_icon_scheme = lower
                .split_once("://")
                .map(|(scheme, _)| scheme)
                .is_some_and(|scheme| {
                    let mut bytes = scheme.bytes();
                    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
                        && bytes.all(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                        })
                        && !NON_CUSTOM_SCHEMES.contains(&scheme)
                });
            if custom_icon_scheme || lower.starts_with("data:image/") {
                return Some(trimmed.to_string());
            }
            if (lower.starts_with("https://") || lower.starts_with("http://"))
                && let Some(proxied) = Self::proxy_external_url(trimmed, &effective_scheme)
            {
                return Some(proxied);
            }
        }
        if let Some(favicon) = self.vmux() {
            return Some(favicon);
        }
        if effective_scheme.is_empty() {
            return None;
        }
        self.host()
            .filter(|host| Self::is_public_dns_host(&host.to_ascii_lowercase()))
            .map(|host| {
                format!(
                    "{effective_scheme}://favicon/host/{}.png",
                    host.to_ascii_lowercase()
                )
            })
    }
}

impl FaviconSource {
    pub fn url_digest(url: &str) -> String {
        const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
        let mut hash = OFFSET;
        for byte in url.as_bytes() {
            hash ^= u128::from(*byte);
            hash = hash.wrapping_mul(PRIME);
        }
        format!("{hash:032x}")
    }

    pub fn parse_proxy_url(encoded: &str) -> Option<String> {
        if encoded.is_empty() || encoded.len() > MAX_ENCODED_FAVICON_URL_BYTES {
            return None;
        }
        let bytes = URL_SAFE_NO_PAD.decode(encoded).ok()?;
        let raw = String::from_utf8(bytes).ok()?;
        if raw.len() > MAX_EXTERNAL_FAVICON_URL_BYTES || raw.chars().any(char::is_control) {
            return None;
        }
        let lower = raw.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://")) {
            return None;
        }
        let host = FaviconUrl(&raw).host()?.to_ascii_lowercase();
        if !FaviconUrl::is_public_dns_host(&host) {
            return None;
        }
        Some(raw)
    }
    pub fn host(page_url: &str) -> Option<&str> {
        FaviconUrl(page_url).host()
    }

    pub fn agent(agent_id: &str) -> Option<String> {
        AgentIcon::from_id(agent_id)
            .map(|icon| icon.data_uri(AgentIconVariant::Color))
            .or_else(|| Logo::of(agent_id).map(Logo::source))
    }

    pub fn registry(source: &str) -> Option<String> {
        Logo::from_registry(source).map(Logo::source)
    }

    pub fn is_theme_icon(source: &str) -> bool {
        source.starts_with("https://cdn.agentclientprotocol.com/registry/")
            && source.ends_with(".svg")
    }

    pub fn connector(id: &str) -> Option<&'static str> {
        match id {
            "github" => Some("https://github.com"),
            "linear" => Some("https://linear.app"),
            _ => None,
        }
    }

    pub fn vmux(url: &str) -> Option<String> {
        FaviconUrl(url).vmux()
    }

    pub fn resolve(favicon_url: &str, url: &str, app_scheme: &str) -> Option<String> {
        FaviconUrl(url).resolve(favicon_url, app_scheme)
    }
}

mod components {
    use super::{FaviconScheme, FaviconSource};
    use crate::components::icon::Icon;
    use crate::platform::Platform;
    #[cfg(feature = "tui")]
    use crate::surface::{Renderer, use_renderer};
    use dioxus::prelude::*;

    const DEFAULT_FAVICON_CLASS: &str = "h-4 w-4 shrink-0 rounded-sm object-contain";
    const DEFAULT_GLOBE_CLASS: &str = "h-4 w-4 shrink-0 text-muted-foreground";
    const FALLBACK_DELAY_MS: u32 = 500;

    #[component]
    pub fn Favicon(
        favicon_url: String,
        url: String,
        class: Option<String>,
        globe_class: Option<String>,
        #[props(default)] app_scheme: Option<String>,
    ) -> Element {
        #[cfg(feature = "tui")]
        if use_renderer() == Renderer::Tui {
            return VNode::empty();
        }
        let scheme = app_scheme
            .filter(|value| !value.trim().is_empty())
            .or_else(|| try_consume_context::<FaviconScheme>().map(|value| value.0))
            .unwrap_or_default();
        let img_class = class.unwrap_or_else(|| DEFAULT_FAVICON_CLASS.to_string());
        let globe_class = globe_class.unwrap_or_else(|| DEFAULT_GLOBE_CLASS.to_string());
        let src = FaviconSource::resolve(&favicon_url, &url, &scheme);
        let is_theme_icon = FaviconSource::is_theme_icon(&favicon_url)
            || src.as_deref().is_some_and(FaviconSource::is_theme_icon);
        let img_class = if is_theme_icon {
            format!("{img_class} dark:invert")
        } else {
            img_class
        };
        let source_key = src.clone().unwrap_or_default();
        let mut fallback_for = use_signal(|| None::<String>);
        let mut failed_for = use_signal(|| None::<String>);
        let mut generation = use_signal(|| 0_u32);
        use_effect(use_reactive!(|(favicon_url, url, scheme)| {
            let source = FaviconSource::resolve(&favicon_url, &url, &scheme);
            let key = source.clone().unwrap_or_default();
            let next = generation.peek().wrapping_add(1);
            generation.set(next);
            fallback_for.set(None);
            failed_for.set(None);
            if source.is_none() {
                spawn(async move {
                    Platform::sleep(FALLBACK_DELAY_MS).await;
                    if generation() == next {
                        fallback_for.set(Some(key));
                    }
                });
            }
        }));
        let show_fallback = fallback_for().as_deref() == Some(source_key.as_str());
        let source_failed = failed_for().as_deref() == Some(source_key.as_str());
        rsx! {
            if let Some(src) = src.as_ref() {
                if source_failed {
                    if show_fallback {
                        GlobeIcon { class: globe_class }
                    } else {
                        span { class: "{globe_class} opacity-0" }
                    }
                } else {
                    img {
                        class: "{img_class}",
                        src: "{src}",
                        draggable: "false",
                        onerror: {
                            let key = source_key.clone();
                            move |_| {
                                failed_for.set(Some(key.clone()));
                                fallback_for.set(None);
                                let next = generation.peek().wrapping_add(1);
                                generation.set(next);
                                let key = key.clone();
                                spawn(async move {
                                    Platform::sleep(FALLBACK_DELAY_MS).await;
                                    if generation() == next {
                                        fallback_for.set(Some(key));
                                    }
                                });
                            }
                        },
                    }
                }
            } else if show_fallback {
                GlobeIcon { class: globe_class }
            } else {
                span { class: "{globe_class} opacity-0" }
            }
        }
    }

    #[component]
    pub fn GlobeIcon(class: Option<String>) -> Element {
        let class = class.unwrap_or_else(|| DEFAULT_GLOBE_CLASS.to_string());
        rsx! {
            Icon { class: "{class}",
                path { d: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Z" }
                path { d: "M2 12h20" }
                path { d: "M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10Z" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_extracted_from_https_url() {
        assert_eq!(
            FaviconSource::host("https://example.com/path"),
            Some("example.com")
        );
    }

    #[test]
    fn host_extracted_from_http_url() {
        assert_eq!(
            FaviconSource::host("http://example.com/"),
            Some("example.com")
        );
    }

    #[test]
    fn host_extracted_when_query_string_present() {
        assert_eq!(
            FaviconSource::host("https://www.google.com/search?q=mistral.ai"),
            Some("www.google.com")
        );
    }

    #[test]
    fn host_extracted_when_fragment_present() {
        assert_eq!(
            FaviconSource::host("https://example.com#frag"),
            Some("example.com")
        );
    }

    #[test]
    fn host_none_for_non_http_scheme() {
        assert_eq!(FaviconSource::host("vmux://history/"), None);
        assert_eq!(FaviconSource::host("ftp://example.com"), None);
        assert_eq!(FaviconSource::host(""), None);
    }

    #[test]
    fn host_none_when_empty_after_scheme() {
        assert_eq!(FaviconSource::host("https://"), None);
    }

    #[test]
    fn agent_maps_vibe() {
        assert_eq!(
            FaviconSource::agent("mistral-vibe"),
            Some(AgentIcon::Mistral.data_uri(AgentIconVariant::Color))
        );
    }

    #[test]
    fn agent_maps_claude() {
        assert_eq!(
            FaviconSource::agent("claude-acp"),
            Some(AgentIcon::Claude.data_uri(AgentIconVariant::Color))
        );
    }

    #[test]
    fn agent_maps_codex() {
        assert_eq!(
            FaviconSource::agent("codex-acp"),
            Some(AgentIcon::Codex.data_uri(AgentIconVariant::Color))
        );
    }

    #[test]
    fn unknown_agent_returns_none() {
        assert_eq!(FaviconSource::agent("unknown"), None);
    }

    #[test]
    fn official_icons_resolve_offline_and_explicit_external_icons_proxy_safely() {
        let official = "https://cdn.agentclientprotocol.com/registry/v1/latest/claude-acp.svg";
        assert!(
            FaviconSource::resolve(official, "vmux://sessions/", "")
                .unwrap()
                .starts_with("data:image/svg+xml;base64,")
        );
        let external = "https://provider.example/custom-logo.svg";
        let resolved_external = FaviconSource::resolve(external, "vmux://sessions/", "").unwrap();
        let encoded_external = resolved_external
            .strip_prefix("vmux://favicon/url/")
            .unwrap();
        assert_eq!(
            FaviconSource::parse_proxy_url(encoded_external).as_deref(),
            Some(external)
        );
        let resolved_custom = FaviconSource::resolve(external, "app://sessions/", "").unwrap();
        let encoded_custom = resolved_custom.strip_prefix("app://favicon/url/").unwrap();
        assert_eq!(
            FaviconSource::parse_proxy_url(encoded_custom).as_deref(),
            Some(external)
        );
        let unknown = "https://cdn.agentclientprotocol.com/registry/v1/latest/new-agent.svg";
        let resolved_unknown = FaviconSource::resolve(unknown, "vmux://sessions/", "").unwrap();
        let encoded_unknown = resolved_unknown
            .strip_prefix("vmux://favicon/url/")
            .unwrap();
        assert_eq!(
            FaviconSource::parse_proxy_url(encoded_unknown).as_deref(),
            Some(unknown)
        );
    }

    #[test]
    fn favicon_src_proxies_original_url_and_rejects_private_hosts() {
        let resolved = FaviconSource::resolve(
            "https://cdn.example.com/icon.png",
            "https://example.com/",
            "vmux",
        )
        .unwrap();
        let encoded = resolved.strip_prefix("vmux://favicon/url/").unwrap();
        assert_eq!(
            FaviconSource::parse_proxy_url(encoded).as_deref(),
            Some("https://cdn.example.com/icon.png")
        );
        assert_eq!(
            FaviconSource::resolve("http://127.0.0.1/icon.ico", "https://example.com/", "vmux"),
            Some("vmux://favicon/host/example.com.png".to_string())
        );
        assert_eq!(
            FaviconSource::resolve("https://localhost/icon.ico", "https://localhost/", "vmux"),
            None
        );
        assert_eq!(
            FaviconSource::resolve(
                "https://cdn.example.com/icon.png",
                "https://example.com/",
                ""
            ),
            None
        );
    }

    #[test]
    fn favicon_src_falls_back_to_vmux_proxy_for_http_url() {
        assert_eq!(
            FaviconSource::resolve("", "https://mistral.ai/", "vmux"),
            Some("vmux://favicon/host/mistral.ai.png".to_string())
        );
        assert_eq!(
            FaviconSource::resolve("", "https://mistral.ai/", "app"),
            Some("app://favicon/host/mistral.ai.png".to_string())
        );
    }

    #[test]
    fn favicon_src_falls_back_to_vmux_proxy_for_google_search() {
        assert_eq!(
            FaviconSource::resolve("", "https://www.google.com/search?q=mistral.ai", "vmux"),
            Some("vmux://favicon/host/www.google.com.png".to_string())
        );
    }

    #[test]
    fn favicon_src_uses_the_page_host_for_vmux_pages() {
        assert_eq!(
            FaviconSource::resolve("", "vmux://history/", ""),
            Some("vmux://history/assets/favicons/history.svg".to_string())
        );
        assert_eq!(
            FaviconSource::resolve("", "app://history/", ""),
            Some("app://history/assets/favicons/history.svg".to_string())
        );
    }

    #[test]
    fn favicon_src_none_for_an_empty_url() {
        assert_eq!(FaviconSource::resolve("", "", "vmux"), None);
    }

    #[test]
    fn agent_maps_gemini() {
        assert_eq!(
            FaviconSource::agent("gemini"),
            Some(AgentIcon::Gemini.data_uri(AgentIconVariant::Color))
        );
    }

    #[test]
    fn agent_does_not_over_match_similar_ids() {
        assert_eq!(FaviconSource::agent("claudex"), None);
    }

    #[test]
    fn host_strips_userinfo_and_port_and_preserves_ipv6() {
        assert_eq!(
            FaviconSource::host("https://user:pass@example.com/path"),
            Some("example.com")
        );
        assert_eq!(
            FaviconSource::host("https://user@corp:secret@example.com:8443/path"),
            Some("example.com")
        );
        assert_eq!(
            FaviconSource::host("https://example.com:8080/path"),
            Some("example.com")
        );
        assert_eq!(
            FaviconSource::host("https://user:pass@[::1]:8080/path"),
            Some("[::1]")
        );
        assert_eq!(
            FaviconSource::resolve("", "https://user:pass@example.com:8443/path", "vmux"),
            Some("vmux://favicon/host/example.com.png".to_string())
        );
    }

    #[test]
    fn host_rejects_query_injection_and_malformed_authorities() {
        assert_eq!(FaviconSource::host("https://evil.com&sz=128/path"), None);
        assert_eq!(
            FaviconSource::resolve("", "https://evil.com&sz=128/path", "vmux"),
            None
        );
        assert_eq!(FaviconSource::host("https://evil.com%26x=1/path"), None);
        assert_eq!(FaviconSource::host("https://bad host.com/path"), None);
        assert_eq!(FaviconSource::host("https://example.com:abc/path"), None);
        assert_eq!(FaviconSource::host("https://user:pass@/path"), None);
    }
}
