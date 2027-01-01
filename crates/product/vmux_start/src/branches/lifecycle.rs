use std::path::Path;
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::StartBranchesRequest;
use vmux_ecs::{
    JobWake, OperationBundle, OperationRetained, OperationState, OperationTarget, PageMetadata,
    UiEvent,
};
use vmux_git::worktree::{CheckoutInfo, WorktreeRegistration};
use vmux_git::{GitTask, RepositorySource, Runtime};

use super::BranchPhase;
use super::bridge::{
    ActiveBranchQuery, BranchQuery, BranchRead, BranchSubscriber, BranchTask, BranchTaskError,
    Discovered, DiscoveryOutput, LookupFailure, Observation, ReadRetired, RefsComplete, RefsOutput,
    RegistrationsComplete, RegistrationsOutput, RequestRefused, RequestRetired,
};

pub(super) struct BranchLifecyclePlugin;

impl Plugin for BranchLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(request)
            .add_observer(cancel_retired)
            .add_systems(
                Update,
                (
                    poll_task::<DiscoveryOutput>,
                    poll_task::<RefsOutput>,
                    poll_task::<RegistrationsOutput>,
                )
                    .in_set(BranchPhase::Poll),
            )
            .add_systems(Update, retire.in_set(BranchPhase::Retire))
            .add_systems(
                Update,
                (cleanup, read_refs, read_registrations, start)
                    .chain()
                    .in_set(BranchPhase::Dispatch),
            );
    }
}

fn poll_task<T: Component>(
    mut tasks: Populated<(Entity, &mut BranchTask<T>, Has<ReadRetired>)>,
    mut commands: Commands,
) {
    for (entity, mut task, retired) in &mut tasks {
        let finished = bool::from(&task.0);
        if let Some(outcome) = task.0.next() {
            commands.entity(entity).remove::<BranchTask<T>>();
            if retired {
                continue;
            }
            match outcome {
                Ok(Ok(value)) => {
                    commands.entity(entity).insert(value);
                }
                Ok(Err(error)) => {
                    commands
                        .entity(entity)
                        .insert(BranchTaskError::<T>::from(error));
                }
                Err(_) => {
                    commands.entity(entity).insert(BranchTaskError::<T>::from(
                        "Start branch lookup worker failed".to_string(),
                    ));
                }
            }
        } else if finished {
            commands.entity(entity).remove::<BranchTask<T>>();
            if !retired {
                commands.entity(entity).insert(BranchTaskError::<T>::from(
                    "Start branch lookup worker failed".to_string(),
                ));
            }
        }
    }
}

fn request(
    trigger: On<UiEvent<StartBranchesRequest>>,
    pages: Query<(Option<&ActiveBranchQuery>, Option<&PageMetadata>)>,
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
    let source = RepositorySource::from(Path::new(&project));
    commands.entity(owner).insert(ActiveBranchQuery {
        request_id: input.request_id,
        project: project.clone(),
        page_url: page.map(|page| page.url.clone()),
    });
    commands.spawn((
        Name::new("start.branch.request"),
        vmux_ecs::Active,
        OperationBundle::named("start.branches"),
        OperationTarget::new(owner),
        OperationRetained,
        BranchQuery {
            owner,
            request_id: input.request_id,
            project,
            source,
            accepted: Instant::now(),
        },
    ));
}

fn cancel_retired(
    trigger: On<Add<ReadRetired>>,
    mut tasks: Query<(
        Option<&mut BranchTask<DiscoveryOutput>>,
        Option<&mut BranchTask<RefsOutput>>,
        Option<&mut BranchTask<RegistrationsOutput>>,
    )>,
) {
    let Ok((discovery, refs, registrations)) = tasks.get_mut(trigger.event_target()) else {
        return;
    };
    if let Some(mut task) = discovery {
        let () = (&mut task.0).into();
    }
    if let Some(mut task) = refs {
        let () = (&mut task.0).into();
    }
    if let Some(mut task) = registrations {
        let () = (&mut task.0).into();
    }
}

