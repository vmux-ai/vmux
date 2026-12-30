use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_http::Method;
use vmux_job::{BlockingRuntime, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake, Lane};

use crate::feature_flags::administration;
use vmux_flag::flag::LegacyBoolean;

use super::{Discard, Publish, Review, Rollback, Save, SnapshotOutcome, SubmittedOwner};

pub(super) struct WriteClientPlugin;

impl Plugin for WriteClientPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_save,
                submit_review,
                submit_publish,
                submit_discard,
                submit_rollback,
            )
                .in_set(JobSet::Submit),
        );
    }
}

fn submit_save(
    pending: Query<
        (
            Entity,
            &Save,
            &administration::Save,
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
    for (entity, job, request, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Save>();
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
                let body = if client.schema == 1 {
                    let mut changes = BTreeMap::new();
                    for (key, configuration) in &request.changes {
                        let Ok(value) = LegacyBoolean::try_from(configuration) else {
                            return SnapshotOutcome(Some(Err("features-typed-unavailable".into())));
                        };
                        changes.insert(key.clone(), value.0);
                    }
                    serde_json::to_vec(&administration::Save {
                        operation_id: String::new(),
                        draft_id: request.draft_id.clone(),
                        expected_revision: request.expected_revision,
                        base_revision: request.base_revision,
                        changes,
                    })
                } else {
                    serde_json::to_vec(&request)
                }
                .map_err(|error| error.to_string());
                let body = match body {
                    Ok(body) => body,
                    Err(error) => return SnapshotOutcome(Some(Err(error))),
                };
                let valid_id = !request.draft_id.is_empty()
                    && request.draft_id.len() <= 128
                    && !matches!(request.draft_id.as_str(), "." | "..")
                    && request.draft_id.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                    });
                let url = if !valid_id {
                    Err("invalid draft identifier".into())
                } else if client.schema == 1 {
                    client
                        .url
                        .join("/v1/flags/draft")
                        .map_err(|error| error.to_string())
                } else {
                    let mut url = client.url.clone();
                    let updated = if let Ok(mut segments) = url.path_segments_mut() {
                        segments.clear();
                        segments.push("v1");
                        segments.push("flag-environments");
                        segments.push(&client.environment);
                        segments.push("drafts");
                        segments.push(&request.draft_id);
                        true
                    } else {
                        false
                    };
                    if updated {
                        Ok(url)
                    } else {
                        Err("invalid administration endpoint url".into())
                    }
                };
                let method = if client.schema == 1 {
                    Method::POST
                } else {
                    Method::PUT
                };
                SnapshotOutcome::from((&client, method, url, Some(body)))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Save>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

fn submit_review(
    pending: Query<
        (
            Entity,
            &Review,
            &administration::Review,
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
    for (entity, job, request, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Review>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let client = job.0.clone();
        let mut request = request.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                if client.schema == 1 {
                    request.operation_id.clear();
                }
                let body = match serde_json::to_vec(&request) {
                    Ok(body) => body,
                    Err(error) => return SnapshotOutcome(Some(Err(error.to_string()))),
                };
                let path = if client.schema == 1 {
                    "/v1/flags/review".to_string()
                } else {
                    format!("/v1/flag-environments/{}/review", client.environment)
                };
                let url = client.url.join(&path).map_err(|error| error.to_string());
                SnapshotOutcome::from((&client, Method::POST, url, Some(body)))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Review>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

fn submit_publish(
    pending: Query<
        (
            Entity,
            &Publish,
            &administration::Publish,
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
    for (entity, job, request, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Publish>();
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
                let body = match serde_json::to_vec(&request) {
                    Ok(body) => body,
                    Err(error) => return SnapshotOutcome(Some(Err(error.to_string()))),
                };
                let path = if client.schema == 1 {
                    "/v1/flags/publish".to_string()
                } else {
                    format!("/v1/flag-environments/{}/publish", client.environment)
                };
                let url = client.url.join(&path).map_err(|error| error.to_string());
                SnapshotOutcome::from((&client, Method::POST, url, Some(body)))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Publish>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

fn submit_discard(
    pending: Query<
        (
            Entity,
            &Discard,
            &administration::Discard,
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
    for (entity, job, request, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Discard>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let client = job.0.clone();
        let mut request = request.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                if client.schema == 1 {
                    request.operation_id.clear();
                }
                let body = match serde_json::to_vec(&request) {
                    Ok(body) => body,
                    Err(error) => return SnapshotOutcome(Some(Err(error.to_string()))),
                };
                let valid_id = !request.draft_id.is_empty()
                    && request.draft_id.len() <= 128
                    && !matches!(request.draft_id.as_str(), "." | "..")
                    && request.draft_id.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                    });
                let url = if !valid_id {
                    Err("invalid draft identifier".into())
                } else if client.schema == 1 {
                    client
                        .url
                        .join("/v1/flags/discard")
                        .map_err(|error| error.to_string())
                } else {
                    let mut url = client.url.clone();
                    let updated = if let Ok(mut segments) = url.path_segments_mut() {
                        segments.clear();
                        segments.push("v1");
                        segments.push("flag-environments");
                        segments.push(&client.environment);
                        segments.push("drafts");
                        segments.push(&request.draft_id);
                        true
                    } else {
                        false
                    };
                    if updated {
                        Ok(url)
                    } else {
                        Err("invalid administration endpoint url".into())
                    }
                };
                let method = if client.schema == 1 {
                    Method::POST
                } else {
                    Method::DELETE
                };
                SnapshotOutcome::from((&client, method, url, Some(body)))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Discard>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

fn submit_rollback(
    pending: Query<
        (
            Entity,
            &Rollback,
            &administration::Rollback,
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
    for (entity, job, request, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Rollback>();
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
                let body = match serde_json::to_vec(&request) {
                    Ok(body) => body,
                    Err(error) => return SnapshotOutcome(Some(Err(error.to_string()))),
                };
                let path = if client.schema == 1 {
                    "/v1/flags/rollback".to_string()
                } else {
                    format!("/v1/flag-environments/{}/rollback", client.environment)
                };
                let url = client.url.join(&path).map_err(|error| error.to_string());
                SnapshotOutcome::from((&client, Method::POST, url, Some(body)))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Rollback>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}
