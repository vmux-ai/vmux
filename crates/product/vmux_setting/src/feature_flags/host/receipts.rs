use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Revision;
use vmux_flag::Now;
use vmux_flag::http::{Credential, CredentialSource};
use vmux_flag::snapshot::ValidDocument;
use vmux_job::BlockingTaskFailed;

use super::client::{self, Endpoint, EndpointSummary};
use super::{AuditReceived, Context, HostPhase, Pending, Received};
use crate::feature_flags::administration::{
    Capabilities, Discard, ListAudit, Publish, Review, Rollback, Save, Snapshot,
};

pub(super) struct ReceiptsPlugin;

impl Plugin for ReceiptsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (inspect, receive, receive_audit)
                .chain()
                .in_set(HostPhase::Receive),
        );
    }
}

fn receive(
    mut results: Query<
        (
            Entity,
            &ChildOf,
            &Pending,
            &client::SubmittedOwner,
            Option<&mut client::SnapshotOutcome>,
            Option<&BlockingTaskFailed<client::SnapshotOutcome>>,
        ),
        Or<(
            With<client::SnapshotOutcome>,
            With<BlockingTaskFailed<client::SnapshotOutcome>>,
        )>,
    >,
    mut contexts: Query<&mut Context>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    requests: Query<(
        Option<&Save>,
        Option<&Review>,
        Option<&Publish>,
        Option<&Discard>,
        Option<&Rollback>,
    )>,
    mut received: MessageWriter<Received>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (operation, owner, pending, submitted, outcome, failed) in &mut results {
        let page = owner.parent();
        let Some(mut context) = contexts.get_mut(page).ok().filter(|context| {
            submitted.0 == Some(page)
                && context.pending == Some(operation)
                && context.generation == pending.generation
                && context.endpoint == Some(pending.endpoint)
        }) else {
            commands.entity(operation).despawn();
            continue;
        };
        context.pending = None;
        if !endpoints
            .get(pending.endpoint)
            .is_ok_and(|(endpoint, source)| {
                let credential = source.and_then(|source| credentials.get(source.0).ok());
                EndpointSummary::try_from((endpoint, source, credential, now))
                    .is_ok_and(|summary| summary.fingerprint == pending.configuration)
            })
        {
            context.capabilities = Capabilities::default();
            context.error = "features-invalid-snapshot".into();
            context.loaded = true;
            commands.entity(operation).despawn();
            continue;
        }
        let outcome = outcome.and_then(|mut o| o.0.take()).unwrap_or_else(|| {
            Err(failed.map_or_else(|| "receipt consumed".into(), |f| f.error.to_string()))
        });
        match outcome {
            Ok(snapshot)
                if pending.read_only
                    || requests.get(operation).is_ok_and(|kinds| match kinds {
                        (Some(r), ..) => {
                            snapshot.revision == r.base_revision
                                && snapshot.draft.as_ref().is_some_and(|d| {
                                    d.id == r.draft_id
                                        && d.base_revision == r.base_revision
                                        && d.revision == r.expected_revision.saturating_add(1)
                                        && r.changes.iter().all(|(k, v)| d.flags.get(k) == Some(v))
                                })
                        }
                        (_, Some(r), ..) => {
                            snapshot.revision == r.base_revision
                                && snapshot.draft.as_ref().is_some_and(|d| {
                                    d.id == r.draft_id
                                        && d.base_revision == r.base_revision
                                        && d.revision == r.expected_revision
                                        && d.reviewed_revision == Some(r.expected_revision)
                                })
                        }
                        (_, _, Some(r), ..) => snapshot.history.iter().any(|p| {
                            p.operation_id == r.operation_id
                                && p.draft_id == r.draft_id
                                && p.draft_revision == r.expected_revision
                                && p.revision == r.base_revision.saturating_add(1)
                        }),
                        (_, _, _, Some(_), _) => snapshot.draft.is_none(),
                        (_, _, _, _, Some(r)) => {
                            snapshot.revision == r.base_revision.saturating_add(1)
                                && snapshot.history.iter().any(|e| {
                                    e.operation_id == r.operation_id
                                        && e.revision == snapshot.revision
                                })
                        }
                        _ => false,
                    }) =>
            {
                received.write(Received {
                    page,
                    endpoint: pending.endpoint,
                    generation: pending.generation,
                    configuration: pending.configuration,
                    preserve: pending.preserve,
                    snapshot,
                });
            }
            Ok(_) => {
                context.error = "features-invalid-snapshot".into();
                context.loaded = true;
            }
            Err(error) => {
                context.error = error;
                context.loaded = true;
            }
        }
        commands.entity(operation).despawn();
    }
}

