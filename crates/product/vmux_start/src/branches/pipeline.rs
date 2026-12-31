use std::collections::HashMap;
use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{CommandBarUiState, StartProjectBranches};
use vmux_api::space::ProjectBranch;
use vmux_ecs::{OperationRetained, OperationState, PageMetadata};

use super::BranchPhase;
use super::bridge::{
    ActiveBranchQuery, BranchQuery, BranchRead, BranchRef, BranchSubscriber, BranchTask,
    BranchTaskError, Discovered, DiscoveryOutput, LookupFailure, Observation, ReadRetired,
    RefsComplete, RefsOutput, Registration, RegistrationsComplete, RegistrationsOutput,
    RequestRefused, RequestRetired,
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

fn discover(
    outputs: Populated<
        (
            Entity,
            &BranchRead,
            Option<&DiscoveryOutput>,
            Option<&BranchTaskError<DiscoveryOutput>>,
            Has<ReadRetired>,
        ),
        Or<(
            With<DiscoveryOutput>,
            With<BranchTaskError<DiscoveryOutput>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, read, output, error, retired) in &outputs {
        commands
            .entity(entity)
            .remove::<(DiscoveryOutput, BranchTaskError<DiscoveryOutput>)>();
        if retired {
            continue;
        }
        if let Some(error) = error {
            commands
                .entity(entity)
                .insert((ReadRetired, LookupFailure(error.message.clone())));
        } else if let Some(output) = output {
            if read.source == *read.source.as_ref() && output.source == *output.source.as_ref() {
                commands.entity(entity).insert(Discovered {
                    checkout: output.checkout.clone(),
                    source: output.source.clone(),
                });
            } else {
                commands.entity(entity).insert((
                    ReadRetired,
                    LookupFailure("Git repository source changed".into()),
                ));
            }
        }
    }
}

fn materialize_refs(
    outputs: Populated<
        (
            Entity,
            Option<&RefsOutput>,
            Option<&BranchTaskError<RefsOutput>>,
            Has<ReadRetired>,
        ),
        Or<(With<RefsOutput>, With<BranchTaskError<RefsOutput>>)>,
    >,
    mut commands: Commands,
) {
    for (read, output, error, retired) in &outputs {
        commands
            .entity(read)
            .remove::<(RefsOutput, BranchTaskError<RefsOutput>)>();
        if retired {
            continue;
        }
        if let Some(error) = error {
            commands
                .entity(read)
                .insert((ReadRetired, LookupFailure(error.message.clone())));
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

fn materialize_registrations(
    outputs: Populated<
        (
            Entity,
            Option<&RegistrationsOutput>,
            Option<&BranchTaskError<RegistrationsOutput>>,
            Has<ReadRetired>,
        ),
        Or<(
            With<RegistrationsOutput>,
            With<BranchTaskError<RegistrationsOutput>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (read, output, error, retired) in &outputs {
        commands
            .entity(read)
            .remove::<(RegistrationsOutput, BranchTaskError<RegistrationsOutput>)>();
        if retired {
            continue;
        }
        if let Some(error) = error {
            commands
                .entity(read)
                .insert((ReadRetired, LookupFailure(error.message.clone())));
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

fn publish(
    reads: Query<
        (
            Entity,
            &BranchRead,
            Option<&Discovered>,
            Option<&LookupFailure>,
            Has<ReadRetired>,
        ),
        (
            With<BranchRead>,
            Without<BranchTask<DiscoveryOutput>>,
            Without<BranchTask<RefsOutput>>,
            Without<BranchTask<RegistrationsOutput>>,
            Or<(
                With<ReadRetired>,
                (With<RefsComplete>, With<RegistrationsComplete>),
            )>,
        ),
    >,
    requests: Query<
        (Entity, &BranchQuery, &BranchSubscriber, Has<RequestRefused>),
        Without<RequestRetired>,
    >,
    current: Query<(&ActiveBranchQuery, Option<&PageMetadata>)>,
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
            let current = current.get(request.owner).is_ok_and(|(a, p)| {
                request.request_id == a.request_id
                    && request.project == a.project
                    && a.page_url.as_deref() == p.map(|p| p.url.as_str())
            });
            let accepted = !refused
                && !retired
                && failure.is_none()
                && request.source == *Path::new(&request.project)
                && state.source == *state.source.as_ref()
                && discovered.is_some_and(|d| d.source == *d.source.as_ref());
            if current {
                let result = if accepted {
                    branches.clone()
                } else {
                    Vec::new()
                };
                if let Some(failure) = failure {
                    tracing::warn!(
                        "Start branch lookup failed for {}: {}",
                        request.project,
                        failure.0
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
                    BranchQuery,
                    BranchSubscriber,
                    RequestRefused,
                    OperationRetained,
                )>()
                .insert(outcome);
        }
    }
}
