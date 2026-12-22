use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::AclSet;
use crate::matcher::{GrantVote, OriginMatcher, PathMatcher, PatternMatcher, SubjectMatcher};
use crate::policy::{
    AclAuditEvent, AclDecision, AclEvaluated, CapabilityGrant, CheckFsReadAccess,
    CheckFsWriteAccess, CheckIpcAccess, CheckNetworkAccess, CheckShellOpenAccess,
    CheckShellRevealAccess, CheckShellTrashAccess,
};

pub(super) struct EvaluatePlugin;

impl Plugin for EvaluatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                ipc,
                fs_read,
                fs_write,
                shell_open,
                shell_reveal,
                shell_trash,
                network,
            )
                .in_set(AclSet::Evaluate),
        );
    }
}

fn ipc(
    mut requests: MessageReader<CheckIpcAccess>,
    grants: Query<&CapabilityGrant>,
    mut evaluated: MessageWriter<AclEvaluated>,
    mut audit: MessageWriter<AclAuditEvent>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let matcher = SubjectMatcher {
            window: &request.subject.window,
            origin: &request.subject.origin,
        };
        let event = PatternMatcher(&request.event_id);
        let decision = matcher.evaluate_grants(grants.iter(), |g| {
            event.vote_ipc(&g.ipc.allow_events, &g.ipc.deny_events)
        });
        let target = format!("ipc:{}", request.event_id);
        let audit_event = AclAuditEvent {
            subject: request.subject.clone(),
            resource: target.clone(),
            decision: decision.clone(),
        };
        evaluated.write(AclEvaluated {
            correlation_id: request.correlation_id,
            subject: request.subject.clone(),
            target,
            decision,
        });
        audit.write(audit_event.clone());
        commands.trigger(audit_event);
    }
}

fn fs_read(
    mut requests: MessageReader<CheckFsReadAccess>,
    grants: Query<&CapabilityGrant>,
    mut evaluated: MessageWriter<AclEvaluated>,
    mut audit: MessageWriter<AclAuditEvent>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let decision = match PathMatcher(&request.path).normalize() {
            Ok(normalized) => {
                let matcher = SubjectMatcher {
                    window: &request.subject.window,
                    origin: &request.subject.origin,
                };
                let target_path = PathMatcher(&normalized);
                matcher.evaluate_grants(grants.iter(), |g| {
                    target_path.vote_fs(&g.fs.allow_roots, &g.fs.deny_roots, g.fs.read)
                })
            }
            Err(reason) => AclDecision::Denied { reason },
        };
        let target = format!("fs.read:{}", request.path.display());
        let audit_event = AclAuditEvent {
            subject: request.subject.clone(),
            resource: target.clone(),
            decision: decision.clone(),
        };
        evaluated.write(AclEvaluated {
            correlation_id: request.correlation_id,
            subject: request.subject.clone(),
            target,
            decision,
        });
        audit.write(audit_event.clone());
        commands.trigger(audit_event);
    }
}

fn fs_write(
    mut requests: MessageReader<CheckFsWriteAccess>,
    grants: Query<&CapabilityGrant>,
    mut evaluated: MessageWriter<AclEvaluated>,
    mut audit: MessageWriter<AclAuditEvent>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let decision = match PathMatcher(&request.path).normalize() {
            Ok(normalized) => {
                let matcher = SubjectMatcher {
                    window: &request.subject.window,
                    origin: &request.subject.origin,
                };
                let target_path = PathMatcher(&normalized);
                matcher.evaluate_grants(grants.iter(), |g| {
                    target_path.vote_fs(&g.fs.allow_roots, &g.fs.deny_roots, g.fs.write)
                })
            }
            Err(reason) => AclDecision::Denied { reason },
        };
        let target = format!("fs.write:{}", request.path.display());
        let audit_event = AclAuditEvent {
            subject: request.subject.clone(),
            resource: target.clone(),
            decision: decision.clone(),
        };
        evaluated.write(AclEvaluated {
            correlation_id: request.correlation_id,
            subject: request.subject.clone(),
            target,
            decision,
        });
        audit.write(audit_event.clone());
        commands.trigger(audit_event);
    }
}

