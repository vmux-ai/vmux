use std::marker::PhantomData;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken,
    JobSet, Lane,
};

use cache::{RestoreFiles, StageFiles};
use fs::{
    Bytes, CapturedSources, DirectoryFact, DirectoryProbe, OptionalBytes, OptionalRead, Print,
    ProbeRead, ProbedBytes, Publish, ReadFile, RemoveDirectory, RemoveFile, RemoveLink, SetTimes,
    SourceFacts, SourceSnapshot, Written,
};
use process::{Capture, Captured, ProbeCapture, ProbedCapture};

pub(crate) use crate::ci::storage::Payload;
pub(crate) use crate::ci::storage::ci_cache as cache;
pub(crate) use crate::ci::storage::ci_fs as fs;
pub(crate) use crate::ci::storage::ci_process as process;

pub(crate) struct CiIoPlugin;

impl Plugin for CiIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
            BlockingTaskPlugin::<Outcome<ProbeCapture, Result<Output, String>>>::default(),
            BlockingTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
            BlockingTaskPlugin::<Outcome<Publish, ()>>::default(),
            BlockingTaskPlugin::<Outcome<DirectoryProbe, Option<bool>>>::default(),
            BlockingTaskPlugin::<Outcome<Print, ()>>::default(),
            BlockingTaskPlugin::<Outcome<OptionalRead, Option<Vec<u8>>>>::default(),
            BlockingTaskPlugin::<Outcome<ProbeRead, Result<Vec<u8>, String>>>::default(),
        ))
        .add_plugins((
            BlockingTaskPlugin::<Outcome<RemoveFile, ()>>::default(),
            BlockingTaskPlugin::<Outcome<RemoveLink, ()>>::default(),
            BlockingTaskPlugin::<Outcome<RemoveDirectory, ()>>::default(),
            BlockingTaskPlugin::<Outcome<SetTimes, ()>>::default(),
            BlockingTaskPlugin::<Outcome<SourceFacts, SourceSnapshot>>::default(),
            BlockingTaskPlugin::<Outcome<StageFiles, ()>>::default(),
            BlockingTaskPlugin::<Outcome<RestoreFiles, ()>>::default(),
        ))
        .add_systems(
            Update,
            (
                submit::<Capture, Output, true>,
                submit::<ProbeCapture, Result<Output, String>, true>,
                submit::<ReadFile, Vec<u8>, false>,
                submit::<Publish, (), false>,
                submit::<DirectoryProbe, Option<bool>, false>,
                submit::<Print, (), false>,
                submit::<OptionalRead, Option<Vec<u8>>, false>,
                submit::<ProbeRead, Result<Vec<u8>, String>, false>,
                submit::<RemoveFile, (), false>,
                submit::<RemoveLink, (), false>,
                submit::<RemoveDirectory, (), false>,
                submit::<SetTimes, (), false>,
                submit::<SourceFacts, SourceSnapshot, false>,
                submit::<StageFiles, (), false>,
                submit::<RestoreFiles, (), false>,
            )
                .in_set(JobSet::Submit),
        )
        .add_systems(
            Update,
            (
                adopt::<Capture, Output, Captured>,
                adopt::<ProbeCapture, Result<Output, String>, ProbedCapture>,
                adopt::<ReadFile, Vec<u8>, Bytes>,
                adopt::<Publish, (), Written>,
                adopt::<DirectoryProbe, Option<bool>, DirectoryFact>,
                adopt::<Print, (), Written>,
                adopt::<OptionalRead, Option<Vec<u8>>, OptionalBytes>,
                adopt::<ProbeRead, Result<Vec<u8>, String>, ProbedBytes>,
                adopt::<RemoveFile, (), Written>,
                adopt::<RemoveLink, (), Written>,
                adopt::<RemoveDirectory, (), Written>,
                adopt::<SetTimes, (), Written>,
                adopt::<SourceFacts, SourceSnapshot, CapturedSources>,
                adopt::<StageFiles, (), Written>,
                adopt::<RestoreFiles, (), Written>,
            )
                .in_set(JobSet::Apply),
        )
        .add_systems(
            PostUpdate,
            (
                cleanup::<Capture>,
                cleanup::<ProbeCapture>,
                cleanup::<ReadFile>,
                cleanup::<Publish>,
                cleanup::<DirectoryProbe>,
                cleanup::<Print>,
                cleanup::<OptionalRead>,
                cleanup::<ProbeRead>,
                cleanup::<RemoveFile>,
                cleanup::<RemoveLink>,
                cleanup::<RemoveDirectory>,
                cleanup::<SetTimes>,
                cleanup::<SourceFacts>,
                cleanup::<StageFiles>,
                cleanup::<RestoreFiles>,
            )
                .in_set(JobSet::Cleanup),
        );
    }
}

pub(crate) struct Guard(Arc<AtomicBool>);

impl Guard {
    pub(crate) fn new(pending: Arc<AtomicBool>) -> Self {
        Self(pending)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Component)]
pub(crate) struct PendingGuard(pub(crate) Arc<Guard>);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, String>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

#[derive(Component)]
pub(crate) struct Flight(pub(crate) Arc<AtomicBool>);

#[derive(Component)]
pub(crate) struct Owner(pub Entity);

#[derive(Component, Clone)]
pub(crate) struct Failed(pub String);

fn submit<J, V, const PROCESS: bool>(
    pending: Query<
        '_,
        '_,
        (
            Entity,
            &'static J,
            &'static PendingGuard,
            &'static OperationState,
        ),
        Without<BlockingTaskRunning<Outcome<J, V>>>,
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = String>,
{
    let lane = if PROCESS { Lane::Process } else { Lane::Short };
    for (entity, job, guard, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<(J, PendingGuard)>();
            continue;
        }
        let job = job.clone();
        let guard = guard.0.clone();
        if submit.spawn_with_cancel(entity, lane, move |cancel| {
            let result = if cancel.is_canceled() {
                Err("CI operation canceled".into())
            } else {
                Payload::<V>::try_from((job, cancel)).map(|value| value.0)
            };
            Outcome::<J, V> {
                result,
                _guard: guard,
                _job: PhantomData,
            }
        }) {
            commands.entity(entity).try_remove::<(J, PendingGuard)>();
        }
    }
}

fn cleanup<J: Component>(
    pending: Query<'_, '_, (Entity, &'static OperationState), With<J>>,
    mut commands: Commands,
) {
    for (entity, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<(J, PendingGuard)>();
        }
    }
}

fn adopt<J, V, D>(
    results: Query<
        '_,
        '_,
        (
            Entity,
            Option<&'static Outcome<J, V>>,
            Option<&'static BlockingTaskFailed<Outcome<J, V>>>,
            &'static Owner,
            &'static ChildOf,
            &'static OperationState,
        ),
        Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
    >,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, outcome, failed, owner, parent, state) in &results {
        if owner.0 != parent.parent()
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if let Some(outcome) = outcome {
            match &outcome.result {
                Ok(data) => {
                    commands
                        .entity(entity)
                        .insert((D::from(data.clone()), OperationState::Succeeded));
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert((Failed(error.clone()), OperationState::Failed));
                }
            }
        } else if let Some(failed) = failed {
            commands
                .entity(entity)
                .insert((Failed(failed.error.to_string()), OperationState::Failed));
        }
        commands
            .entity(entity)
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}
