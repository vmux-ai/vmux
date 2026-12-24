use std::path::Path;
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::StartBranchesRequest;
use vmux_ecs::{
    IoTask, OperationBundle, OperationRetained, OperationState, OperationTarget, PageMetadata,
    TaskError, UiEvent,
};
use vmux_git::worktree::CheckoutInfo;
use vmux_git::{GitRuntime, RepositorySource};

use super::BranchPhase;
use super::bridge::{
    BranchRead, BranchRequest, BranchSubscriber, CancelWork, CurrentRequest, CurrentRequestCheck,
    Discovered, DiscoveryOutput, GitBridge, LookupFailure, Observation, ReadRetired, RefsComplete,
    RefsOutput, RegistrationsComplete, RegistrationsOutput, RequestRefused, RequestRetired,
};

pub(super) struct BranchLifecyclePlugin;

impl Plugin for BranchLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(request)
            .add_observer(cancel_retired)
            .add_systems(Update, retire.in_set(BranchPhase::Retire))
            .add_systems(
                Update,
                (cleanup, read_refs, read_registrations, start)
                    .chain()
                    .in_set(BranchPhase::Dispatch),
            );
    }
}

fn request(
    trigger: On<UiEvent<StartBranchesRequest>>,
    pages: Query<(Option<&CurrentRequest>, Option<&PageMetadata>)>,
    mut commands: Commands,
) {
    let owner = trigger.event_target();
    let Ok((current, page)) = pages.get(owner) else {
        return;
    };
    let input = &trigger.event().payload;
    let project = input.project.clone();
    if project.trim().is_empty() || input.request_id == 0 {
        return;
    }
    if current.is_some_and(|current| input.request_id <= current.request_id) {
        return;
    }
    let source = RepositorySource::capture(Path::new(&project));
    commands.entity(owner).insert(CurrentRequest {
        request_id: input.request_id,
        project: project.clone(),
        page_url: page.map(|page| page.url.clone()),
    });
    commands.spawn((
        Name::new("start.branch.request"),
        vmux_ecs::Active,
        OperationBundle::try_new("start.branches").unwrap(),
        OperationTarget::new(owner),
        OperationRetained,
        BranchRequest {
            owner,
            request_id: input.request_id,
            project,
            source,
            accepted: Instant::now(),
        },
    ));
}

fn cancel_retired(trigger: On<Add<ReadRetired>>, work: Query<&CancelWork>) {
    let Ok(work) = work.get(trigger.event_target()) else {
        return;
    };
    for task in [&work.discovery, &work.refs, &work.registrations] {
        if let Some(task) = task
            && let Ok(mut task) = task.lock()
        {
            task.cancel();
        }
    }
}

fn retire(
    requests: Query<(Entity, &BranchRequest), Without<RequestRetired>>,
    current: Query<(&CurrentRequest, Option<&PageMetadata>)>,
    reads: Query<(Entity, &BranchRead, Option<&Discovered>), Without<ReadRetired>>,
    subscribers: Query<(&BranchSubscriber, Has<RequestRetired>, Has<RequestRefused>)>,
    mut commands: Commands,
) {
    let check = CurrentRequestCheck(&current);
    for (entity, request) in &requests {
        if !check.is_current(request) {
            commands
                .entity(entity)
                .insert((RequestRetired, OperationState::Canceled));
        } else if !request.source.matches(Path::new(&request.project)) {
            commands.entity(entity).insert(RequestRefused);
        }
    }
    for (entity, read, discovered) in &reads {
        if !read.source.matches(read.source.path())
            || discovered
                .is_some_and(|discovered| !discovered.source.matches(discovered.source.path()))
        {
            commands.entity(entity).insert((
                ReadRetired,
                LookupFailure("Git repository source changed".into()),
            ));
        } else if !subscribers
            .iter()
            .any(|(subscriber, retired, refused)| !retired && !refused && subscriber.0 == entity)
        {
            commands.entity(entity).insert(ReadRetired);
        }
    }
}

fn cleanup(
    requests: Query<(Entity, Option<&BranchSubscriber>), With<RequestRetired>>,
    reads: Query<
        (
            Entity,
            Has<IoTask<DiscoveryOutput>>,
            Has<IoTask<RefsOutput>>,
            Has<IoTask<RegistrationsOutput>>,
        ),
        With<BranchRead>,
    >,
    subscribers: Query<&BranchSubscriber>,
    observations: Query<(Entity, &Observation)>,
    mut commands: Commands,
) {
    for (entity, subscriber) in &requests {
        if subscriber.is_none_or(|subscriber| {
            reads.get(subscriber.0).is_err()
                || reads
                    .get(subscriber.0)
                    .is_ok_and(|(_, discovery, refs, registrations)| {
                        !discovery && !refs && !registrations
                    })
        }) {
            commands.entity(entity).remove::<(
                BranchRequest,
                BranchSubscriber,
                RequestRetired,
                OperationRetained,
            )>();
        }
    }
    for (read, discovery, refs, registrations) in &reads {
        if discovery
            || refs
            || registrations
            || subscribers.iter().any(|subscriber| subscriber.0 == read)
        {
            continue;
        }
        for (entity, owner) in &observations {
            if owner.0 == read {
                commands.entity(entity).despawn();
            }
        }
        commands.entity(read).despawn();
    }
}

