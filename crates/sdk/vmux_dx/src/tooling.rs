use std::env;
use std::fs::Metadata;
use std::marker::PhantomData;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::cli::CliOutcome;
use vmux_ecs::{JobWake, OperationBundle, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, CancelToken, JobSet, Lane,
};

use crate::debug::jobs::{Flight, FlightPending, Guard as JobGuard};
use crate::execution::Failure;
use crate::platform::SignalPending;
use crate::policy::Policy;
use crate::project_config::DxProjectConfig;
use crate::repository::{Checkout, CheckoutToolsRoot};
use crate::storage::Storage;
use crate::storage_runtime::jobs::{Capture, Done, Inspect, PathMetadata, Payload, ToolOutput};
use crate::target_lock::TargetLock;
use crate::tui::FailedDiagnostic;
use crate::{Completion, Settings};
use jobs::{Acquire, CreateDirectory, Fingerprint, Handoff, Lock, SourceKey};

use state::{
    Arguments, Bootstrap, Caller, Complete, Failed, Guard, Io, Owner, Phase, Received, Submitted,
};
pub(crate) use state::{Checked, Compiling, Requested, Waiting};

pub mod jobs;
mod state;
mod steps;

pub(crate) struct ToolingPlugin;

impl bevy_app::Plugin for ToolingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
            BlockingTaskPlugin::<Outcome<SourceKey, String>>::default(),
            BlockingTaskPlugin::<Outcome<CreateDirectory, ()>>::default(),
            BlockingTaskPlugin::<Outcome<Acquire, Arc<TargetLock>>>::default(),
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
            BlockingTaskPlugin::<Outcome<Handoff, ()>>::default(),
            steps::StepsPlugin,
        ))
        .configure_sets(
            Update,
            (Stage::Collect, Stage::Decide, Stage::Submit, Stage::Finish)
                .chain()
                .in_set(JobSet::Apply)
                .after(crate::Stage::Execute),
        )
        .configure_sets(
            Update,
            (DecideStep::Guard, DecideStep::Advance)
                .chain()
                .in_set(Stage::Decide),
        )
        .add_observer(accept)
        .add_systems(PreUpdate, cancel)
        .add_systems(
            Update,
            (
                receive::<Inspect, Option<Metadata>, PathMetadata>,
                receive::<SourceKey, String, Fingerprint>,
                receive::<CreateDirectory, (), Done>,
                receive::<Acquire, Arc<TargetLock>, Lock>,
                receive::<Capture, Output, ToolOutput>,
                receive::<Handoff, (), Done>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(Update, (cancel, guard).chain().in_set(DecideStep::Guard))
        .add_systems(
            Update,
            (
                submit::<Inspect, Option<Metadata>>,
                submit::<SourceKey, String>,
                submit::<CreateDirectory, ()>,
                submit::<Acquire, Arc<TargetLock>>,
                submit::<Capture, Output>,
                submit::<Handoff, ()>,
            )
                .in_set(Stage::Submit),
        )
        .add_systems(Update, finish.in_set(Stage::Finish));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DecideStep {
    Guard,
    Advance,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Stage {
    Collect,
    Decide,
    Submit,
    Finish,
}

#[derive(QueryData)]
#[query_data(mutable)]
struct AdvanceRequestRow {
    entity: Entity,
    checkout: &'static Checkout,
    settings: &'static Settings,
    arguments: &'static Arguments,
    phase: &'static mut Phase,
}

#[derive(QueryFilter)]
struct AdvanceRequestFilter {
    _bootstrap: With<Bootstrap>,
    _unfailed: Without<Failed>,
    _incomplete: Without<Complete>,
}

#[derive(QueryData)]
struct AdvanceResultRow {
    entity: Entity,
    owner: &'static Owner,
    metadata: Option<&'static PathMetadata>,
    fingerprint: Option<&'static Fingerprint>,
    done: Option<&'static Done>,
    lock: Option<&'static Lock>,
    output: Option<&'static ToolOutput>,
}

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<JobGuard>,
    _job: PhantomData<fn() -> J>,
}

fn receive<J, V, D>(
    results: Query<
        (
            Entity,
            Option<&Outcome<J, V>>,
            Option<&BlockingTaskFailed<Outcome<J, V>>>,
            &SubmittedParent,
            &Owner,
            &ChildOf,
        ),
        (
            Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
            Without<Received>,
        ),
    >,
    requests: Query<&OperationState, (With<Bootstrap>, Without<Failed>)>,
    callers: Query<(&Caller, Option<&ChildOf>)>,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, outcome, failed, submitted_parent, owner, parent) in &results {
        let valid = callers
            .get(owner.0)
            .is_ok_and(|(caller, parent)| parent.is_some_and(|parent| parent.parent() == caller.0))
            && parent.parent() == owner.0
            && submitted_parent.0 == parent.parent()
            && requests
                .get(owner.0)
                .is_ok_and(|state| *state == OperationState::Running);
        if !valid {
            commands
                .entity(entity)
                .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        match result {
            Ok(value) => {
                commands.entity(entity).insert((
                    D::from(value),
                    Received,
                    OperationState::Succeeded,
                ));
            }
            Err(error) => {
                commands.entity(owner.0).insert(Failed(error));
            }
        }
        commands
            .entity(entity)
            .try_remove::<(Outcome<J, V>, BlockingTaskFailed<Outcome<J, V>>)>();
    }
}

fn submit<J, V>(
    pending: Query<
        (Entity, &J, &Owner, &ChildOf),
        (
            With<Io>,
            Without<Submitted>,
            Without<BlockingTaskRunning<Outcome<J, V>>>,
        ),
    >,
    requests: Query<(Option<&Lock>, &OperationState), (With<Bootstrap>, Without<Failed>)>,
    callers: Query<(&Caller, Option<&ChildOf>)>,
    wake: Res<JobWake>,
    runtime: Res<BlockingRuntime>,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    for (entity, job, owner, parent) in &pending {
        let Ok((lock, state)) = requests.get(owner.0) else {
            continue;
        };
        if *state != OperationState::Running
            || !callers.get(owner.0).is_ok_and(|(caller, parent)| {
                parent.is_some_and(|parent| parent.parent() == caller.0)
            })
        {
            continue;
        }
        let loan: Option<Arc<TargetLock>> = lock.map(|lock| lock.0.clone());
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(JobGuard::new(
            loan,
            Vec::new(),
            complete,
            wake.0.clone(),
            None,
        ));
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            Some(&*wake),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| {
                let result = if cancel.is_canceled() {
                    Err(Failure::message("CLI bootstrap canceled"))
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
            commands.entity(entity).insert((
                Submitted,
                SubmittedParent(parent.parent()),
                flight,
                OperationState::Running,
            ));
        }
    }
}

fn accept(event: On<Requested>, existing: Query<(), With<Waiting>>, mut commands: Commands) {
    if existing.contains(event.entity) {
        return;
    }
    let policy = match Policy::configured(&event.environment) {
        Ok(policy) => policy,
        Err(error) => {
            commands
                .entity(event.entity)
                .insert(CliOutcome(Err(error.to_string())));
            return;
        }
    };
    let config = DxProjectConfig::load(&event.checkout.root).ok();
    let Some(dx_dir) = config
        .as_ref()
        .and_then(|cfg| cfg.workspace.dx_dir.clone())
        .filter(|dir| !dir.is_empty())
    else {
        commands.entity(event.entity).insert(Checked);
        return;
    };
    let mut checkout = event.checkout.clone();
    checkout.target = CheckoutToolsRoot::from((&checkout, &event.environment))
        .0
        .join(".vmux/cargo");
    checkout.build_target = None;
    let root = commands
        .spawn((
            Bootstrap,
            Caller(event.entity),
            Phase::Manifest,
            Arguments(env::args_os().skip(1).collect()),
            OperationBundle::named("dx.bootstrap").running(),
            Settings(event.environment.clone()),
            Storage::new(policy),
            checkout.clone(),
            ChildOf(event.entity),
        ))
        .id();
    commands.spawn((
        Io,
        Owner(root),
        Inspect(checkout.root.join(dx_dir).join("Cargo.toml")),
        OperationBundle::named("dx.bootstrap.io"),
        ChildOf(root),
    ));
    commands.entity(event.entity).insert(Waiting);
}

fn guard(
    mut completions: MessageReader<Completion>,
    guards: Query<&Owner, With<Guard>>,
    mut requests: Query<&mut Phase, With<Bootstrap>>,
    mut commands: Commands,
) {
    for completion in completions.read() {
        let Ok(owner) = guards.get(completion.entity) else {
            continue;
        };
        if completion.attempt != 1 || completion.context != owner.0 {
            continue;
        }
        let Ok(mut phase) = requests.get_mut(owner.0) else {
            continue;
        };
        match &completion.result {
            Ok(_) => {
                *phase = if *phase == Phase::Guard {
                    Phase::Acquire
                } else {
                    Phase::Compile
                }
            }
            Err(error) => {
                commands.entity(owner.0).insert(Failed(error.clone()));
            }
        }
        commands.entity(completion.entity).despawn();
    }
}

fn cancel(
    requests: Query<(Entity, &Caller, Option<&ChildOf>), With<Bootstrap>>,
    invocations: Query<(), With<Waiting>>,
    children: Query<(Entity, &Owner)>,
    mut commands: Commands,
) {
    for (entity, caller, parent) in &requests {
        if SignalPending::from(()).0.is_none()
            && parent.is_some_and(|parent| parent.parent() == caller.0)
            && invocations.contains(caller.0)
        {
            continue;
        };
        let signal = SignalPending::from(()).0.unwrap_or(15);
        commands.entity(entity).insert((
            Failed(Failure::interrupted(signal)),
            OperationState::Canceled,
        ));
        for (child, owner) in &children {
            if owner.0 == entity {
                commands.entity(child).insert(OperationState::Canceled);
            }
        }
    }
}

fn finish(
    requests: Query<(Entity, &Caller, Option<&Failed>, Option<&Complete>), With<Bootstrap>>,
    flights: Query<(&Owner, &Flight)>,
    children: Query<(Entity, &Owner)>,
    guards: Query<(), With<Guard>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, caller, failed, complete) in &requests {
        if failed.is_none() && complete.is_none() {
            continue;
        }
        if flights
            .iter()
            .any(|(owner, flight)| owner.0 == entity && FlightPending::from(flight).0)
        {
            continue;
        }
        if children
            .iter()
            .any(|(child, owner)| owner.0 == entity && guards.contains(child))
        {
            continue;
        }
        let mut child_exists = false;
        for (child, owner) in &children {
            if owner.0 == entity {
                commands.entity(child).despawn();
                child_exists = true;
            }
        }
        if child_exists {
            wake.0.wake_by_ref();
            continue;
        }
        if commands.get_entity(caller.0).is_err() {
            commands.entity(entity).despawn();
            wake.0.wake_by_ref();
            continue;
        };
        match failed {
            Some(failed) => {
                commands.entity(caller.0).insert((
                    FailedDiagnostic(failed.0.to_string()),
                    CliOutcome(Ok(failed.0.code() as u8)),
                ));
            }
            None => {
                commands.entity(caller.0).insert(Checked);
            }
        }
        commands.entity(caller.0).remove::<Waiting>();
        commands.entity(entity).despawn();
        wake.0.wake_by_ref();
    }
}
