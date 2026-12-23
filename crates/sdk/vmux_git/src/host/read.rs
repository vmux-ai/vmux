#[cfg(feature = "ui")]
use std::collections::HashSet;
#[cfg(feature = "ui")]
use std::sync::Arc;
#[cfg(feature = "ui")]
use std::time::Instant;

#[cfg(feature = "ui")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "ui")]
use bevy_ecs::prelude::*;
#[cfg(feature = "ui")]
use vmux_path::PathIdentity;

#[cfg(feature = "ui")]
use super::job::RepositoryJob;
#[cfg(feature = "ui")]
use super::job_runner::{GitJob, GitJobRunning, RepositoryOutput, RetirementSet};
#[cfg(feature = "ui")]
use super::repository::{GitRepository, RepositoryExt, RepositorySummaryLoader};
#[cfg(feature = "ui")]
use super::runtime::{GitRuntime, GitTask};
#[cfg(feature = "ui")]
use crate::event::{GitOperationError, GitRepositorySnapshot};
#[cfg(feature = "ui")]
pub(super) use cache::Repositories;
#[cfg(feature = "ui")]
use cache::{REPOSITORY_READ_CAPACITY, RepositoryAlias, RepositoryRead};
pub use identity::SourceIdentity;
#[cfg(feature = "ui")]
pub(super) use identity::{PageRepositorySource, RepositoryRequestIdentity, SourceMatch};

#[cfg(feature = "ui")]
mod cache;
mod identity;

#[cfg(feature = "ui")]
pub(super) struct ReadPlugin;

#[cfg(feature = "ui")]
impl Plugin for ReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(request).add_systems(
            Update,
            (
                poll_discovery,
                join,
                poll_reads,
                distribute,
                finish_retired,
                refresh_aliases,
                evict,
            )
                .chain()
                .in_set(ReadSet)
                .in_set(super::GitUpdateSet::Jobs)
                .after(RetirementSet),
        );
    }
}

#[cfg(feature = "ui")]
#[vmux_ecs::system_set]
pub(super) struct ReadSet;

#[cfg(feature = "ui")]
#[derive(EntityEvent)]
pub(super) struct RepositoryReadRequest {
    #[event_target]
    pub(super) entity: Entity,
}

#[cfg(feature = "ui")]
#[derive(Component)]
struct DiscoveryTask(GitTask<Result<RepositoryDiscovery, GitOperationError>>);

#[cfg(feature = "ui")]
#[derive(Component)]
struct RepositoryDiscovery {
    repository: GitRepository,
    is_worktree: bool,
    source: SourceIdentity,
}

#[cfg(feature = "ui")]
#[derive(Component)]
struct ReadTask(GitTask<RepositoryOutput>);

#[cfg(feature = "ui")]
#[derive(Component)]
struct RepositorySubscriber(Entity);

#[cfg(feature = "ui")]
fn request(
    trigger: On<RepositoryReadRequest>,
    jobs: Query<(&RepositoryJob, &RepositoryRequestIdentity)>,
    runtime: Res<GitRuntime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((job, identity)) = jobs.get(entity) else {
        return;
    };
    if !identity.source.matches(&job.path) {
        commands
            .entity(entity)
            .insert(RepositoryOutput(Err(GitOperationError {
                message: "Git repository source changed".into(),
            })));
        return;
    }
    let path = std::path::PathBuf::from(identity.source.path.clone());
    let Some(task) = runtime
        .interactive
        .try_spawn(wake.as_deref().map(|wake| wake.0.clone()), move || {
            GitRepository::discover_with_worktree(&path)
                .map(|(repository, is_worktree)| RepositoryDiscovery {
                    source: SourceIdentity::capture(repository.path()),
                    repository,
                    is_worktree,
                })
                .map_err(|error| GitOperationError { message: error.0 })
        })
        .ok()
    else {
        return;
    };
    commands
        .entity(entity)
        .insert((GitJobRunning, DiscoveryTask(task)));
}

