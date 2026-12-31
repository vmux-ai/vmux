use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_flag::snapshot::Document;
use vmux_http::Method;
use vmux_http::client::{
    BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse, RedirectPolicy,
};
use vmux_job::{JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskRunning, WorkerTaskSpawned};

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
            Without<WorkerTaskRunning<InspectOutcome>>,
            Without<InspectOutcome>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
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
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let result = (|| {
                    let path = format!("/v1/flags/snapshot?environment={}", client.environment);
                    let url = client.url.join(&path).map_err(|error| error.to_string())?;
                    let http = Client::try_from(ClientConfig {
                        redirect: RedirectPolicy::None,
                        connect_timeout: Duration::from_secs(3),
                        timeout: Duration::from_secs(8),
                        ..Default::default()
                    })
                    .map_err(|error| error.to_string())?;
                    let mut request = ClientRequest::from((Method::GET, url));
                    if let Some(credential) = &client.bearer {
                        request = ClientRequest::try_from((request, credential.as_str()))
                            .map_err(|error| error.to_string())?;
                    }
                    let response = ClientResponse::try_from((&http, request))
                        .map_err(|error| error.to_string())?;
                    let status = response.status;
                    let bytes = Vec::<u8>::try_from(BoundedResponse(
                        response,
                        2 * 1024 * 1024,
                        "Feature response",
                    ))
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
            Without<WorkerTaskRunning<SnapshotOutcome>>,
            Without<SnapshotOutcome>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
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
        if WorkerTaskSpawned::from((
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
            Without<WorkerTaskRunning<AuditOutcome>>,
            Without<AuditOutcome>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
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
        if WorkerTaskSpawned::from((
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
                    let http = Client::try_from(ClientConfig {
                        redirect: RedirectPolicy::None,
                        connect_timeout: Duration::from_secs(3),
                        timeout: Duration::from_secs(8),
                        ..Default::default()
                    })
                    .map_err(|error| error.to_string())?;
                    let mut req = ClientRequest::from((Method::GET, url));
                    if let Some(credential) = &client.bearer {
                        req = ClientRequest::try_from((req, credential.as_str()))
                            .map_err(|error| error.to_string())?;
                    }
                    let response = ClientResponse::try_from((&http, req))
                        .map_err(|error| error.to_string())?;
                    let status = response.status;
                    let bytes = Vec::<u8>::try_from(BoundedResponse(
                        response,
                        2 * 1024 * 1024,
                        "Feature response",
                    ))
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
