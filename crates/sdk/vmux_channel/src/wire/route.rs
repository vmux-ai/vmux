#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteMatch<'a> {
    pub pattern_url: &'a str,
    pub owns_subtree: bool,
    pub candidate: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteSpecificity(pub Option<(bool, usize)>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalRouteUrl(pub Option<String>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SameRoutePage(pub bool);

struct ParsedVmuxUrl(url::Url);

impl TryFrom<&str> for ParsedVmuxUrl {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let mut parsed = url::Url::parse(value.trim()).map_err(|_| ())?;
        if parsed.scheme() != "vmux"
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some()
        {
            return Err(());
        }
        if let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) {
            let _ = parsed.set_host(Some(&host));
        }
        if parsed.path().is_empty() {
            parsed.set_path("/");
        }
        Ok(Self(parsed))
    }
}

struct CanonicalVmuxUrl(url::Url);

impl From<&ParsedVmuxUrl> for CanonicalVmuxUrl {
    fn from(route: &ParsedVmuxUrl) -> Self {
        let mut parsed = route.0.clone();
        let root = parsed.path() == "/";
        let host = parsed.host_str().unwrap_or_default().to_string();
        if host == "extensions" && root {
            let _ = parsed.set_host(Some("tools"));
            parsed.set_path("/extensions");
            return Self(parsed);
        }
        match (host.as_str(), root) {
            ("containers", true) => {
                let _ = parsed.set_host(Some("vm"));
                parsed.set_path("/docker/containers");
            }
            ("docker", _) => {
                let path = if root {
                    "/containers".to_string()
                } else {
                    parsed.path().to_string()
                };
                let _ = parsed.set_host(Some("vm"));
                parsed.set_path(&format!("/docker{path}"));
            }
            ("agents", true) => {
                let _ = parsed.set_host(Some("tools"));
                parsed.set_path("/acp");
            }
            ("tools", true) => parsed.set_path("/acp"),
            ("connectors", true) => {
                let _ = parsed.set_host(Some("tools"));
                parsed.set_path("/connectors");
            }
            ("lsp", true) => {
                let _ = parsed.set_host(Some("tools"));
                parsed.set_path("/lsp");
            }
            ("cheatsheet" | "cheetsheet", true) => {
                let _ = parsed.set_host(Some("shortcuts"));
                parsed.set_path("/");
            }
            _ => {}
        }
        Self(parsed)
    }
}

impl From<&str> for CanonicalRouteUrl {
    fn from(value: &str) -> Self {
        let Ok(parsed) = ParsedVmuxUrl::try_from(value) else {
            return Self(None);
        };
        Self(Some(CanonicalVmuxUrl::from(&parsed).0.to_string()))
    }
}

impl From<(&str, &str)> for SameRoutePage {
    fn from((left, right): (&str, &str)) -> Self {
        let (Ok(left), Ok(right)) = (
            ParsedVmuxUrl::try_from(left),
            ParsedVmuxUrl::try_from(right),
        ) else {
            return Self(false);
        };
        let left = CanonicalVmuxUrl::from(&left).0;
        let right = CanonicalVmuxUrl::from(&right).0;
        Self(
            left.host_str() == right.host_str()
                && left.path().trim_end_matches('/') == right.path().trim_end_matches('/'),
        )
    }
}

impl From<RouteMatch<'_>> for RouteSpecificity {
    fn from(input: RouteMatch<'_>) -> Self {
        if let Some(scheme) = input.pattern_url.strip_suffix("://") {
            let matches = input
                .candidate
                .split_once("://")
                .is_some_and(|(candidate, _)| candidate.eq_ignore_ascii_case(scheme));
            return Self(matches.then_some((false, input.pattern_url.len())));
        }
        if let (Ok(base), Ok(candidate)) = (
            ParsedVmuxUrl::try_from(input.pattern_url),
            ParsedVmuxUrl::try_from(input.candidate),
        ) {
            let base_canon = CanonicalVmuxUrl::from(&base).0;
            let cand_canon = CanonicalVmuxUrl::from(&candidate).0;
            let exact = base_canon.host_str() == cand_canon.host_str()
                && base_canon.path().trim_end_matches('/')
                    == cand_canon.path().trim_end_matches('/');
            let raw_prefix = base.0.host_str() == candidate.0.host_str() && {
                let root_path = base.0.path().trim_end_matches('/');
                let path = candidate.0.path().trim_end_matches('/');
                path == root_path
                    || path
                        .strip_prefix(root_path)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            };
            let canon_prefix = base_canon.host_str() == cand_canon.host_str() && {
                let root_path = base_canon.path().trim_end_matches('/');
                let path = cand_canon.path().trim_end_matches('/');
                path == root_path
                    || path
                        .strip_prefix(root_path)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            };
            let matches = exact || (input.owns_subtree && (raw_prefix || canon_prefix));
            return Self(matches.then_some((exact, input.pattern_url.len())));
        }
        let (Ok(base), Ok(candidate)) = (
            url::Url::parse(input.pattern_url),
            url::Url::parse(input.candidate),
        ) else {
            return Self(None);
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
            return Self(None);
        }
        let base_path = base.path().trim_end_matches('/');
        let candidate_path = candidate.path().trim_end_matches('/');
        let exact = candidate_path == base_path;
        let matches = exact
            || (input.owns_subtree
                && candidate_path
                    .strip_prefix(base_path)
                    .is_some_and(|suffix| suffix.starts_with('/')));
        Self(matches.then_some((exact, input.pattern_url.len())))
    }
}
