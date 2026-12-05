use std::path::Path;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_path::PathIdentity;

use super::super::job::{GitReadJob, RepositoryJob};
use super::super::read::RepositoryRequestIdentity;
use super::super::repository::GitRepository;
use super::super::state::{GitRepositoryLoadRevision, GitState};
use super::super::status::FileGit;
use super::{GitJob, GitJobRetired, GitJobRunning, GitMutation, RetirementSet};

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(accept)
            .add_observer(running)
            .add_observer(cancel)
            .add_systems(PostUpdate, finish_retired)
            .add_systems(Update, cancel_orphaned.in_set(RetirementSet));
    }
}

type AcceptedJobs<'w, 's> = Query<
    'w,
    's,
    (
        &'static GitJob,
        Has<GitReadJob>,
        Option<&'static RepositoryJob>,
        Has<RepositoryRequestIdentity>,
    ),
>;

fn accept(trigger: On<Add<GitJob>>, jobs: AcceptedJobs, mut commands: Commands) {
    let entity = trigger.event_target();
    let Ok((job, read, repository, identified)) = jobs.get(entity) else {
        return;
    };
    if read {
        if !identified && let Some(repository) = repository {
            commands
                .entity(entity)
                .insert(RepositoryRequestIdentity::capture(&repository.path));
        }
        return;
    }
    commands.entity(entity).insert((
        GitMutation,
        OperationBundle::named("git.change"),
        OperationTarget::new(job.webview),
    ));
}

fn running(
    trigger: On<Add<GitJobRunning>>,
    mutations: Query<(), With<GitMutation>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if mutations.contains(entity) {
        commands
            .entity(entity)
            .insert((OperationState::Running, OperationRetained));
    }
}

type CancelableJobs<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static OperationState>,
        Has<GitJobRunning>,
        Has<GitMutation>,
        Has<RepositoryJob>,
    ),
>;

fn cancel(trigger: On<Remove<GitJob>>, jobs: CancelableJobs, mut commands: Commands) {
    let entity = trigger.event_target();
    let Ok((state, running, mutation, is_repository)) = jobs.get(entity) else {
        return;
    };
    if state
        .is_some_and(|state| !matches!(state, OperationState::Pending | OperationState::Running))
    {
        return;
    }
    let mut entity = commands.entity(entity);
    if running {
        entity.try_insert(GitJobRetired);
        if !is_repository {
            entity.try_remove::<(GitJobRunning, GitRepository, OperationRetained)>();
        }
    }
    if state.is_some() {
        entity.try_insert(OperationState::Canceled);
    } else if !mutation && !is_repository {
        entity.try_insert(GitJobRetired);
    }
}

type DrainedJobs<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        With<GitJobRetired>,
        Without<GitJobRunning>,
        Without<GitMutation>,
    ),
>;

fn finish_retired(jobs: DrainedJobs, mut commands: Commands) {
    for entity in &jobs {
        commands.entity(entity).despawn();
    }
}

type OrphanCheckJobs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static GitJob,
        Option<&'static RepositoryJob>,
        Has<GitJobRunning>,
        Has<GitMutation>,
    ),
>;

fn cancel_orphaned(
    jobs: OrphanCheckJobs,
    owners: Query<(Option<&GitState>, Option<&FileGit>)>,
    load_revisions: Query<&GitRepositoryLoadRevision>,
    mut commands: Commands,
) {
    for (entity, job, repository, running, mutation) in &jobs {
        let Ok((state, file)) = owners.get(job.webview) else {
            if running || mutation {
                commands.entity(entity).remove::<GitJob>();
            } else {
                commands.entity(entity).despawn();
            }
            continue;
        };
        if state.is_none() && file.is_none() {
            if running || mutation {
                commands.entity(entity).remove::<GitJob>();
            } else {
                commands.entity(entity).despawn();
            }
            continue;
        }
        let Some((state, repository)) = state.zip(repository) else {
            continue;
        };
        if !load_revisions
            .get(job.webview)
            .is_ok_and(|revision| revision.matches(repository.revision))
            || PathIdentity::lexical(Path::new(&state.snapshot.workspace))
                != PathIdentity::lexical(&repository.path)
        {
            if running {
                commands.entity(entity).remove::<GitJob>();
            } else {
                commands.entity(entity).despawn();
            }
        }
    }
}
