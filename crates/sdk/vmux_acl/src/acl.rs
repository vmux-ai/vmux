use std::path::Path;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use crate::matcher::{GrantVote, OriginMatcher, PathMatcher, PatternMatcher, SubjectMatcher};
use crate::policy::{AclDecision, CapabilityGrant, CapabilityId, DenialReason, SubjectContext};

#[derive(SystemParam)]
pub struct Acl<'w, 's> {
    grants: Query<'w, 's, &'static CapabilityGrant>,
}

impl Acl<'_, '_> {
    pub fn check_ipc(&self, subject: &SubjectContext, event_id: &str) -> AclDecision {
        let event = PatternMatcher(event_id);
        self.evaluate(subject, |g| {
            event.vote_ipc(&g.ipc.allow_events, &g.ipc.deny_events)
        })
    }

    pub fn check_fs_read(&self, subject: &SubjectContext, path: &Path) -> AclDecision {
        self.check_fs(subject, path, false)
    }

    pub fn check_fs_write(&self, subject: &SubjectContext, path: &Path) -> AclDecision {
        self.check_fs(subject, path, true)
    }

    pub fn check_shell_open(&self, subject: &SubjectContext, scheme: &str) -> AclDecision {
        let scheme_matcher = PatternMatcher(scheme);
        self.evaluate(subject, |g| {
            scheme_matcher.vote_scheme(&g.shell.allow_open_schemes)
        })
    }

    pub fn check_shell_reveal(&self, subject: &SubjectContext) -> AclDecision {
        self.evaluate(subject, |g| {
            if g.shell.allow_reveal {
                GrantVote::Allow
            } else {
                GrantVote::Ignore
            }
        })
    }

    pub fn check_shell_trash(&self, subject: &SubjectContext) -> AclDecision {
        self.evaluate(subject, |g| {
            if g.shell.allow_trash {
                GrantVote::Allow
            } else {
                GrantVote::Ignore
            }
        })
    }

    pub fn check_network(&self, subject: &SubjectContext, origin: &str) -> AclDecision {
        let target = OriginMatcher(origin);
        self.evaluate(subject, |g| {
            target.vote_network(&g.network.allow_origins, &g.network.deny_origins)
        })
    }

    fn check_fs(&self, subject: &SubjectContext, path: &Path, write: bool) -> AclDecision {
        let normalized = match PathMatcher(path).normalize() {
            Ok(normalized) => normalized,
            Err(reason) => return AclDecision::Denied { reason },
        };
        let target = PathMatcher(&normalized);
        self.evaluate(subject, |g| {
            let permitted = if write { g.fs.write } else { g.fs.read };
            target.vote_fs(&g.fs.allow_roots, &g.fs.deny_roots, permitted)
        })
    }

    fn evaluate(
        &self,
        subject: &SubjectContext,
        vote: impl Fn(&CapabilityGrant) -> GrantVote,
    ) -> AclDecision {
        let matcher = SubjectMatcher {
            window: &subject.window,
            origin: &subject.origin,
        };
        let mut allowed: Option<&CapabilityId> = None;
        for grant in &self.grants {
            if !matcher.matches_grant(&grant.windows, &grant.origins) {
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
}
