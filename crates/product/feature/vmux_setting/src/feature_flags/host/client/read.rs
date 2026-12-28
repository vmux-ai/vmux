use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_flag::snapshot::Document;
use vmux_http::Method;
use vmux_job::{BlockingRuntime, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake, Lane};

use crate::feature_flags::administration::{self, Snapshot};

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
                    let bytes = client.request(Method::GET, &path, None)?;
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
                let result = (|| {
                    let path = client.path("/v1/flags/administration", "");
                    let bytes = client.request(Method::GET, &path, None)?;
                    Snapshot::try_from((bytes.as_slice(), client.environment.as_str()))
                })();
                SnapshotOutcome(Some(result))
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
                    let mut path = client.path("/v1/flags/audit", "/audit");
                    path.push_str(&format!("?limit={}", request.limit));
                    if let Some(before) = request.before {
                        path.push_str(&format!("&before={before}"));
                    }
                    let bytes = client.request(Method::GET, &path, None)?;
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
