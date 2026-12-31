use std::net::Ipv4Addr;

use crate::agent_icon::{AgentIcon, AgentIconDataUri, AgentIconVariant};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
pub use components::{Favicon, GlobeIcon};

use crate::agent_logo::{Logo, MatchedLogo};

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaviconSource;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaviconProxyUrl<'a>(pub &'a str);

struct ParsedAuthority<'a>(&'a str);

impl<'a> TryFrom<ParsedAuthority<'a>> for &'a str {
    type Error = ();

    fn try_from(value: ParsedAuthority<'a>) -> Result<Self, Self::Error> {
        let authority = value.0.split(['/', '?', '#', '\\']).next().ok_or(())?;
        let host_port = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        if let Some(bracketed) = host_port.strip_prefix('[') {
            let (inner, tail) = bracketed.split_once(']').ok_or(())?;
            if let Some(port) = tail.strip_prefix(':') {
                if !port.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(());
                }
            } else if !tail.is_empty() {
                return Err(());
            }
            if inner.is_empty()
                || !inner
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() || byte == b':' || byte == b'.')
            {
                return Err(());
            }
            return host_port.get(..inner.len() + 2).ok_or(());
        }
        let (host, port) = match host_port.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        };
        if let Some(port) = port
            && !port.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(());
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
        valid.then_some(host).ok_or(())
    }
}

struct CustomScheme<'a>(&'a str);

impl TryFrom<CustomScheme<'_>> for String {
    type Error = ();

    fn try_from(value: CustomScheme<'_>) -> Result<Self, Self::Error> {
        let scheme = value.0.trim().to_ascii_lowercase();
        let mut bytes = scheme.bytes();
        let valid = bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !NON_CUSTOM_SCHEMES.contains(&scheme.as_str());
        valid.then_some(scheme).ok_or(())
    }
}

struct PublicDnsHost<'a>(&'a str);

impl TryFrom<PublicDnsHost<'_>> for String {
    type Error = ();

    fn try_from(value: PublicDnsHost<'_>) -> Result<Self, Self::Error> {
        let host = value.0.to_ascii_lowercase();
        let invalid = host.is_empty()
            || host.len() > 253
            || !host.contains('.')
            || host.contains("..")
            || host.starts_with('.')
            || host.ends_with('.')
            || matches!(
                host.rsplit_once('.').map(|(_, tld)| tld),
                Some("local" | "internal" | "localhost")
            )
            || host.parse::<Ipv4Addr>().is_ok();
        let valid = !invalid
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'));
        valid.then_some(host).ok_or(())
    }
}

pub struct FaviconUrl<'a>(pub &'a str);

impl<'a> TryFrom<FaviconUrl<'a>> for &'a str {
    type Error = ();

    fn try_from(value: FaviconUrl<'a>) -> Result<Self, Self::Error> {
        let source = value.0.trim();
        let rest = source
            .split_at_checked(8)
            .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("https://"))
            .map(|(_, rest)| rest)
            .or_else(|| {
                source
                    .split_at_checked(7)
                    .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("http://"))
                    .map(|(_, rest)| rest)
            })
            .ok_or(())?;
        <&'a str>::try_from(ParsedAuthority(rest))
    }
}