fn retire(
    requests: Query<(Entity, &BranchQuery), Without<RequestRetired>>,
    current: Query<(&ActiveBranchQuery, Option<&PageMetadata>)>,
    reads: Query<(Entity, &BranchRead, Option<&Discovered>), Without<ReadRetired>>,
    subscribers: Query<(&BranchSubscriber, Has<RequestRetired>, Has<RequestRefused>)>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let is_current = current.get(request.owner).is_ok_and(|(active, page)| {
            request.request_id == active.request_id
                && request.project == active.project
                && active.page_url.as_deref() == page.map(|page| page.url.as_str())
        });
        if !is_current {
            commands
                .entity(entity)
                .insert((RequestRetired, OperationState::Canceled));
        } else if request.source != *Path::new(&request.project) {
            commands.entity(entity).insert(RequestRefused);
        }
    }
    for (entity, read, discovered) in &reads {
        if read.source != *read.source.as_ref()
            || discovered.is_some_and(|discovered| discovered.source != *discovered.source.as_ref())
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
            Has<BranchTask<DiscoveryOutput>>,
            Has<BranchTask<RefsOutput>>,
            Has<BranchTask<RegistrationsOutput>>,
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
                BranchQuery,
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
    reads: Populated<
        (Entity, &Discovered),
        (
            Without<ReadRetired>,
            Without<RefsComplete>,
            Without<RefsOutput>,
            Without<BranchTaskError<RefsOutput>>,
            Without<BranchTask<RefsOutput>>,
        ),
    >,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, discovered) in &reads {
        let checkout = discovered.checkout.clone();
        let Ok(task) = GitTask::try_from((&runtime.background, waker.clone(), move || {
            Vec::<String>::try_from(&checkout)
                .map(RefsOutput)
                .map_err(|error| error.0)
        })) else {
            continue;
        };
        commands.entity(entity).insert(BranchTask(task));
    }
}

fn read_registrations(
    reads: Populated<
        (Entity, &Discovered),
        (
            Without<ReadRetired>,
            Without<RegistrationsComplete>,
            Without<RegistrationsOutput>,
            Without<BranchTaskError<RegistrationsOutput>>,
            Without<BranchTask<RegistrationsOutput>>,
        ),
    >,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, discovered) in &reads {
        let checkout = discovered.checkout.clone();
        let Ok(task) = GitTask::try_from((&runtime.background, waker.clone(), move || {
            Vec::<WorktreeRegistration>::try_from(&checkout)
                .map(RegistrationsOutput)
                .map_err(|error| error.0)
        })) else {
            continue;
        };
        commands.entity(entity).insert(BranchTask(task));
    }
}

fn start(
    requests: Populated<
        (Entity, &BranchQuery),
        (Without<RequestRetired>, Without<BranchSubscriber>),
    >,
    reads: Query<(
        Entity,
        &BranchRead,
        Has<ReadRetired>,
        Has<RefsComplete>,
        Has<RegistrationsComplete>,
    )>,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_deref().map(|wake| wake.0.clone());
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
        if request.source != *Path::new(&request.project) {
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
        let path = source.as_ref().to_path_buf();
        let started = Instant::now();
        let Ok(task) = GitTask::try_from((&runtime.background, waker.clone(), move || {
            CheckoutInfo::try_from(path.as_path())
                .map(|checkout| {
                    let observed = RepositorySource::from(checkout.root.as_path());
                    DiscoveryOutput {
                        checkout,
                        source: observed,
                    }
                })
                .map_err(|error| error.0)
        })) else {
            continue;
        };
        let read = commands
            .spawn((
                Name::new("start.branch.read"),
                BranchRead {
                    source: source.clone(),
                    started,
                },
                BranchTask(task),
            ))
            .id();
        admitted.push((read, source, started));
        commands
            .entity(entity)
            .insert((BranchSubscriber(read), OperationState::Running));
    }
}
