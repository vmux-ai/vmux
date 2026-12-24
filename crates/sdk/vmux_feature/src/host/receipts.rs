use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use super::client::{self, Endpoint, EndpointSummary};
use super::{AuditReceived, Completions, Context, HostPhase, Received, Requested};
use crate::administration::{Capabilities, Snapshot};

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
    mut results: Completions<'_, '_, client::SnapshotOutcome>,
    mut contexts: Query<&mut Context>,
    endpoints: Query<&Endpoint>,
    requested: Requested,
    mut received: MessageWriter<Received>,
    mut commands: Commands,
    access: crate::access::Access,
) {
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
        if !endpoints.get(pending.endpoint).is_ok_and(|endpoint| {
            EndpointSummary::from(endpoint).fingerprint == pending.configuration
                && access.current(pending.endpoint, endpoint)
        }) {
            context.capabilities = Capabilities::default();
            context.error = "features-invalid-snapshot".into();
            context.loaded = true;
            commands.entity(operation).despawn();
            continue;
        }
        let outcome = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("receipt consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => Err("receipt consumed".into()),
        };
        match outcome {
            Ok(snapshot) if pending.read_only || requested.matches(operation, &snapshot) => {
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
    mut results: Completions<'_, '_, client::AuditOutcome>,
    mut contexts: Query<&mut Context>,
    requests: Query<&crate::administration::ListAudit>,
    endpoints: Query<&Endpoint>,
    access: crate::access::Access,
    mut received: MessageWriter<AuditReceived>,
    mut commands: Commands,
) {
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
            || !endpoints.get(pending.endpoint).is_ok_and(|endpoint| {
                EndpointSummary::from(endpoint).fingerprint == pending.configuration
                    && access.current(pending.endpoint, endpoint)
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
    mut results: Completions<'_, '_, client::InspectOutcome>,
    mut contexts: Query<&mut Context>,
    endpoints: Query<&Endpoint>,
    mut received: MessageWriter<Received>,
    mut commands: Commands,
    access: crate::access::Access,
) {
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
        if !endpoints.get(pending.endpoint).is_ok_and(|endpoint| {
            EndpointSummary::from(endpoint).fingerprint == pending.configuration
                && access.current(pending.endpoint, endpoint)
        }) {
            context.capabilities = Capabilities::default();
            context.error = "features-invalid-snapshot".into();
            context.loaded = true;
            commands.entity(operation).despawn();
            continue;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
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
                if endpoints
                    .get(pending.endpoint)
                    .is_ok_and(|endpoint| document.is_valid(&endpoint.environment, now)) =>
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
