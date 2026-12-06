use std::collections::HashMap;
use std::path::Path;

use bevy::prelude::*;
use vmux_api::command_bar::{CommandBarUiState, StartProjectBranches};
use vmux_api::space::ProjectBranch;
use vmux_ecs::{IoTask, OperationRetained, OperationState, PageMetadata, TaskError};

use super::BranchPhase;
use super::bridge::{
    BranchRead, BranchRef, BranchRequest, BranchSubscriber, CancelWork, CurrentRequest, Discovered,
    DiscoveryOutput, LookupFailure, Observation, ReadRetired, RefsComplete, RefsOutput,
    Registration, RegistrationsComplete, RegistrationsOutput, RequestRefused, RequestRetired,
};

pub(super) struct BranchPipelinePlugin;

impl Plugin for BranchPipelinePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (discover, materialize_refs, materialize_registrations)
                .chain()
                .in_set(BranchPhase::Materialize),
        )
        .add_systems(Update, publish.in_set(BranchPhase::Publish));
    }
}

type DiscoveryResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BranchRead,
        Option<&'static DiscoveryOutput>,
        Option<&'static TaskError<DiscoveryOutput>>,
        Has<ReadRetired>,
        Option<&'static CancelWork>,
    ),
    Or<(With<DiscoveryOutput>, With<TaskError<DiscoveryOutput>>)>,
>;

fn discover(outputs: DiscoveryResults, mut commands: Commands) {
    for (entity, read, output, error, retired, work) in &outputs {
        commands
            .entity(entity)
            .remove::<(DiscoveryOutput, TaskError<DiscoveryOutput>)>();
        if retired {
            continue;
        }
        if let Some(error) = error {
            if let Some(work) = work {
                super::bridge::cancel_work(work);
            }
            commands
                .entity(entity)
                .insert((ReadRetired, LookupFailure(error.to_string())));
        } else if let Some(output) = output {
            if read.source.matches(read.source.path())
                && output.source.matches(output.source.path())
            {
                commands.entity(entity).insert(Discovered {
                    checkout: output.checkout.clone(),
                    source: output.source.clone(),
                });
            } else {
                if let Some(work) = work {
                    super::bridge::cancel_work(work);
                }
                commands.entity(entity).insert((
                    ReadRetired,
                    LookupFailure("Git repository source changed".into()),
                ));
            }
        }
    }
}

type RefsResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static RefsOutput>,
        Option<&'static TaskError<RefsOutput>>,
        Has<ReadRetired>,
        Option<&'static CancelWork>,
    ),
    Or<(With<RefsOutput>, With<TaskError<RefsOutput>>)>,
>;

fn materialize_refs(outputs: RefsResults, mut commands: Commands) {
    for (read, output, error, retired, work) in &outputs {
        commands
            .entity(read)
            .remove::<(RefsOutput, TaskError<RefsOutput>)>();
        if retired {
            continue;
        }
        if let Some(error) = error {
            if let Some(work) = work {
                super::bridge::cancel_work(work);
            }
            commands
                .entity(read)
                .insert((ReadRetired, LookupFailure(error.to_string())));
        } else if let Some(output) = output {
            for (index, branch) in output.0.iter().enumerate() {
                commands.spawn((
                    Name::new(branch.clone()),
                    vmux_ecs::Order(index as u32),
                    Observation(read),
                    BranchRef,
                ));
            }
            commands.entity(read).insert(RefsComplete);
        }
    }
}

type RegistrationsResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static RegistrationsOutput>,
        Option<&'static TaskError<RegistrationsOutput>>,
        Has<ReadRetired>,
        Option<&'static CancelWork>,
    ),
    Or<(
        With<RegistrationsOutput>,
        With<TaskError<RegistrationsOutput>>,
    )>,
>;