impl TryFrom<FaviconUrl<'_>> for String {
    type Error = ();

    fn try_from(value: FaviconUrl<'_>) -> Result<Self, Self::Error> {
        let (scheme, rest) = value.0.trim().split_once("://").ok_or(())?;
        let scheme_lower = Self::try_from(CustomScheme(scheme))?;
        let host = rest
            .split(['/', '?', '#'])
            .next()
            .filter(|host| {
                !host.is_empty()
                    && host
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
            .ok_or(())?
            .to_ascii_lowercase();
        Ok(format!(
            "{scheme_lower}://{host}/assets/favicons/{host}.svg"
        ))
    }
}

pub struct ResolvedFavicon(pub Option<String>);

impl From<(FaviconUrl<'_>, &str, &str)> for ResolvedFavicon {
    fn from((page, favicon_url, app_scheme): (FaviconUrl<'_>, &str, &str)) -> Self {
        let effective_scheme = String::try_from(CustomScheme(app_scheme))
            .ok()
            .or_else(|| {
                let (scheme, _) = page.0.trim().split_once("://")?;
                String::try_from(CustomScheme(scheme)).ok()
            })
            .unwrap_or_default();
        let trimmed = favicon_url.trim();
        if !trimmed.is_empty() && !trimmed.chars().any(char::is_control) {
            if let Ok(logo) = <&'static Logo>::try_from(trimmed) {
                return Self(Some(String::from(logo)));
            }
            let lower = trimmed.to_ascii_lowercase();
            let custom_icon_scheme = lower
                .split_once("://")
                .is_some_and(|(scheme, _)| String::try_from(CustomScheme(scheme)).is_ok());
            if custom_icon_scheme || lower.starts_with("data:image/") {
                return Self(Some(trimmed.to_string()));
            }
            if (lower.starts_with("https://") || lower.starts_with("http://"))
                && trimmed.len() <= MAX_EXTERNAL_FAVICON_URL_BYTES
                && let Ok(scheme) = String::try_from(CustomScheme(&effective_scheme))
                && let Ok(raw_host) = <&str>::try_from(FaviconUrl(trimmed))
                && String::try_from(PublicDnsHost(raw_host)).is_ok()
            {
                return Self(Some(format!(
                    "{scheme}://favicon/url/{}",
                    URL_SAFE_NO_PAD.encode(trimmed.as_bytes())
                )));
            }
        }
        if let Ok(favicon) = String::try_from(FaviconUrl(page.0)) {
            return Self(Some(favicon));
        }
        if effective_scheme.is_empty() {
            return Self(None);
        }
        let Ok(raw_host) = <&str>::try_from(page) else {
            return Self(None);
        };
        let Ok(host) = String::try_from(PublicDnsHost(raw_host)) else {
            return Self(None);
        };
        Self(Some(format!(
            "{effective_scheme}://favicon/host/{host}.png"
        )))
    }
}

pub struct FaviconHash(pub String);

impl From<&str> for FaviconHash {
    fn from(url: &str) -> Self {
        const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
        let mut hash = OFFSET;
        for byte in url.as_bytes() {
            hash ^= u128::from(*byte);
            hash = hash.wrapping_mul(PRIME);
        }
        Self(format!("{hash:032x}"))
    }
}

impl TryFrom<FaviconProxyUrl<'_>> for String {
    type Error = ();

    fn try_from(encoded: FaviconProxyUrl<'_>) -> Result<Self, Self::Error> {
        let encoded = encoded.0;
        if encoded.is_empty() || encoded.len() > MAX_ENCODED_FAVICON_URL_BYTES {
            return Err(());
        }
        let bytes = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| ())?;
        let raw = Self::from_utf8(bytes).map_err(|_| ())?;
        if raw.len() > MAX_EXTERNAL_FAVICON_URL_BYTES || raw.chars().any(char::is_control) {
            return Err(());
        }
        let lower = raw.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://")) {
            return Err(());
        }
        let host = <&str>::try_from(FaviconUrl(&raw))?.to_ascii_lowercase();
        if Self::try_from(PublicDnsHost(&host)).is_err() {
            return Err(());
        }
        Ok(raw)
    }
}

pub struct AgentFavicon(pub Option<String>);

impl From<&str> for AgentFavicon {
    fn from(agent_id: &str) -> Self {
        Self(
            AgentIcon::try_from(agent_id)
                .ok()
                .map(|icon| AgentIconDataUri::from((icon, AgentIconVariant::Color)).0)
                .or_else(|| MatchedLogo::from(agent_id).0.map(String::from)),
        )
    }
}