#[cfg(feature = "ui")]
fn poll_discovery(
    mut tasks: Query<(
        Entity,
        &mut DiscoveryTask,
        &RepositoryJob,
        &RepositoryRequestIdentity,
        Has<GitJob>,
    )>,
    mut commands: Commands,
) {
    for (entity, mut task, job, identity, attached) in &mut tasks {
        let valid = identity.source.matches(&job.path);
        if !attached || !valid {
            task.0.cancel();
        }
        if !task.0.is_finished() {
            continue;
        }
        if !attached {
            commands.entity(entity).despawn();
            continue;
        }
        let result = if !valid {
            Err(GitOperationError {
                message: "Git repository source changed".into(),
            })
        } else {
            match task.0.poll() {
                Some(Ok(result)) => result,
                _ => Err(GitOperationError {
                    message: "Git repository discovery worker failed".into(),
                }),
            }
        };
        let mut entity = commands.entity(entity);
        entity.remove::<DiscoveryTask>();
        match result {
            Ok(discovery) => {
                entity.insert(discovery);
            }
            Err(error) => {
                entity
                    .remove::<GitJobRunning>()
                    .insert(RepositoryOutput(Err(error)));
            }
        }
    }
}

#[cfg(feature = "ui")]
type DiscoveredJobs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static RepositoryJob,
        &'static RepositoryDiscovery,
        &'static RepositoryRequestIdentity,
    ),
    (With<GitJob>, Without<RepositorySubscriber>),
>;

#[cfg(feature = "ui")]
fn join(
    jobs: DiscoveredJobs,
    reads: Query<(Entity, &RepositoryRead, Has<ReadTask>)>,
    runtime: Res<GitRuntime>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let mut admitted: Vec<(Entity, SourceIdentity, Instant)> = Vec::new();
    for (entity, job, discovery, identity) in &jobs {
        if !identity.source.matches(&job.path) || !discovery.source.valid() {
            commands
                .entity(entity)
                .remove::<(GitJobRunning, RepositoryDiscovery)>()
                .insert(RepositoryOutput(Err(GitOperationError {
                    message: "Git repository source changed".into(),
                })));
            continue;
        }
        let mut selected = None;
        let mut waiting = false;
        for (read_entity, read, running) in &reads {
            if read.started >= identity.accepted
                && read.source == discovery.source
                && read.source.valid()
            {
                selected = Some(read_entity);
                break;
            }
            if running && read.source.path == PathIdentity::resolve(discovery.repository.path()) {
                waiting = true;
            }
        }
        for (read_entity, source, started) in &admitted {
            if *started >= identity.accepted && *source == discovery.source {
                selected = Some(*read_entity);
                break;
            }
        }
        if let Some(read) = selected {
            commands.entity(entity).insert(RepositorySubscriber(read));
            continue;
        }
        if waiting {
            continue;
        }
        let source = discovery.source.clone();
        let repository = GitRepository::at(std::path::PathBuf::from(source.path.clone()));
        let started = Instant::now();
        let is_worktree = discovery.is_worktree;
        let Some(task) = runtime
            .interactive
            .try_spawn(wake.as_deref().map(|wake| wake.0.clone()), move || {
                RepositoryOutput(
                    GitRepositorySnapshot::load_discovered_summary(
                        repository.path(),
                        &repository,
                        is_worktree,
                    )
                    .map(Arc::new)
                    .map_err(|error| GitOperationError { message: error.0 }),
                )
            })
            .ok()
        else {
            continue;
        };
        let read = commands
            .spawn((
                Name::new("git.repository.read"),
                RepositoryRead {
                    source: source.clone(),
                    started,
                },
                ReadTask(task),
            ))
            .id();
        admitted.push((read, source, started));
        commands.entity(entity).insert(RepositorySubscriber(read));
    }
}

#[cfg(feature = "ui")]
fn poll_reads(
    mut reads: Query<(Entity, &RepositoryRead, &mut ReadTask)>,
    subscribers: Query<&RepositorySubscriber, With<GitJob>>,
    mut commands: Commands,
) {
    for (entity, read, mut task) in &mut reads {
        let attached = subscribers.iter().any(|subscriber| subscriber.0 == entity);
        let valid = read.source.valid();
        if !attached || !valid {
            task.0.cancel();
        }
        if !task.0.is_finished() {
            continue;
        }
        if !attached {
            commands.entity(entity).despawn();
            continue;
        }
        let output = if !valid {
            RepositoryOutput(Err(GitOperationError {
                message: "Git repository source changed".into(),
            }))
        } else {
            match task.0.poll() {
                Some(Ok(output)) => output,
                _ => RepositoryOutput(Err(GitOperationError {
                    message: "Git repository load worker failed".into(),
                })),
            }
        };
        commands.entity(entity).remove::<ReadTask>().insert(output);
    }
}

