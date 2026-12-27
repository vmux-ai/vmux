use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use super::AclSet;
use super::matcher::{
    FsVote, GrantVote, IpcVote, NetworkVote, NormalizedPath, SchemeVote, SubjectMatchesGrant,
};
use super::policy::{
    AclAuditEvent, AclDecision, AclEvaluated, CapabilityGrant, CapabilityId, CheckFsReadAccess,
    CheckFsWriteAccess, CheckIpcAccess, CheckNetworkAccess, CheckShellOpenAccess,
    CheckShellRevealAccess, CheckShellTrashAccess, DenialReason,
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
        let mut allowed: Option<&CapabilityId> = None;
        let mut denied = false;
        for grant in &grants {
            if !SubjectMatchesGrant::from((&request.subject, grant)).0 {
                continue;
            }
            match GrantVote::from(IpcVote {
                event_id: &request.event_id,
                allow: &grant.ipc.allow_events,
                deny: &grant.ipc.deny_events,
            }) {
                GrantVote::Deny => {
                    denied = true;
                    break;
                }
                GrantVote::Allow if allowed.is_none_or(|cur| &grant.id < cur) => {
                    allowed = Some(&grant.id);
                }
                GrantVote::Allow | GrantVote::Ignore => {}
            }
        }
        let decision = if denied {
            AclDecision::Denied {
                reason: DenialReason::ExplicitlyDenied,
            }
        } else if let Some(id) = allowed {
            AclDecision::Allowed {
                matched_grant: id.clone(),
            }
        } else {
            AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant,
            }
        };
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
        let decision = match NormalizedPath::try_from(request.path.as_path()) {
            Ok(normalized) => {
                let mut allowed: Option<&CapabilityId> = None;
                let mut denied = false;
                for grant in &grants {
                    if !SubjectMatchesGrant::from((&request.subject, grant)).0 {
                        continue;
                    }
                    match GrantVote::from(FsVote {
                        path: &normalized.0,
                        allow: &grant.fs.allow_roots,
                        deny: &grant.fs.deny_roots,
                        permitted: grant.fs.read,
                    }) {
                        GrantVote::Deny => {
                            denied = true;
                            break;
                        }
                        GrantVote::Allow if allowed.is_none_or(|cur| &grant.id < cur) => {
                            allowed = Some(&grant.id);
                        }
                        GrantVote::Allow | GrantVote::Ignore => {}
                    }
                }
                if denied {
                    AclDecision::Denied {
                        reason: DenialReason::ExplicitlyDenied,
                    }
                } else if let Some(id) = allowed {
                    AclDecision::Allowed {
                        matched_grant: id.clone(),
                    }
                } else {
                    AclDecision::Denied {
                        reason: DenialReason::NoMatchingGrant,
                    }
                }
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
        let decision = match NormalizedPath::try_from(request.path.as_path()) {
            Ok(normalized) => {
                let mut allowed: Option<&CapabilityId> = None;
                let mut denied = false;
                for grant in &grants {
                    if !SubjectMatchesGrant::from((&request.subject, grant)).0 {
                        continue;
                    }
                    match GrantVote::from(FsVote {
                        path: &normalized.0,
                        allow: &grant.fs.allow_roots,
                        deny: &grant.fs.deny_roots,
                        permitted: grant.fs.write,
                    }) {
                        GrantVote::Deny => {
                            denied = true;
                            break;
                        }
                        GrantVote::Allow if allowed.is_none_or(|cur| &grant.id < cur) => {
                            allowed = Some(&grant.id);
                        }
                        GrantVote::Allow | GrantVote::Ignore => {}
                    }
                }
                if denied {
                    AclDecision::Denied {
                        reason: DenialReason::ExplicitlyDenied,
                    }
                } else if let Some(id) = allowed {
                    AclDecision::Allowed {
                        matched_grant: id.clone(),
                    }
                } else {
                    AclDecision::Denied {
                        reason: DenialReason::NoMatchingGrant,
                    }
                }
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
        let mut allowed: Option<&CapabilityId> = None;
        let mut denied = false;
        for grant in &grants {
            if !SubjectMatchesGrant::from((&request.subject, grant)).0 {
                continue;
            }
            match GrantVote::from(SchemeVote {
                scheme: &request.scheme,
                allow: &grant.shell.allow_open_schemes,
            }) {
                GrantVote::Deny => {
                    denied = true;
                    break;
                }
                GrantVote::Allow if allowed.is_none_or(|cur| &grant.id < cur) => {
                    allowed = Some(&grant.id);
                }
                GrantVote::Allow | GrantVote::Ignore => {}
            }
        }
        let decision = if denied {
            AclDecision::Denied {
                reason: DenialReason::ExplicitlyDenied,
            }
        } else if let Some(id) = allowed {
            AclDecision::Allowed {
                matched_grant: id.clone(),
            }
        } else {
            AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant,
            }
        };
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
        let mut allowed: Option<&CapabilityId> = None;
        for grant in &grants {
            if !SubjectMatchesGrant::from((&request.subject, grant)).0 {
                continue;
            }
            if grant.shell.allow_reveal && allowed.is_none_or(|cur| &grant.id < cur) {
                allowed = Some(&grant.id);
            }
        }
        let decision = match allowed {
            Some(id) => AclDecision::Allowed {
                matched_grant: id.clone(),
            },
            None => AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant,
            },
        };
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
        let mut allowed: Option<&CapabilityId> = None;
        for grant in &grants {
            if !SubjectMatchesGrant::from((&request.subject, grant)).0 {
                continue;
            }
            if grant.shell.allow_trash && allowed.is_none_or(|cur| &grant.id < cur) {
                allowed = Some(&grant.id);
            }
        }
        let decision = match allowed {
            Some(id) => AclDecision::Allowed {
                matched_grant: id.clone(),
            },
            None => AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant,
            },
        };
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
        let mut allowed: Option<&CapabilityId> = None;
        let mut denied = false;
        for grant in &grants {
            if !SubjectMatchesGrant::from((&request.subject, grant)).0 {
                continue;
            }
            match GrantVote::from(NetworkVote {
                origin: &request.origin,
                allow: &grant.network.allow_origins,
                deny: &grant.network.deny_origins,
            }) {
                GrantVote::Deny => {
                    denied = true;
                    break;
                }
                GrantVote::Allow if allowed.is_none_or(|cur| &grant.id < cur) => {
                    allowed = Some(&grant.id);
                }
                GrantVote::Allow | GrantVote::Ignore => {}
            }
        }
        let decision = if denied {
            AclDecision::Denied {
                reason: DenialReason::ExplicitlyDenied,
            }
        } else if let Some(id) = allowed {
            AclDecision::Allowed {
                matched_grant: id.clone(),
            }
        } else {
            AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant,
            }
        };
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
