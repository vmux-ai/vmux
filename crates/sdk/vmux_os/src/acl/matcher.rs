use std::net::Ipv6Addr;
use std::path::{Component, Path, PathBuf};

use super::policy::{CapabilityGrant, DenialReason, OriginPattern, SubjectContext, WindowPattern};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GrantVote {
    Allow,
    Deny,
    Ignore,
}

#[derive(Clone, Copy)]
pub(super) struct SubjectMatchesGrant(pub(super) bool);

impl From<(&SubjectContext, &CapabilityGrant)> for SubjectMatchesGrant {
    fn from((subject, grant): (&SubjectContext, &CapabilityGrant)) -> Self {
        if grant.windows.is_empty() || grant.origins.is_empty() {
            return Self(false);
        }
        let window_ok = grant.windows.iter().any(|pattern| match pattern {
            WindowPattern::Exact(expected) => subject.window == *expected,
            WindowPattern::Prefix(prefix) => subject.window.starts_with(prefix.as_str()),
            WindowPattern::Any => true,
        });
        if !window_ok {
            return Self(false);
        }
        let origin_ok = grant
            .origins
            .iter()
            .any(|pattern| OriginMatched::from((subject.origin.as_str(), pattern)).0);
        Self(origin_ok)
    }
}

#[derive(Clone, Copy)]
struct OriginMatched(bool);

impl From<(&str, &OriginPattern)> for OriginMatched {
    fn from((raw_origin, pattern): (&str, &OriginPattern)) -> Self {
        let Some(actual) = CanonicalOrigin::from(raw_origin).0 else {
            return Self(false);
        };
        let matched = match pattern {
            OriginPattern::Exact(expected) => CanonicalOrigin::from(expected.as_str())
                .0
                .is_some_and(|target| actual == target),
            OriginPattern::Scheme(expected) => NormalizedScheme::from(expected.as_str())
                .0
                .is_some_and(|target| actual.0.eq_ignore_ascii_case(target)),
            OriginPattern::Localhost => {
                matches!(actual.1.as_str(), "localhost" | "127.0.0.1" | "[::1]")
            }
            OriginPattern::Any => true,
        };
        Self(matched)
    }
}

struct CanonicalOrigin(Option<(String, String, Option<u16>)>);

impl From<&str> for CanonicalOrigin {
    fn from(raw: &str) -> Self {
        let parse_port = |port_raw: &str| -> Option<u16> {
            if port_raw.is_empty() || !port_raw.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            port_raw.parse::<u16>().ok()
        };
        let parsed = (|| {
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || trimmed
                    .bytes()
                    .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
            {
                return None;
            }
            let (scheme_raw, rest) = trimmed.split_once("://")?;
            let mut scheme_chars = scheme_raw.chars();
            if !scheme_chars.next()?.is_ascii_alphabetic()
                || !scheme_chars
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
            {
                return None;
            }
            let scheme = scheme_raw.to_ascii_lowercase();
            let authority = rest.strip_suffix('/').unwrap_or(rest);
            if authority.is_empty() || authority.contains(['/', '?', '#', '@', '\\']) {
                return None;
            }
            let (host, explicit_port) = if let Some(after_bracket) = authority.strip_prefix('[') {
                let (host_raw, remainder) = after_bracket.split_once(']')?;
                let addr: Ipv6Addr = host_raw.parse().ok()?;
                let port = if remainder.is_empty() {
                    None
                } else {
                    Some(parse_port(remainder.strip_prefix(':')?)?)
                };
                (format!("[{addr}]"), port)
            } else {
                if authority.contains(['[', ']']) {
                    return None;
                }
                let (host_raw, port) = match authority.split_once(':') {
                    Some((host_raw, port_raw)) => (host_raw, Some(parse_port(port_raw)?)),
                    None => (authority, None),
                };
                if host_raw.is_empty() || host_raw.contains(':') {
                    return None;
                }
                (host_raw.to_ascii_lowercase(), port)
            };
            let default_port = match scheme.as_str() {
                "http" | "ws" => Some(80),
                "https" | "wss" => Some(443),
                _ => None,
            };
            Some((scheme, host, explicit_port.or(default_port)))
        })();
        Self(parsed)
    }
}

#[derive(Clone, Copy)]
struct NormalizedScheme<'a>(Option<&'a str>);

