use std::error::Error;
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoutePattern<'a> {
    pub url: &'a str,
    pub owns_subtree: bool,
}

impl<'a> From<(&'a str, bool)> for RoutePattern<'a> {
    fn from((url, owns_subtree): (&'a str, bool)) -> Self {
        Self { url, owns_subtree }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteMatch<'a>(pub RoutePattern<'a>, pub &'a str);

impl From<RouteMatch<'_>> for bool {
    fn from(input: RouteMatch<'_>) -> Self {
        Option::<(Self, usize)>::from(input).is_some()
    }
}

impl From<RouteMatch<'_>> for Option<(bool, usize)> {
    fn from(input: RouteMatch<'_>) -> Self {
        let RouteMatch(pattern, candidate) = input;
        if let Some(scheme) = pattern.url.strip_suffix("://") {
            let matches = candidate
                .split_once("://")
                .is_some_and(|(candidate, _)| candidate.eq_ignore_ascii_case(scheme));
            return matches.then_some((false, pattern.url.len()));
        }
        if let (Ok(base), Ok(candidate)) = (
            VmuxRoute::try_from(pattern.url),
            VmuxRoute::try_from(candidate),
        ) {
            let base_canonical = VmuxRoute::from(CanonicalRoute(&base));
            let candidate_canonical = VmuxRoute::from(CanonicalRoute(&candidate));
            let exact = candidate_canonical.as_ref().host_str()
                == base_canonical.as_ref().host_str()
                && candidate_canonical.as_ref().path().trim_end_matches('/')
                    == base_canonical.as_ref().path().trim_end_matches('/');
            let has_prefix = |value: &VmuxRoute, root: &VmuxRoute| -> bool {
                if value.as_ref().host_str() != root.as_ref().host_str() {
                    return false;
                }
                let root_path = root.as_ref().path().trim_end_matches('/');
                let path = value.as_ref().path().trim_end_matches('/');
                path == root_path
                    || path
                        .strip_prefix(root_path)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            };
            let in_subtree =
                has_prefix(&candidate, &base) || has_prefix(&candidate_canonical, &base_canonical);
            let matches = exact || (pattern.owns_subtree && in_subtree);
            return matches.then_some((exact, pattern.url.len()));
        }
        let (Ok(base), Ok(candidate)) = (url::Url::parse(pattern.url), url::Url::parse(candidate))
        else {
            return None;
        };
        let same_host = match (base.host_str(), candidate.host_str()) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            (None, None) => true,
            _ => false,
        };
        if base.scheme() != candidate.scheme()
            || !same_host
            || base.port_or_known_default() != candidate.port_or_known_default()
        {
            return None;
        }
        let base_path = base.path().trim_end_matches('/');
        let candidate_path = candidate.path().trim_end_matches('/');
        let exact = candidate_path == base_path;
        let matches = exact
            || (pattern.owns_subtree
                && candidate_path
                    .strip_prefix(base_path)
                    .is_some_and(|suffix| suffix.starts_with('/')));
        matches.then_some((exact, pattern.url.len()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VmuxRoute(url::Url);

impl AsRef<url::Url> for VmuxRoute {
    fn as_ref(&self) -> &url::Url {
        &self.0
    }
}

impl VmuxRoute {
    pub const SCHEME: &str = "vmux";
    pub const SCHEME_PREFIX: &str = "vmux://";
    pub const SESSIONS_ROOT: &str = "vmux://sessions/";
    pub const TOOLS_ROOT: &str = "vmux://tools/";
}

impl<'a> From<&'a VmuxRoute> for Vec<&'a str> {
    fn from(route: &'a VmuxRoute) -> Self {
        route
            .0
            .path()
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CanonicalRoute<'a>(pub &'a VmuxRoute);

impl From<CanonicalRoute<'_>> for VmuxRoute {
    fn from(route: CanonicalRoute<'_>) -> Self {
        let mut url = route.0.0.clone();
        let root = url.path() == "/";
        let host = url.host_str().unwrap_or_default().to_string();
        if host == "extensions" && root {
            let _ = url.set_host(Some("tools"));
            url.set_path("/extensions");
            return Self(url);
        }
        match (host.as_str(), root) {
            ("containers", true) => {
                let _ = url.set_host(Some("vm"));
                url.set_path("/docker/containers");
            }
            ("docker", _) => {
                let path = if root {
                    "/containers".to_string()
                } else {
                    url.path().to_string()
                };
                let _ = url.set_host(Some("vm"));
                url.set_path(&format!("/docker{path}"));
            }
            ("agents", true) => {
                let _ = url.set_host(Some("tools"));
                url.set_path("/acp");
            }
            ("tools", true) => url.set_path("/acp"),
            ("connectors", true) => {
                let _ = url.set_host(Some("tools"));
                url.set_path("/connectors");
            }
            ("lsp", true) => {
                let _ = url.set_host(Some("tools"));
                url.set_path("/lsp");
            }
            ("cheatsheet" | "cheetsheet", true) => {
                let _ = url.set_host(Some("shortcuts"));
                url.set_path("/");
            }
            _ => {}
        }
        Self(url)
    }
}

impl fmt::Display for VmuxRoute {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.as_str())
    }
}