fn receive_audit(
    mut results: Query<
        (
            Entity,
            &ChildOf,
            &Pending,
            &client::SubmittedOwner,
            Option<&mut client::AuditOutcome>,
            Option<&BlockingTaskFailed<client::AuditOutcome>>,
        ),
        Or<(
            With<client::AuditOutcome>,
            With<BlockingTaskFailed<client::AuditOutcome>>,
        )>,
    >,
    mut contexts: Query<&mut Context>,
    requests: Query<&ListAudit>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    mut received: MessageWriter<AuditReceived>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (operation, owner, pending, submitted, outcome, failed) in &mut results {
        let page = owner.parent();
        let Ok(mut context) = contexts.get_mut(page) else {
            commands.entity(operation).despawn();
            continue;
        };
        if submitted.0 != Some(owner.parent())
            || context.pending != Some(operation)
            || context.generation != pending.generation
            || context.endpoint != Some(pending.endpoint)
        {
            commands.entity(operation).despawn();
            continue;
        }
        context.pending = None;
        let before = requests
            .get(operation)
            .ok()
            .and_then(|request| request.before);
        if before != context.audit_before
            || !context.capabilities.audit
            || !endpoints
                .get(pending.endpoint)
                .is_ok_and(|(endpoint, source)| {
                    let credential = source.and_then(|source| credentials.get(source.0).ok());
                    EndpointSummary::try_from((endpoint, source, credential, now))
                        .is_ok_and(|summary| summary.fingerprint == pending.configuration)
                })
        {
            context.error = "features-invalid-snapshot".into();
            commands.entity(operation).despawn();
            continue;
        }
        let outcome = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("audit receipt consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => Err("audit receipt consumed".into()),
        };
        match outcome {
            Ok(snapshot) => {
                if let Some(before) = before {
                    received.write(AuditReceived {
                        page,
                        endpoint: pending.endpoint,
                        generation: pending.generation,
                        configuration: pending.configuration,
                        before,
                        snapshot,
                    });
                }
            }
            Err(error) => {
                context.error = error;
            }
        }
        commands.entity(operation).despawn();
    }
}

fn inspect(
    mut results: Query<
        (
            Entity,
            &ChildOf,
            &Pending,
            &client::SubmittedOwner,
            Option<&mut client::InspectOutcome>,
            Option<&BlockingTaskFailed<client::InspectOutcome>>,
        ),
        Or<(
            With<client::InspectOutcome>,
            With<BlockingTaskFailed<client::InspectOutcome>>,
        )>,
    >,
    mut contexts: Query<&mut Context>,
    endpoints: Query<(&Endpoint, Option<&CredentialSource>)>,
    credentials: Query<(&Credential, &Revision)>,
    now: Query<&Now>,
    mut received: MessageWriter<Received>,
    mut commands: Commands,
) {
    let clock_now = now.single().map_or(0, |now| now.0);
    for (operation, owner, pending, submitted, outcome, failed) in &mut results {
        let page = owner.parent();
        let Ok(mut context) = contexts.get_mut(page) else {
            commands.entity(operation).despawn();
            continue;
        };
        if submitted.0 != Some(owner.parent())
            || context.pending != Some(operation)
            || context.generation != pending.generation
            || context.endpoint != Some(pending.endpoint)
        {
            commands.entity(operation).despawn();
            continue;
        }
        context.pending = None;
        if !endpoints
            .get(pending.endpoint)
            .is_ok_and(|(endpoint, source)| {
                let credential = source.and_then(|source| credentials.get(source.0).ok());
                EndpointSummary::try_from((endpoint, source, credential, clock_now))
                    .is_ok_and(|summary| summary.fingerprint == pending.configuration)
            })
        {
            context.capabilities = Capabilities::default();
            context.error = "features-invalid-snapshot".into();
            context.loaded = true;
            commands.entity(operation).despawn();
            continue;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let outcome = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("receipt consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => Err("receipt consumed".into()),
        };
        match outcome {
            Ok(document)
                if endpoints.get(pending.endpoint).is_ok_and(|(endpoint, _)| {
                    ValidDocument::try_from((&document, endpoint.environment.as_str(), now)).is_ok()
                }) =>
            {
                let flags = document.flags;
                received.write(Received {
                    page,
                    endpoint: pending.endpoint,
                    generation: pending.generation,
                    configuration: pending.configuration,
                    preserve: pending.preserve,
                    snapshot: Snapshot {
                        schema_version: document.schema_version,
                        environment: document.environment,
                        revision: document.revision,
                        capabilities: Capabilities::default(),
                        flags,
                        draft: None,
                        history: Vec::new(),
                    },
                });
            }
            Err(error) => {
                context.error = error;
                context.loaded = true;
            }
            _ => {
                context.error = "features-invalid-snapshot".into();
                context.loaded = true;
            }
        }
        commands.entity(operation).despawn();
    }
}
