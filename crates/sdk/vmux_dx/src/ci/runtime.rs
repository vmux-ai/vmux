use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::Waker;
use std::thread;
use std::time::Duration;

use bevy_app::{App, PostUpdate, PreStartup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::cli::{CliArgOsValue, CliInvocation, CliOutcome, CliWake};
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{CreatedAt, Cwd, JobWake, OperationBundle, OperationPlugin, OperationState, Order};
use vmux_job::{
    CancelToken, JobSet, JobsPlugin, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin,
    WorkerTaskRunning, WorkerTaskSpawned,
};
use vmux_manifest::RegistryPlugin;
use vmux_manifest::manifest::ManifestPlugin;

use crate::Settings;
use crate::environment::Environment;
use crate::platform::SignalPending;
use crate::signals::Signals;
use io::cache::{RestoreFiles, StageFiles};
use io::fs::{
    Bytes, CapturedSources, DirectoryFact, DirectoryProbe, OptionalBytes, OptionalRead, Print,
    ProbeRead, ProbedBytes, Publish, ReadFile, RemoveDirectory, RemoveFile, RemoveLink, SetTimes,
    SourceFacts, SourceSnapshot, Written,
};
use io::process::{Capture, Captured, ProbeCapture, ProbedCapture};
use io::{Failed, Flight, Guard, Owner, Payload, PendingGuard};
#[cfg(test)]
use state::Emission;
use state::{
    ActiveRoot, CiStepInvocation, CiStepInvocationItem, Completed, Context, EnvText, ForwardArgs,
    Input, IoEmit, IoRequest, LatestRead, PendingRead, Root, Sequence, Stage,
};

mod artifact;
mod cache;
mod checks;
pub(crate) mod io;
mod plan;
mod retention;
mod sdk;
mod sources;
mod state;
#[cfg(test)]
mod tests;
mod workflow;

pub struct CiPlugin;

impl bevy_app::Plugin for CiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(Feature::MANIFEST),
            (
                WorkerTaskPlugin::<Outcome<Capture, Output>>::default(),
                WorkerTaskPlugin::<Outcome<ProbeCapture, Result<Output, String>>>::default(),
                WorkerTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
                WorkerTaskPlugin::<Outcome<Publish, ()>>::default(),
                WorkerTaskPlugin::<Outcome<DirectoryProbe, Option<bool>>>::default(),
                WorkerTaskPlugin::<Outcome<Print, ()>>::default(),
                WorkerTaskPlugin::<Outcome<OptionalRead, Option<Vec<u8>>>>::default(),
                WorkerTaskPlugin::<Outcome<ProbeRead, Result<Vec<u8>, String>>>::default(),
            ),
            (
                WorkerTaskPlugin::<Outcome<RemoveFile, ()>>::default(),
                WorkerTaskPlugin::<Outcome<RemoveLink, ()>>::default(),
                WorkerTaskPlugin::<Outcome<RemoveDirectory, ()>>::default(),
                WorkerTaskPlugin::<Outcome<SetTimes, ()>>::default(),
                WorkerTaskPlugin::<Outcome<SourceFacts, SourceSnapshot>>::default(),
                WorkerTaskPlugin::<Outcome<StageFiles, ()>>::default(),
                WorkerTaskPlugin::<Outcome<RestoreFiles, ()>>::default(),
            ),
        ))
        .add_plugins((
            plan::CiPlanPlugin,
            artifact::CiArtifactPlugin,
            sources::CiSourcesPlugin,
            cache::CiCachePlugin,
            checks::CiChecksPlugin,
            sdk::CiSdkPlugin,
            retention::CiRetentionPlugin,
        ))
        .configure_sets(
            Update,
            (Stage::Admit, Stage::Step).chain().before(JobSet::Submit),
        )
        .add_systems(PreStartup, initialize)
        .add_systems(Update, (admit, cancel).chain().in_set(Stage::Admit))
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
            Update,
            (cancel, failures, finish).chain().after(JobSet::Apply),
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

pub struct CiRun(pub CliInvocation);

impl TryFrom<Vec<OsString>> for CiRun {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(mut arguments: Vec<OsString>) -> crate::Result<Self> {
        if arguments.is_empty() {
            return Err("Usage: vmux-ci <operation> [arguments]".into());
        }
        let name = arguments
            .remove(0)
            .into_string()
            .map_err(|_| "CI operation must be UTF-8")?;
        if name.starts_with('-')
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
        {
            return Err("Invalid CI operation".into());
        }
        let mut values = BTreeMap::new();
        values.insert("forward".into(), arguments);
        Ok(Self(CliInvocation {
            command: format!("dx.ci.{name}"),
            arguments: values,
        }))
    }
}

impl TryFrom<CiRun> for u8 {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(run: CiRun) -> crate::Result<Self> {
        let mut app = App::new();
        let wake = Arc::new(CliWake::current());
        app.insert_resource(Signals::try_from(())?)
            .insert_resource(JobWake(Waker::from(wake)))
            .add_plugins((
                TimePlugin,
                OperationPlugin,
                JobsPlugin,
                RegistryPlugin,
                CiPlugin,
            ));
        let entity = app.world_mut().spawn(run.0).id();
        loop {
            app.update();
            if let Some(result) = app.world_mut().entity_mut(entity).take::<CliOutcome>() {
                return result.0.map_err(Into::into);
            }
            thread::park_timeout(Duration::from_millis(5));
        }
    }
}