impl FromStr for VmuxRoute {
    type Err = InvalidVmuxRoute;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value)
    }
}

impl TryFrom<&str> for VmuxRoute {
    type Error = InvalidVmuxRoute;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let mut url = url::Url::parse(value.trim()).map_err(|_| InvalidVmuxRoute::InvalidUrl)?;
        if url.scheme() != Self::SCHEME {
            return Err(InvalidVmuxRoute::WrongScheme);
        }
        if url.host_str().is_none() {
            return Err(InvalidVmuxRoute::MissingHost);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(InvalidVmuxRoute::Credentials);
        }
        if url.port().is_some() {
            return Err(InvalidVmuxRoute::Port);
        }
        if let Some(host) = url.host_str().map(str::to_ascii_lowercase) {
            let _ = url.set_host(Some(&host));
        }
        if url.path().is_empty() {
            url.set_path("/");
        }
        Ok(Self(url))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidVmuxRoute {
    InvalidUrl,
    WrongScheme,
    MissingHost,
    Credentials,
    Port,
}

impl fmt::Display for InvalidVmuxRoute {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidUrl => "invalid URL",
            Self::WrongScheme => "route scheme is not vmux",
            Self::MissingHost => "vmux route has no host",
            Self::Credentials => "vmux route cannot contain credentials",
            Self::Port => "vmux route cannot contain a port",
        })
    }
}