fn read_refs(
    mut reads: Query<
        (Entity, &Discovered, &mut CancelWork),
        (
            Without<ReadRetired>,
            Without<RefsComplete>,
            Without<RefsOutput>,
            Without<TaskError<RefsOutput>>,
            Without<IoTask<RefsOutput>>,
        ),
    >,
    runtime: Res<GitRuntime>,
    mut commands: Commands,
) {
    for (entity, discovered, mut work) in &mut reads {
        let checkout = discovered.checkout.clone();
        let Some((task, handle)) = GitBridge::spawn(&runtime, move || {
            checkout
                .local_branches()
                .map(RefsOutput)
                .map_err(|error| error.0)
        }) else {
            continue;
        };
        work.refs = Some(handle);
        commands.entity(entity).insert(task);
    }
}

fn read_registrations(
    mut reads: Query<
        (Entity, &Discovered, &mut CancelWork),
        (
            Without<ReadRetired>,
            Without<RegistrationsComplete>,
            Without<RegistrationsOutput>,
            Without<TaskError<RegistrationsOutput>>,
            Without<IoTask<RegistrationsOutput>>,
        ),
    >,
    runtime: Res<GitRuntime>,
    mut commands: Commands,
) {
    for (entity, discovered, mut work) in &mut reads {
        let checkout = discovered.checkout.clone();
        let Some((task, handle)) = GitBridge::spawn(&runtime, move || {
            checkout
                .worktree_registrations()
                .map(RegistrationsOutput)
                .map_err(|error| error.0)
        }) else {
            continue;
        };
        work.registrations = Some(handle);
        commands.entity(entity).insert(task);
    }
}

fn start(
    requests: Query<(Entity, &BranchRequest), (Without<RequestRetired>, Without<BranchSubscriber>)>,
    reads: Query<(
        Entity,
        &BranchRead,
        Has<ReadRetired>,
        Has<RefsComplete>,
        Has<RegistrationsComplete>,
    )>,
    runtime: Res<GitRuntime>,
    mut commands: Commands,
) {
    let mut admitted = Vec::new();
    for (entity, request) in &requests {
        let mut selected = None;
        let mut waiting = false;
        for (read, state, retired, refs, registrations) in &reads {
            if state.source == request.source {
                if !retired && state.started >= request.accepted {
                    selected = Some(read);
                    break;
                }
                if !refs || !registrations {
                    waiting = true;
                }
            }
        }
        for (read, source, started) in &admitted {
            if *source == request.source && *started >= request.accepted {
                selected = Some(*read);
                break;
            }
        }
        if let Some(read) = selected {
            commands
                .entity(entity)
                .insert((BranchSubscriber(read), OperationState::Running));
            continue;
        }
        if waiting {
            continue;
        }
        if !request.source.matches(Path::new(&request.project)) {
            let read = commands
                .spawn((
                    Name::new("start.branch.refused"),
                    BranchRead {
                        source: request.source.clone(),
                        started: Instant::now(),
                    },
                    ReadRetired,
                    LookupFailure("Git repository source changed".into()),
                ))
                .id();
            commands.entity(entity).insert(BranchSubscriber(read));
            continue;
        }
        let source = request.source.clone();
        let path = source.path().to_path_buf();
        let started = Instant::now();
        let Some((task, handle)) = GitBridge::spawn(&runtime, move || {
            CheckoutInfo::try_from(path.as_path())
                .map(|checkout| {
                    let observed = RepositorySource::capture(&checkout.root);
                    DiscoveryOutput {
                        checkout,
                        source: observed,
                    }
                })
                .map_err(|error| error.0)
        }) else {
            continue;
        };
        let read = commands
            .spawn((
                Name::new("start.branch.read"),
                BranchRead {
                    source: source.clone(),
                    started,
                },
                CancelWork {
                    discovery: Some(handle),
                    refs: None,
                    registrations: None,
                },
                task,
            ))
            .id();
        admitted.push((read, source, started));
        commands
            .entity(entity)
            .insert((BranchSubscriber(read), OperationState::Running));
    }
}