#[vmux_manifest::manifest("runtime/vmux.ron")]
pub struct Feature;

#[derive(QueryData)]
struct ReadRow<T: Component> {
    owner: &'static Owner,
    parent: &'static ChildOf,
    order: &'static Order,
    state: &'static OperationState,
    data: Option<&'static T>,
}

#[derive(QueryFilter)]
struct ReadFilter<S: Component> {
    _slot: With<S>,
    _not_root: Without<Root>,
}

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, String>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

fn initialize(input: Query<&Input>, mut commands: Commands) {
    if !input.is_empty() {
        return;
    }
    if let Ok(root) = env::current_dir() {
        commands.spawn((
            Name::new("CI input"),
            Input {
                root,
                environment: Environment::current(),
            },
        ));
    }
}

fn admit(
    invocations: Query<
        '_,
        '_,
        (Entity, &'static CliInvocation),
        (Without<Root>, Without<CliOutcome>),
    >,
    input: Query<&Input>,
    mut commands: Commands,
) {
    let Ok(input) = input.single() else {
        return;
    };
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("dx.ci.") {
            continue;
        }
        let recognized = Feature::MANIFEST
            .manifest()
            .cli
            .as_ref()
            .is_some_and(|cli| {
                cli.commands.iter().any(|root| {
                    root.commands
                        .iter()
                        .any(|operation| operation.id == invocation.command)
                })
            });
        if !recognized {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("Unknown CI operation".into())));
            continue;
        }
        let root = CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .unwrap_or_else(|| input.root.clone());
        let Ok(operation) = OperationBundle::try_new(&invocation.command) else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("Invalid CI operation".into())));
            continue;
        };
        commands.entity(entity).insert((
            Root,
            Context { root: root.clone() },
            Settings(input.environment.clone()),
            Sequence::default(),
            Cwd(root),
            CreatedAt(vmux_ecs::UnixMillis::now().0),
            Name::new(invocation.command.clone()),
            operation.running(),
        ));
    }
}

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
        Without<WorkerTaskRunning<Outcome<J, V>>>,
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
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
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            lane,
            move |cancel: CancelToken| {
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
            },
        ))
        .0
        {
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
            Option<&'static WorkerTaskFailed<Outcome<J, V>>>,
            &'static Owner,
            &'static ChildOf,
            &'static OperationState,
        ),
        Or<(With<Outcome<J, V>>, With<WorkerTaskFailed<Outcome<J, V>>>)>,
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
            .try_remove::<(Outcome<J, V>, WorkerTaskFailed<Outcome<J, V>>)>();
    }
}

fn cancel(
    roots: Query<'_, '_, (Entity, &'static OperationState, Option<&'static Completed>), With<Root>>,
    children: Query<'_, '_, (Entity, &'static Owner, &'static OperationState)>,
    mut commands: Commands,
) {
    for (root, state, complete) in &roots {
        let canceled = *state == OperationState::Canceled || SignalPending::from(()).0.is_some();
        let failed = complete.is_some_and(|complete| complete.0.is_err());
        if !canceled && !failed {
            continue;
        }
        if canceled {
            commands
                .entity(root)
                .insert(Completed(Err("CI operation canceled".into())));
        }
        for (entity, owner, state) in &children {
            if owner.0 == root && matches!(state, OperationState::Pending | OperationState::Running)
            {
                commands.entity(entity).insert(OperationState::Canceled);
            }
        }
    }
}

fn failures(
    failures: Query<
        '_,
        '_,
        (
            &'static Owner,
            Option<&'static ChildOf>,
            Option<&'static Failed>,
            &'static OperationState,
        ),
    >,
    roots: Query<'_, '_, Option<&'static Completed>, (With<Root>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for (owner, parent, failure, state) in &failures {
        match roots.get(owner.0) {
            Ok(Some(complete)) if complete.0.is_err() => continue,
            Err(_) => continue,
            _ => {}
        }
        if parent.map(ChildOf::parent) != Some(owner.0) {
            commands
                .entity(owner.0)
                .insert(Completed(Err("CI IO ownership changed".into())));
        } else if let Some(failure) = failure {
            commands
                .entity(owner.0)
                .insert(Completed(Err(failure.0.clone())));
        } else if *state == OperationState::Canceled {
            commands
                .entity(owner.0)
                .insert(Completed(Err("CI IO canceled".into())));
        }
    }
}

fn finish(
    roots: Query<'_, '_, (Entity, &'static Completed), (With<Root>, Without<CliOutcome>)>,
    flights: Query<'_, '_, (&'static Owner, &'static Flight)>,
    mut commands: Commands,
) {
    for (root, complete) in &roots {
        if flights
            .iter()
            .any(|(owner, flight)| owner.0 == root && flight.0.load(Ordering::Acquire))
        {
            continue;
        }
        let state = if complete.0.is_ok() {
            OperationState::Succeeded
        } else {
            OperationState::Failed
        };
        commands
            .entity(root)
            .insert((CliOutcome(complete.0.clone()), state));
    }
}