#[cfg(feature = "ui")]
fn distribute(
    jobs: Query<
        (
            Entity,
            &RepositoryJob,
            &RepositoryRequestIdentity,
            &RepositorySubscriber,
        ),
        With<GitJob>,
    >,
    reads: Query<(&RepositoryRead, &RepositoryOutput)>,
    aliases: Query<(Entity, &RepositoryAlias)>,
    mut commands: Commands,
) {
    let mut refreshed_aliases = HashSet::new();
    for (entity, job, identity, subscriber) in &jobs {
        let Ok((read, output)) = reads.get(subscriber.0) else {
            continue;
        };
        let output = if identity.source.matches(&job.path) && read.source.valid() {
            output.clone()
        } else {
            RepositoryOutput(Err(GitOperationError {
                message: "Git repository source changed".into(),
            }))
        };
        if output.0.is_ok() {
            let requested = std::path::PathBuf::from(PathIdentity::lexical(&job.path));
            if refreshed_aliases.insert(requested.clone()) {
                for (alias_entity, alias) in &aliases {
                    if alias.requested == requested {
                        commands.entity(alias_entity).try_despawn();
                    }
                }
                commands.spawn((
                    Name::new("git.repository.alias"),
                    RepositoryAlias {
                        requested,
                        source: identity.source.clone(),
                        read: subscriber.0,
                        touched: Instant::now(),
                    },
                ));
            }
        }
        commands
            .entity(entity)
            .remove::<(GitJobRunning, RepositorySubscriber, RepositoryDiscovery)>()
            .insert((
                output,
                PageRepositorySource {
                    requested: std::path::PathBuf::from(PathIdentity::lexical(&job.path)),
                    request: identity.source.clone(),
                    root: read.source.clone(),
                },
            ));
    }
}

#[cfg(feature = "ui")]
fn finish_retired(
    jobs: Query<(Entity, &RepositorySubscriber), Without<GitJob>>,
    reads: Query<(), With<ReadTask>>,
    mut commands: Commands,
) {
    for (entity, subscriber) in &jobs {
        if !reads.contains(subscriber.0) {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(feature = "ui")]
fn refresh_aliases(
    reads: Query<(Entity, &RepositoryRead), With<RepositoryOutput>>,
    mut aliases: Query<&mut RepositoryAlias>,
) {
    for mut alias in &mut aliases {
        let Ok((_, current)) = reads.get(alias.read) else {
            continue;
        };
        let mut selected = alias.read;
        let mut latest = current.started;
        for (entity, read) in &reads {
            if read.source == current.source && read.started > latest {
                latest = read.started;
                selected = entity;
            }
        }
        alias.read = selected;
    }
}

#[cfg(feature = "ui")]
type CompletedReads<'w, 's> =
    Query<'w, 's, (Entity, &'static RepositoryRead), (With<RepositoryOutput>, Without<ReadTask>)>;

#[cfg(feature = "ui")]
fn evict(
    reads: CompletedReads,
    live_reads: Query<(), With<RepositoryRead>>,
    subscribers: Query<&RepositorySubscriber>,
    aliases: Query<(Entity, &RepositoryAlias)>,
    mut commands: Commands,
) {
    let mut retained = Vec::new();
    for (entity, read) in &reads {
        if subscribers.iter().any(|subscriber| subscriber.0 == entity) {
            continue;
        }
        if reads
            .iter()
            .any(|(_, newer)| newer.source == read.source && newer.started > read.started)
        {
            commands.entity(entity).despawn();
        } else {
            retained.push((read.started, entity));
        }
    }
    retained.sort_by_key(|(started, _)| *started);
    let excess = retained.len().saturating_sub(REPOSITORY_READ_CAPACITY);
    for (_, entity) in retained.into_iter().take(excess) {
        commands.entity(entity).despawn();
    }
    let mut retained = Vec::new();
    for (entity, alias) in &aliases {
        if !live_reads.contains(alias.read) {
            commands.entity(entity).despawn();
        } else {
            retained.push((alias.touched, entity, alias.requested.clone()));
        }
    }
    retained.sort_by_key(|(touched, _, _)| std::cmp::Reverse(*touched));
    let mut requested = Vec::new();
    for (_, entity, path) in retained {
        if requested.contains(&path) || requested.len() >= RepositoryAlias::CAPACITY {
            commands.entity(entity).despawn();
        } else {
            requested.push(path);
        }
    }
}

#[cfg(all(test, feature = "ui"))]
mod tests;