impl Error for InvalidVmuxRoute {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes_root_routes_and_legacy_aliases() {
        let cases = [
            (" vmux://terminal ", "vmux://terminal/"),
            ("vmux://tools/", "vmux://tools/acp"),
            ("vmux://agents", "vmux://tools/acp"),
            ("vmux://lsp/", "vmux://tools/lsp"),
            ("vmux://extensions", "vmux://tools/extensions"),
            ("vmux://tools/extensions", "vmux://tools/extensions"),
            ("vmux://connectors/", "vmux://tools/connectors"),
            ("vmux://connectors", "vmux://tools/connectors"),
            ("vmux://tools/connectors", "vmux://tools/connectors"),
            ("vmux://tools/mcp", "vmux://tools/mcp"),
            ("vmux://tools/mcp/", "vmux://tools/mcp/"),
            ("vmux://cheatsheet/", "vmux://shortcuts/"),
            ("vmux://cheetsheet", "vmux://shortcuts/"),
            ("vmux://containers/", "vmux://vm/docker/containers"),
            ("vmux://docker", "vmux://vm/docker/containers"),
            ("vmux://docker/containers", "vmux://vm/docker/containers"),
            ("vmux://vm", "vmux://vm/"),
            ("vmux://vm/docker", "vmux://vm/docker"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                VmuxRoute::try_from(input)
                    .ok()
                    .map(|route| VmuxRoute::from(CanonicalRoute(&route)).to_string())
                    .as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn canonicalization_preserves_query_and_fragment() {
        assert_eq!(
            VmuxRoute::try_from("vmux://lsp/?source=menu#catalog")
                .ok()
                .map(|route| VmuxRoute::from(CanonicalRoute(&route)).to_string())
                .as_deref(),
            Some("vmux://tools/lsp?source=menu#catalog")
        );
        assert_eq!(
            VmuxRoute::try_from("vmux://containers/?source=bookmark#logs")
                .ok()
                .map(|route| VmuxRoute::from(CanonicalRoute(&route)).to_string())
                .as_deref(),
            Some("vmux://vm/docker/containers?source=bookmark#logs")
        );
    }

    #[test]
    fn rejects_non_vmux_and_ambiguous_authorities() {
        for input in [
            "https://terminal/",
            "vmux:///terminal",
            "vmux://user@terminal/",
            "vmux://terminal:42/",
        ] {
            assert!(VmuxRoute::try_from(input).is_err(), "accepted {input}");
        }
    }

    #[test]
    fn canonical_routes_round_trip() {
        for input in [
            "vmux://start/",
            "vmux://sessions/codex/cli/session",
            "vmux://error/?title=Not%20Found#details",
        ] {
            let route = VmuxRoute::try_from(input).expect("route");
            let reparsed = VmuxRoute::try_from(route.to_string().as_str()).expect("round trip");
            assert_eq!(reparsed, route);
        }
    }

    #[test]
    fn route_patterns_ignore_query_fragment_and_trailing_slash() {
        let exact = RoutePattern::from(("vmux://projects/", false));
        assert!(bool::from(RouteMatch(
            exact,
            "vmux://projects?view=grid#active",
        )));
        assert!(!bool::from(RouteMatch(exact, "vmux://projects/one")));

        let containers = RoutePattern::from(("vmux://vm/docker/containers", true));
        assert!(bool::from(RouteMatch(
            containers,
            "vmux://containers/?source=bookmark",
        )));
        assert!(bool::from(RouteMatch(containers, "vmux://docker/")));
        assert!(!bool::from(RouteMatch(containers, "vmux://docker/images")));
        assert!(!bool::from(RouteMatch(
            containers,
            "vmux://kubernetes/pods",
        )));
        assert!(bool::from(RouteMatch(
            containers,
            "vmux://vm/docker/containers/groups/cloud/info",
        )));
        assert!(bool::from(RouteMatch(
            containers,
            "vmux://docker/containers/groups/cloud/info",
        )));
        let legacy = RoutePattern::from(("vmux://docker/containers", true));
        assert!(bool::from(RouteMatch(
            legacy,
            "vmux://vm/docker/containers/groups/cloud/info",
        )));
        assert!(bool::from(RouteMatch(
            legacy,
            "vmux://docker/containers/groups/cloud/info",
        )));
        assert!(!bool::from(RouteMatch(
            containers,
            "vmux://vm/kubernetes/containers",
        )));

        let subtree = RoutePattern::from(("https://example.com/tools/", true));
        assert!(bool::from(RouteMatch(
            subtree,
            "https://example.com/tools/git?branch=main",
        )));
        assert!(!bool::from(RouteMatch(
            subtree,
            "https://example.com/toolsmith",
        )));

        let local = RoutePattern::from(("http://127.0.0.1:8080/app", true));
        assert!(bool::from(RouteMatch(
            local,
            "http://127.0.0.1:8080/app/view",
        )));
        assert!(!bool::from(RouteMatch(
            local,
            "http://127.0.0.1:9999/app/view",
        )));

        let scheme = RoutePattern::from(("https://", true));
        assert!(!bool::from(RouteMatch(scheme, "https:javascript:alert(1)")));
        assert!(
            Option::<(bool, usize)>::from(RouteMatch(subtree, "https://example.com/tools/git"))
                > Option::<(bool, usize)>::from(RouteMatch(
                    scheme,
                    "https://example.com/tools/git",
                ))
        );
    }
}