mod components {
    use super::{FaviconScheme, FaviconUrl, ResolvedFavicon};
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
        let src =
            ResolvedFavicon::from((FaviconUrl(&url), favicon_url.as_str(), scheme.as_str())).0;
        let is_theme_icon = (favicon_url
            .starts_with("https://cdn.agentclientprotocol.com/registry/")
            && favicon_url.ends_with(".svg"))
            || src.as_deref().is_some_and(|source| {
                source.starts_with("https://cdn.agentclientprotocol.com/registry/")
                    && source.ends_with(".svg")
            });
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
            let source =
                ResolvedFavicon::from((FaviconUrl(&url), favicon_url.as_str(), scheme.as_str())).0;
            let key = source.clone().unwrap_or_default();
            let next = generation.peek().wrapping_add(1);
            generation.set(next);
            fallback_for.set(None);
            failed_for.set(None);
            if source.is_none() {
                spawn(async move {
                    Platform::Sleep(FALLBACK_DELAY_MS).await;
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
                                    Platform::Sleep(FALLBACK_DELAY_MS).await;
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
            <&str>::try_from(FaviconUrl("https://example.com/path")).ok(),
            Some("example.com")
        );
    }

    #[test]
    fn host_extracted_from_http_url() {
        assert_eq!(
            <&str>::try_from(FaviconUrl("http://example.com/")).ok(),
            Some("example.com")
        );
    }

    #[test]
    fn host_extracted_when_query_string_present() {
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://www.google.com/search?q=mistral.ai")).ok(),
            Some("www.google.com")
        );
    }

