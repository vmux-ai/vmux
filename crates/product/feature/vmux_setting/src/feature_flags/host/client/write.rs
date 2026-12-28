use std::collections::BTreeMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_http::Method;
use vmux_job::{BlockingRuntime, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake, Lane};

use crate::feature_flags::administration::{self, Snapshot};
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
                let result = (|| {
                    let body = if client.schema == 1 {
                        let mut changes = BTreeMap::new();
                        for (key, configuration) in &request.changes {
                            changes.insert(
                                key.clone(),
                                LegacyBoolean::try_from(configuration)
                                    .map_err(|_| "features-typed-unavailable")?
                                    .0,
                            );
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
                    .map_err(|error| error.to_string())?;
                    let url = client.draft_url("/v1/flags/draft", &request.draft_id)?;
                    let method = if client.schema == 1 {
                        Method::POST
                    } else {
                        Method::PUT
                    };
                    let bytes = client.request_url(method, url, Some(body))?;
                    Snapshot::try_from((bytes.as_slice(), client.environment.as_str()))
                })();
                SnapshotOutcome(Some(result))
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
                let result = (|| {
                    if client.schema == 1 {
                        request.operation_id.clear();
                    }
                    let body = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
                    let path = client.path("/v1/flags/review", "/review");
                    let bytes = client.request(Method::POST, &path, Some(body))?;
                    Snapshot::try_from((bytes.as_slice(), client.environment.as_str()))
                })();
                SnapshotOutcome(Some(result))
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
                let result = (|| {
                    let body = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
                    let path = client.path("/v1/flags/publish", "/publish");
                    let bytes = client.request(Method::POST, &path, Some(body))?;
                    Snapshot::try_from((bytes.as_slice(), client.environment.as_str()))
                })();
                SnapshotOutcome(Some(result))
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
                let result = (|| {
                    if client.schema == 1 {
                        request.operation_id.clear();
                    }
                    let url = client.draft_url("/v1/flags/discard", &request.draft_id)?;
                    let body = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
                    let method = if client.schema == 1 {
                        Method::POST
                    } else {
                        Method::DELETE
                    };
                    let bytes = client.request_url(method, url, Some(body))?;
                    Snapshot::try_from((bytes.as_slice(), client.environment.as_str()))
                })();
                SnapshotOutcome(Some(result))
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
                let result = (|| {
                    let body = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
                    let path = client.path("/v1/flags/rollback", "/rollback");
                    let bytes = client.request(Method::POST, &path, Some(body))?;
                    Snapshot::try_from((bytes.as_slice(), client.environment.as_str()))
                })();
                SnapshotOutcome(Some(result))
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
