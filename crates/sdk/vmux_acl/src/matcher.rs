use std::net::Ipv6Addr;
use std::path::{Component, Path, PathBuf};

use crate::policy::{
    AclDecision, CapabilityGrant, CapabilityId, DenialReason, OriginPattern, WindowPattern,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GrantVote {
    Allow,
    Deny,
    Ignore,
}

pub(crate) struct SubjectMatcher<'a> {
    pub(crate) window: &'a str,
    pub(crate) origin: &'a str,
}

impl SubjectMatcher<'_> {
    pub(crate) fn evaluate_grants<'a>(
        &self,
        grants: impl IntoIterator<Item = &'a CapabilityGrant>,
        vote: impl Fn(&CapabilityGrant) -> GrantVote,
    ) -> AclDecision {
        let mut allowed: Option<&CapabilityId> = None;
        for grant in grants {
            if !self.matches_grant(&grant.windows, &grant.origins) {
                continue;
            }
            match vote(grant) {
                GrantVote::Deny => {
                    return AclDecision::Denied {
                        reason: DenialReason::ExplicitlyDenied,
                    };
                }
                GrantVote::Allow if allowed.is_none_or(|cur| &grant.id < cur) => {
                    allowed = Some(&grant.id);
                }
                GrantVote::Allow | GrantVote::Ignore => {}
            }
        }
        match allowed {
            Some(id) => AclDecision::Allowed {
                matched_grant: id.clone(),
            },
            None => AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant,
            },
        }
    }

    pub(crate) fn matches_grant(
        &self,
        windows: &[WindowPattern],
        origins: &[OriginPattern],
    ) -> bool {
        if windows.is_empty() || origins.is_empty() {
            return false;
        }
        let window_ok = windows.iter().any(|pattern| self.matches_window(pattern));
        if !window_ok {
            return false;
        }
        let origin = OriginMatcher(self.origin);
        origins.iter().any(|pattern| origin.matches(pattern))
    }

    fn matches_window(&self, pattern: &WindowPattern) -> bool {
        match pattern {
            WindowPattern::Exact(expected) => self.window == expected,
            WindowPattern::Prefix(prefix) => self.window.starts_with(prefix.as_str()),
            WindowPattern::Any => true,
        }
    }
}

pub(crate) struct OriginMatcher<'a>(pub(crate) &'a str);

impl OriginMatcher<'_> {
    pub(crate) fn vote_network(
        &self,
        allow: &[OriginPattern],
        deny: &[OriginPattern],
    ) -> GrantVote {
        if deny.iter().any(|pattern| self.matches(pattern)) {
            return GrantVote::Deny;
        }
        if allow.iter().any(|pattern| self.matches(pattern)) {
            return GrantVote::Allow;
        }
        GrantVote::Ignore
    }

    pub(crate) fn matches(&self, pattern: &OriginPattern) -> bool {
        let Some(actual) = self.canonical_origin() else {
            return false;
        };
        match pattern {
            OriginPattern::Exact(expected) => OriginMatcher(expected)
                .canonical_origin()
                .is_some_and(|target| actual == target),
            OriginPattern::Scheme(expected) => PatternMatcher(expected)
                .normalized_scheme()
                .is_some_and(|target| actual.0.eq_ignore_ascii_case(target)),
            OriginPattern::Localhost => {
                matches!(actual.1.as_str(), "localhost" | "127.0.0.1" | "[::1]")
            }
            OriginPattern::Any => true,
        }
    }

    fn canonical_origin(&self) -> Option<(String, String, Option<u16>)> {
        let trimmed = self.0.trim();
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
            || !scheme_chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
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
                Some(Self::parse_port(remainder.strip_prefix(':')?)?)
            };
            (format!("[{addr}]"), port)
        } else {
            if authority.contains(['[', ']']) {
                return None;
            }
            let (host_raw, port) = match authority.split_once(':') {
                Some((host_raw, port_raw)) => (host_raw, Some(Self::parse_port(port_raw)?)),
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
    }

    fn parse_port(raw: &str) -> Option<u16> {
        if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        raw.parse::<u16>().ok()
    }
}

pub(crate) struct PatternMatcher<'a>(pub(crate) &'a str);

impl<'a> PatternMatcher<'a> {
    pub(crate) fn vote_ipc(&self, allow: &[String], deny: &[String]) -> GrantVote {
        if deny.iter().any(|pattern| self.matches_event(pattern)) {
            return GrantVote::Deny;
        }
        if allow.iter().any(|pattern| self.matches_event(pattern)) {
            return GrantVote::Allow;
        }
        GrantVote::Ignore
    }

    pub(crate) fn vote_scheme(&self, allow: &[String]) -> GrantVote {
        if allow.iter().any(|allowed| self.matches_scheme(allowed)) {
            GrantVote::Allow
        } else {
            GrantVote::Ignore
        }
    }

    pub(crate) fn matches_event(&self, pattern: &str) -> bool {
        if self.0.is_empty() || pattern.is_empty() {
            return false;
        }
        if pattern == "*" {
            return true;
        }
        if let Some(prefix) = pattern.strip_suffix('*') {
            return self.0.starts_with(prefix);
        }
        self.0 == pattern
    }

    pub(crate) fn matches_scheme(&self, allowed: &str) -> bool {
        let Some(actual) = self.normalized_scheme() else {
            return false;
        };
        let Some(target) = PatternMatcher(allowed).normalized_scheme() else {
            return false;
        };
        actual.eq_ignore_ascii_case(target)
    }

    pub(crate) fn normalized_scheme(&self) -> Option<&'a str> {
        let trimmed = self.0.trim();
        let stripped = trimmed
            .strip_suffix("://")
            .or_else(|| trimmed.strip_suffix(':'))
            .unwrap_or(trimmed);
        let mut chars = stripped.chars();
        let first = chars.next()?;
        if !first.is_ascii_alphabetic() {
            return None;
        }
        if !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
            return None;
        }
        Some(stripped)
    }
}

pub(crate) struct PathMatcher<'a>(pub(crate) &'a Path);

impl PathMatcher<'_> {
    pub(crate) fn normalize(&self) -> Result<PathBuf, DenialReason> {
        let raw = self.0.as_os_str();
        if raw.is_empty() || raw.as_encoded_bytes().contains(&0) {
            return Err(DenialReason::InvalidPath);
        }
        let mut normalized = PathBuf::new();
        let mut has_root = false;
        for component in self.0.components() {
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
        Ok(normalized)
    }

    pub(crate) fn vote_fs(
        &self,
        allow: &[PathBuf],
        deny: &[PathBuf],
        permitted: bool,
    ) -> GrantVote {
        if self.contained_in(deny) {
            return GrantVote::Deny;
        }
        if permitted && self.contained_in(allow) {
            return GrantVote::Allow;
        }
        GrantVote::Ignore
    }

    pub(crate) fn contained_in(&self, roots: &[PathBuf]) -> bool {
        for root in roots {
            if let Ok(normalized_root) = PathMatcher(root.as_path()).normalize()
                && self.0.starts_with(&normalized_root)
            {
                return true;
            }
        }
        false
    }
}