fn materialize_registrations(outputs: RegistrationsResults, mut commands: Commands) {
    for (read, output, error, retired, work) in &outputs {
        commands
            .entity(read)
            .remove::<(RegistrationsOutput, TaskError<RegistrationsOutput>)>();
        if retired {
            continue;
        }
        if let Some(error) = error {
            if let Some(work) = work {
                super::bridge::cancel_work(work);
            }
            commands
                .entity(read)
                .insert((ReadRetired, LookupFailure(error.to_string())));
        } else if let Some(output) = output {
            for (index, registration) in output.0.iter().enumerate() {
                commands.spawn((
                    Name::new("start.branch.registration"),
                    vmux_ecs::Order(index as u32),
                    Observation(read),
                    Registration {
                        path: registration.path.clone(),
                        branch: registration.branch.clone(),
                        prunable: registration.prunable,
                        directory: registration.path.is_dir(),
                    },
                ));
            }
            commands.entity(read).insert(RegistrationsComplete);
        }
    }
}

type FinishedReads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BranchRead,
        Option<&'static Discovered>,
        Option<&'static LookupFailure>,
        Has<ReadRetired>,
    ),
    (
        With<BranchRead>,
        Without<IoTask<DiscoveryOutput>>,
        Without<IoTask<RefsOutput>>,
        Without<IoTask<RegistrationsOutput>>,
        Or<(
            With<ReadRetired>,
            (With<RefsComplete>, With<RegistrationsComplete>),
        )>,
    ),
>;

fn publish(
    reads: FinishedReads,
    requests: Query<
        (
            Entity,
            &BranchRequest,
            &BranchSubscriber,
            Has<RequestRefused>,
        ),
        Without<RequestRetired>,
    >,
    current: Query<(&CurrentRequest, Option<&PageMetadata>)>,
    refs: Query<(&Observation, &Name, &vmux_ecs::Order), With<BranchRef>>,
    registrations: Query<(&Observation, &Registration, &vmux_ecs::Order)>,
    mut commands: Commands,
) {
    for (read, state, discovered, failure, retired) in &reads {
        let mut ordered = Vec::new();
        for (owner, name, order) in &refs {
            if owner.0 == read {
                ordered.push((order.0, name.as_str()));
            }
        }
        ordered.sort_by_key(|(order, _)| *order);
        let mut holders = HashMap::new();
        for (owner, registration, order) in &registrations {
            if owner.0 != read || registration.prunable || !registration.directory {
                continue;
            }
            let Some(branch) = registration.branch.as_deref() else {
                continue;
            };
            if holders
                .get(branch)
                .is_none_or(|(_, earlier)| order.0 < *earlier)
            {
                holders.insert(branch, (registration, order.0));
            }
        }
        let mut branches = Vec::new();
        if failure.is_none() && !retired {
            for (_, branch) in ordered {
                let checkout = holders
                    .get(branch)
                    .map(|(registration, _)| &registration.path);
                branches.push(ProjectBranch {
                    branch: branch.to_owned(),
                    checkout: checkout
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    label: checkout
                        .and_then(|path| path.file_name())
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    insertions: 0,
                    deletions: 0,
                });
            }
        }
        for (entity, request, subscriber, refused) in &requests {
            if subscriber.0 != read {
                continue;
            }
            let current = current.get(request.owner).is_ok_and(|(current, page)| {
                super::bridge::request_is_current(request, current, page)
            });
            let accepted = !refused
                && !retired
                && failure.is_none()
                && request.source.matches(Path::new(&request.project))
                && state.source.matches(state.source.path())
                && discovered
                    .is_some_and(|discovered| discovered.source.matches(discovered.source.path()));
            if current {
                let result = if accepted {
                    branches.clone()
                } else {
                    Vec::new()
                };
                if let Some(failure) = failure {
                    warn!(
                        "Start branch lookup failed for {}: {}",
                        request.project, failure.0
                    );
                }
                commands.trigger(vmux_ecs::UiStateWrite::<CommandBarUiState>::from_event(
                    request.owner,
                    &StartProjectBranches {
                        project: request.project.clone(),
                        request_id: request.request_id,
                        branches: result,
                    },
                ));
            }
            let outcome = if !current {
                OperationState::Canceled
            } else if accepted {
                OperationState::Succeeded
            } else {
                OperationState::Failed
            };
            commands
                .entity(entity)
                .remove::<(
                    BranchRequest,
                    BranchSubscriber,
                    RequestRefused,
                    OperationRetained,
                )>()
                .insert(outcome);
        }
    }
}