impl<'a> From<&'a str> for NormalizedScheme<'a> {
    fn from(raw: &'a str) -> Self {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_suffix("://")
            .or_else(|| trimmed.strip_suffix(':'))
            .unwrap_or(trimmed);
        let mut chars = stripped.chars();
        let Some(first) = chars.next() else {
            return Self(None);
        };
        if !first.is_ascii_alphabetic()
            || !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
        {
            return Self(None);
        }
        Self(Some(stripped))
    }
}

#[derive(Clone, Copy)]
struct EventMatched(bool);

impl From<(&str, &str)> for EventMatched {
    fn from((event_id, pattern): (&str, &str)) -> Self {
        if event_id.is_empty() || pattern.is_empty() {
            return Self(false);
        }
        if pattern == "*" {
            return Self(true);
        }
        if let Some(prefix) = pattern.strip_suffix('*') {
            return Self(event_id.starts_with(prefix));
        }
        Self(event_id == pattern)
    }
}

pub(super) struct NormalizedPath(pub(super) PathBuf);

impl TryFrom<&Path> for NormalizedPath {
    type Error = DenialReason;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let raw = path.as_os_str();
        if raw.is_empty() || raw.as_encoded_bytes().contains(&0) {
            return Err(DenialReason::InvalidPath);
        }
        let mut normalized = PathBuf::new();
        let mut has_root = false;
        for component in path.components() {
            match component {
                Component::ParentDir => return Err(DenialReason::PathTraversalRejected),
                Component::CurDir => {}
                Component::RootDir => {
                    has_root = true;
                    normalized.push(component.as_os_str());
                }
                Component::Prefix(_) | Component::Normal(_) => {
                    normalized.push(component.as_os_str());
                }
            }
        }
        if !has_root {
            return Err(DenialReason::InvalidPath);
        }
        Ok(Self(normalized))
    }
}

#[derive(Clone, Copy)]
pub(super) struct IpcVote<'a> {
    pub(super) event_id: &'a str,
    pub(super) allow: &'a [String],
    pub(super) deny: &'a [String],
}

impl From<IpcVote<'_>> for GrantVote {
    fn from(input: IpcVote<'_>) -> Self {
        if input
            .deny
            .iter()
            .any(|pattern| EventMatched::from((input.event_id, pattern.as_str())).0)
        {
            return Self::Deny;
        }
        if input
            .allow
            .iter()
            .any(|pattern| EventMatched::from((input.event_id, pattern.as_str())).0)
        {
            return Self::Allow;
        }
        Self::Ignore
    }
}

#[derive(Clone, Copy)]
pub(super) struct FsVote<'a> {
    pub(super) path: &'a Path,
    pub(super) allow: &'a [PathBuf],
    pub(super) deny: &'a [PathBuf],
    pub(super) permitted: bool,
}

impl From<FsVote<'_>> for GrantVote {
    fn from(input: FsVote<'_>) -> Self {
        let contained_in = |roots: &[PathBuf]| {
            for root in roots {
                if let Ok(normalized_root) = NormalizedPath::try_from(root.as_path())
                    && input.path.starts_with(&normalized_root.0)
                {
                    return true;
                }
            }
            false
        };
        if contained_in(input.deny) {
            return Self::Deny;
        }
        if input.permitted && contained_in(input.allow) {
            return Self::Allow;
        }
        Self::Ignore
    }
}

#[derive(Clone, Copy)]
pub(super) struct SchemeVote<'a> {
    pub(super) scheme: &'a str,
    pub(super) allow: &'a [String],
}

impl From<SchemeVote<'_>> for GrantVote {
    fn from(input: SchemeVote<'_>) -> Self {
        let Some(actual) = NormalizedScheme::from(input.scheme).0 else {
            return Self::Ignore;
        };
        let matched = input.allow.iter().any(|allowed| {
            NormalizedScheme::from(allowed.as_str())
                .0
                .is_some_and(|target| actual.eq_ignore_ascii_case(target))
        });
        if matched { Self::Allow } else { Self::Ignore }
    }
}

#[derive(Clone, Copy)]
pub(super) struct NetworkVote<'a> {
    pub(super) origin: &'a str,
    pub(super) allow: &'a [OriginPattern],
    pub(super) deny: &'a [OriginPattern],
}

impl From<NetworkVote<'_>> for GrantVote {
    fn from(input: NetworkVote<'_>) -> Self {
        if input
            .deny
            .iter()
            .any(|pattern| OriginMatched::from((input.origin, pattern)).0)
        {
            return Self::Deny;
        }
        if input
            .allow
            .iter()
            .any(|pattern| OriginMatched::from((input.origin, pattern)).0)
        {
            return Self::Allow;
        }
        Self::Ignore
    }
}
