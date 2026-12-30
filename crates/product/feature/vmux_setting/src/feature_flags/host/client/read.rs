use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_flag::snapshot::Document;
use vmux_http::Method;
use vmux_http::client::{Client, ClientConfig, ClientRequest, RedirectPolicy};
use vmux_job::{BlockingRuntime, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake, Lane};

use crate::feature_flags::administration;

use super::{Audit, AuditOutcome, Inspect, InspectOutcome, Load, SnapshotOutcome, SubmittedOwner};

pub(super) struct ReadClientPlugin;

impl Plugin for ReadClientPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (submit_inspect, submit_load, submit_audit).in_set(JobSet::Submit),
        );
    }
}

fn submit_inspect(
    pending: Query<
        (
            Entity,
            &Inspect,
            Option<&ChildOf>,
            &OperationState,
            Option<&SubmittedOwner>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<InspectOutcome>>,
            Without<InspectOutcome>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Inspect>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let client = job.0.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let result = (|| {
                    let path = format!("/v1/flags/snapshot?environment={}", client.environment);
                    let url = client.url.join(&path).map_err(|error| error.to_string())?;
                    let http = Client::new(ClientConfig {
                        redirect: RedirectPolicy::None,
                        connect_timeout: Duration::from_secs(3),
                        timeout: Duration::from_secs(8),
                        ..Default::default()
                    })
                    .map_err(|error| error.to_string())?;
                    let mut request = ClientRequest::new(Method::GET, url);
                    if let Some(credential) = &client.bearer {
                        request = request
                            .bearer_auth(credential)
                            .map_err(|error| error.to_string())?;
                    }
                    let response = http.send(request).map_err(|error| error.to_string())?;
                    let status = response.status();
                    let bytes = response
                        .read_bounded(2 * 1024 * 1024, "Feature response")
                        .map_err(|error| error.to_string())?;
                    if !status.is_success() {
                        let detail = match serde_json::from_slice::<administration::Refusal>(&bytes)
                        {
                            Ok(refusal) => refusal.message,
                            Err(_) => String::from_utf8_lossy(&bytes).into_owned(),
                        };
                        return Err(format!(
                            "HTTP {status}: {}",
                            detail.chars().take(512).collect::<String>()
                        ));
                    }
                    Document::try_from(bytes.as_slice())
                })();
                InspectOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Inspect>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

fn submit_load(
    pending: Query<
        (
            Entity,
            &Load,
            Option<&ChildOf>,
            &OperationState,
            Option<&SubmittedOwner>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<SnapshotOutcome>>,
            Without<SnapshotOutcome>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Load>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let client = job.0.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let path = if client.schema == 1 {
                    "/v1/flags/administration".to_string()
                } else {
                    format!("/v1/flag-environments/{}", client.environment)
                };
                let url = client.url.join(&path).map_err(|error| error.to_string());
                SnapshotOutcome::from((&client, Method::GET, url, None))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Load>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

fn submit_audit(
    pending: Query<
        (
            Entity,
            &Audit,
            &administration::ListAudit,
            Option<&ChildOf>,
            &OperationState,
            Option<&SubmittedOwner>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<AuditOutcome>>,
            Without<AuditOutcome>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, request, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Audit>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let client = job.0.clone();
        let request = request.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let result = (|| {
                    let mut path = if client.schema == 1 {
                        "/v1/flags/audit".to_string()
                    } else {
                        format!("/v1/flag-environments/{}/audit", client.environment)
                    };
                    path.push_str(&format!("?limit={}", request.limit));
                    if let Some(before) = request.before {
                        path.push_str(&format!("&before={before}"));
                    }
                    let url = client.url.join(&path).map_err(|error| error.to_string())?;
                    let http = Client::new(ClientConfig {
                        redirect: RedirectPolicy::None,
                        connect_timeout: Duration::from_secs(3),
                        timeout: Duration::from_secs(8),
                        ..Default::default()
                    })
                    .map_err(|error| error.to_string())?;
                    let mut req = ClientRequest::new(Method::GET, url);
                    if let Some(credential) = &client.bearer {
                        req = req
                            .bearer_auth(credential)
                            .map_err(|error| error.to_string())?;
                    }
                    let response = http.send(req).map_err(|error| error.to_string())?;
                    let status = response.status();
                    let bytes = response
                        .read_bounded(2 * 1024 * 1024, "Feature response")
                        .map_err(|error| error.to_string())?;
                    if !status.is_success() {
                        let detail = match serde_json::from_slice::<administration::Refusal>(&bytes)
                        {
                            Ok(refusal) => refusal.message,
                            Err(_) => String::from_utf8_lossy(&bytes).into_owned(),
                        };
                        return Err(format!(
                            "HTTP {status}: {}",
                            detail.chars().take(512).collect::<String>()
                        ));
                    }
                    administration::AuditPage::try_from((
                        bytes.as_slice(),
                        client.environment.as_str(),
                        &request,
                    ))
                })();
                AuditOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Audit>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}
