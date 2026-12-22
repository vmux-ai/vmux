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
        match pattern {
            OriginPattern::Exact(expected) => {
                let actual = self.0.trim().trim_end_matches('/');
                let target = expected.trim().trim_end_matches('/');
                !actual.is_empty() && actual.eq_ignore_ascii_case(target)
            }
            OriginPattern::Scheme(expected) => self.matches_scheme(expected),
            OriginPattern::Localhost => self.is_localhost(),
            OriginPattern::Any => !self.0.trim().is_empty(),
        }
    }

    fn matches_scheme(&self, expected: &str) -> bool {
        let Some(target) = PatternMatcher(expected).normalized_scheme() else {
            return false;
        };
        let Some((scheme, rest)) = self.0.trim().split_once(':') else {
            return false;
        };
        if rest.is_empty() {
            return false;
        }
        PatternMatcher(scheme)
            .normalized_scheme()
            .is_some_and(|actual| actual.eq_ignore_ascii_case(target))
    }

    fn is_localhost(&self) -> bool {
        let Some((scheme, rest)) = self.0.trim().split_once("://") else {
            return false;
        };
        if PatternMatcher(scheme).normalized_scheme().is_none() {
            return false;
        }
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.is_empty() || authority.contains('@') {
            return false;
        }
        if let Some(after_bracket) = authority.strip_prefix('[') {
            let Some((host, remainder)) = after_bracket.split_once(']') else {
                return false;
            };
            let port_ok = remainder.is_empty()
                || remainder.strip_prefix(':').is_some_and(|port| {
                    !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
                });
            return port_ok && host == "::1";
        }
        let host = match authority.split_once(':') {
            Some((host, port)) => {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return false;
                }
                host
            }
            None => authority,
        };
        host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1"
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