fn shell_open(
    mut requests: MessageReader<CheckShellOpenAccess>,
    grants: Query<&CapabilityGrant>,
    mut evaluated: MessageWriter<AclEvaluated>,
    mut audit: MessageWriter<AclAuditEvent>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let matcher = SubjectMatcher {
            window: &request.subject.window,
            origin: &request.subject.origin,
        };
        let scheme = PatternMatcher(&request.scheme);
        let decision = matcher.evaluate_grants(grants.iter(), |g| {
            scheme.vote_scheme(&g.shell.allow_open_schemes)
        });
        let target = format!("shell.open:{}", request.scheme);
        let audit_event = AclAuditEvent {
            subject: request.subject.clone(),
            resource: target.clone(),
            decision: decision.clone(),
        };
        evaluated.write(AclEvaluated {
            correlation_id: request.correlation_id,
            subject: request.subject.clone(),
            target,
            decision,
        });
        audit.write(audit_event.clone());
        commands.trigger(audit_event);
    }
}

fn shell_reveal(
    mut requests: MessageReader<CheckShellRevealAccess>,
    grants: Query<&CapabilityGrant>,
    mut evaluated: MessageWriter<AclEvaluated>,
    mut audit: MessageWriter<AclAuditEvent>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let matcher = SubjectMatcher {
            window: &request.subject.window,
            origin: &request.subject.origin,
        };
        let decision = matcher.evaluate_grants(grants.iter(), |g| {
            if g.shell.allow_reveal {
                GrantVote::Allow
            } else {
                GrantVote::Ignore
            }
        });
        let target = "shell.reveal".to_string();
        let audit_event = AclAuditEvent {
            subject: request.subject.clone(),
            resource: target.clone(),
            decision: decision.clone(),
        };
        evaluated.write(AclEvaluated {
            correlation_id: request.correlation_id,
            subject: request.subject.clone(),
            target,
            decision,
        });
        audit.write(audit_event.clone());
        commands.trigger(audit_event);
    }
}

fn shell_trash(
    mut requests: MessageReader<CheckShellTrashAccess>,
    grants: Query<&CapabilityGrant>,
    mut evaluated: MessageWriter<AclEvaluated>,
    mut audit: MessageWriter<AclAuditEvent>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let matcher = SubjectMatcher {
            window: &request.subject.window,
            origin: &request.subject.origin,
        };
        let decision = matcher.evaluate_grants(grants.iter(), |g| {
            if g.shell.allow_trash {
                GrantVote::Allow
            } else {
                GrantVote::Ignore
            }
        });
        let target = "shell.trash".to_string();
        let audit_event = AclAuditEvent {
            subject: request.subject.clone(),
            resource: target.clone(),
            decision: decision.clone(),
        };
        evaluated.write(AclEvaluated {
            correlation_id: request.correlation_id,
            subject: request.subject.clone(),
            target,
            decision,
        });
        audit.write(audit_event.clone());
        commands.trigger(audit_event);
    }
}

fn network(
    mut requests: MessageReader<CheckNetworkAccess>,
    grants: Query<&CapabilityGrant>,
    mut evaluated: MessageWriter<AclEvaluated>,
    mut audit: MessageWriter<AclAuditEvent>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let matcher = SubjectMatcher {
            window: &request.subject.window,
            origin: &request.subject.origin,
        };
        let origin = OriginMatcher(&request.origin);
        let decision = matcher.evaluate_grants(grants.iter(), |g| {
            origin.vote_network(&g.network.allow_origins, &g.network.deny_origins)
        });
        let target = format!("network:{}", request.origin);
        let audit_event = AclAuditEvent {
            subject: request.subject.clone(),
            resource: target.clone(),
            decision: decision.clone(),
        };
        evaluated.write(AclEvaluated {
            correlation_id: request.correlation_id,
            subject: request.subject.clone(),
            target,
            decision,
        });
        audit.write(audit_event.clone());
        commands.trigger(audit_event);
    }
}