    #[test]
    fn host_extracted_when_fragment_present() {
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://example.com#frag")).ok(),
            Some("example.com")
        );
    }

    #[test]
    fn host_none_for_non_http_scheme() {
        assert_eq!(<&str>::try_from(FaviconUrl("vmux://history/")).ok(), None);
        assert_eq!(<&str>::try_from(FaviconUrl("ftp://example.com")).ok(), None);
        assert_eq!(<&str>::try_from(FaviconUrl("")).ok(), None);
    }

    #[test]
    fn host_none_when_empty_after_scheme() {
        assert_eq!(<&str>::try_from(FaviconUrl("https://")).ok(), None);
    }

    #[test]
    fn agent_maps_vibe() {
        assert_eq!(
            AgentFavicon::from("mistral-vibe").0,
            Some(AgentIconDataUri::from((AgentIcon::Mistral, AgentIconVariant::Color)).0)
        );
    }

    #[test]
    fn agent_maps_claude() {
        assert_eq!(
            AgentFavicon::from("claude-acp").0,
            Some(AgentIconDataUri::from((AgentIcon::Claude, AgentIconVariant::Color)).0)
        );
    }

    #[test]
    fn agent_maps_codex() {
        assert_eq!(
            AgentFavicon::from("codex-acp").0,
            Some(AgentIconDataUri::from((AgentIcon::Codex, AgentIconVariant::Color)).0)
        );
    }

    #[test]
    fn unknown_agent_returns_none() {
        assert_eq!(AgentFavicon::from("unknown").0, None);
    }

    #[test]
    fn official_icons_resolve_offline_and_explicit_external_icons_proxy_safely() {
        let official = "https://cdn.agentclientprotocol.com/registry/v1/latest/claude-acp.svg";
        assert!(
            ResolvedFavicon::from((FaviconUrl("vmux://sessions/"), official, ""))
                .0
                .unwrap()
                .starts_with("data:image/svg+xml;base64,")
        );
        let external = "https://provider.example/custom-logo.svg";
        let resolved_external =
            ResolvedFavicon::from((FaviconUrl("vmux://sessions/"), external, ""))
                .0
                .unwrap();
        let encoded_external = resolved_external
            .strip_prefix("vmux://favicon/url/")
            .unwrap();
        assert_eq!(
            String::try_from(FaviconProxyUrl(encoded_external))
                .ok()
                .as_deref(),
            Some(external)
        );
        let resolved_custom = ResolvedFavicon::from((FaviconUrl("app://sessions/"), external, ""))
            .0
            .unwrap();
        let encoded_custom = resolved_custom.strip_prefix("app://favicon/url/").unwrap();
        assert_eq!(
            String::try_from(FaviconProxyUrl(encoded_custom))
                .ok()
                .as_deref(),
            Some(external)
        );
        let unknown = "https://cdn.agentclientprotocol.com/registry/v1/latest/new-agent.svg";
        let resolved_unknown = ResolvedFavicon::from((FaviconUrl("vmux://sessions/"), unknown, ""))
            .0
            .unwrap();
        let encoded_unknown = resolved_unknown
            .strip_prefix("vmux://favicon/url/")
            .unwrap();
        assert_eq!(
            String::try_from(FaviconProxyUrl(encoded_unknown))
                .ok()
                .as_deref(),
            Some(unknown)
        );
    }

    #[test]
    fn favicon_src_proxies_original_url_and_rejects_private_hosts() {
        let resolved = ResolvedFavicon::from((
            FaviconUrl("https://example.com/"),
            "https://cdn.example.com/icon.png",
            "vmux",
        ))
        .0
        .unwrap();
        let encoded = resolved.strip_prefix("vmux://favicon/url/").unwrap();
        assert_eq!(
            String::try_from(FaviconProxyUrl(encoded)).ok().as_deref(),
            Some("https://cdn.example.com/icon.png")
        );
        assert_eq!(
            ResolvedFavicon::from((
                FaviconUrl("https://example.com/"),
                "http://127.0.0.1/icon.ico",
                "vmux"
            ))
            .0,
            Some("vmux://favicon/host/example.com.png".to_string())
        );
        assert_eq!(
            ResolvedFavicon::from((
                FaviconUrl("https://localhost/"),
                "https://localhost/icon.ico",
                "vmux"
            ))
            .0,
            None
        );
        assert_eq!(
            ResolvedFavicon::from((
                FaviconUrl("https://example.com/"),
                "https://cdn.example.com/icon.png",
                ""
            ))
            .0,
            None
        );
    }

    #[test]
    fn favicon_src_falls_back_to_vmux_proxy_for_http_url() {
        assert_eq!(
            ResolvedFavicon::from((FaviconUrl("https://mistral.ai/"), "", "vmux")).0,
            Some("vmux://favicon/host/mistral.ai.png".to_string())
        );
        assert_eq!(
            ResolvedFavicon::from((FaviconUrl("https://mistral.ai/"), "", "app")).0,
            Some("app://favicon/host/mistral.ai.png".to_string())
        );
    }

    #[test]
    fn favicon_src_falls_back_to_vmux_proxy_for_google_search() {
        assert_eq!(
            ResolvedFavicon::from((
                FaviconUrl("https://www.google.com/search?q=mistral.ai"),
                "",
                "vmux"
            ))
            .0,
            Some("vmux://favicon/host/www.google.com.png".to_string())
        );
    }

    #[test]
    fn favicon_src_uses_the_page_host_for_vmux_pages() {
        assert_eq!(
            ResolvedFavicon::from((FaviconUrl("vmux://history/"), "", "")).0,
            Some("vmux://history/assets/favicons/history.svg".to_string())
        );
        assert_eq!(
            ResolvedFavicon::from((FaviconUrl("app://history/"), "", "")).0,
            Some("app://history/assets/favicons/history.svg".to_string())
        );
    }

    #[test]
    fn favicon_src_none_for_an_empty_url() {
        assert_eq!(ResolvedFavicon::from((FaviconUrl(""), "", "vmux")).0, None);
    }

    #[test]
    fn agent_maps_gemini() {
        assert_eq!(
            AgentFavicon::from("gemini").0,
            Some(AgentIconDataUri::from((AgentIcon::Gemini, AgentIconVariant::Color)).0)
        );
    }

    #[test]
    fn agent_does_not_over_match_similar_ids() {
        assert_eq!(AgentFavicon::from("claudex").0, None);
    }

    #[test]
    fn host_strips_userinfo_and_port_and_preserves_ipv6() {
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://user:pass@example.com/path")).ok(),
            Some("example.com")
        );
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://user@corp:secret@example.com:8443/path")).ok(),
            Some("example.com")
        );
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://example.com:8080/path")).ok(),
            Some("example.com")
        );
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://user:pass@[::1]:8080/path")).ok(),
            Some("[::1]")
        );
        assert_eq!(
            ResolvedFavicon::from((
                FaviconUrl("https://user:pass@example.com:8443/path"),
                "",
                "vmux"
            ))
            .0,
            Some("vmux://favicon/host/example.com.png".to_string())
        );
    }

    #[test]
    fn host_rejects_query_injection_and_malformed_authorities() {
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://evil.com&sz=128/path")).ok(),
            None
        );
        assert_eq!(
            ResolvedFavicon::from((FaviconUrl("https://evil.com&sz=128/path"), "", "vmux")).0,
            None
        );
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://evil.com%26x=1/path")).ok(),
            None
        );
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://bad host.com/path")).ok(),
            None
        );
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://example.com:abc/path")).ok(),
            None
        );
        assert_eq!(
            <&str>::try_from(FaviconUrl("https://user:pass@/path")).ok(),
            None
        );
    }
}
