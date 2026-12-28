use std::marker::PhantomData;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{CreatedAt, JobWake, OperationState, Ready};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken,
    JobSet, Lane,
};

use crate::debug::jobs::{Flight, FlightPending, Guard};
use crate::execution::Failure;
use crate::package::publication;
use crate::package::storage::Payload;
use crate::package::storage::cli_jobs::{
    Bytes, CreateTemporary, Directory, ReadArchive, WriteArchive,
};
use crate::platform::SignalPending;
use crate::storage_runtime::jobs::{Capture, Done, FileBytes, ReadFile, ToolOutput};
use crate::temporary::Temporary;
use crate::tooling::jobs::CreateDirectory;
use crate::{Artifact, Attempt, Completed, Completion, Lease, PendingDrain, Retirement, Running};

use state::{
    AcceptedIo, Complete, Failed, Io, IoBundle, Owner, Phase, Published, Purpose, Received, Scope,
    Submitted, Version,
};
pub(crate) use state::{Compile, Package, Requested, Witness};

mod bundle;
mod stage;
mod state;

pub(crate) struct CliPackagePlugin;

impl bevy_app::Plugin for CliPackagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
            BlockingTaskPlugin::<Outcome<ReadFile, Vec<u8>>>::default(),
            BlockingTaskPlugin::<Outcome<CreateDirectory, ()>>::default(),
            BlockingTaskPlugin::<Outcome<CreateTemporary, Arc<Temporary>>>::default(),
            BlockingTaskPlugin::<Outcome<WriteArchive, ()>>::default(),
            BlockingTaskPlugin::<Outcome<ReadArchive, Vec<u8>>>::default(),
            stage::StagePlugin,
            bundle::BundlePlugin,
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
            (
                DecideStep::Start,
                DecideStep::Stage,
                DecideStep::Bundle,
                DecideStep::End,
            )
                .chain()
                .in_set(Stage::Decide),
        )
        .add_observer(accept::<Compile>)
        .add_observer(accept::<Package>)
        .add_systems(PreUpdate, cancel)
        .add_systems(
            Update,
            (
                collect::<Capture, Output, ToolOutput>,
                collect::<ReadFile, Vec<u8>, FileBytes>,
                collect::<CreateDirectory, (), Done>,
                collect::<CreateTemporary, Arc<Temporary>, Directory>,
                collect::<WriteArchive, (), Done>,
                collect::<ReadArchive, Vec<u8>, Bytes>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(Update, cancel.in_set(DecideStep::Start))
        .add_systems(Update, (forget, wake).chain().in_set(DecideStep::End))
        .add_systems(
            Update,
            (
                submit::<Capture, Output>,
                submit::<ReadFile, Vec<u8>>,
                submit::<CreateDirectory, ()>,
                submit::<CreateTemporary, Arc<Temporary>>,
                submit::<WriteArchive, ()>,
                submit::<ReadArchive, Vec<u8>>,
            )
                .in_set(Stage::Submit),
        )
        .add_systems(Update, finish.in_set(Stage::Finish));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DecideStep {
    Start,
    Stage,
    Bundle,
    End,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Stage {
    Collect,
    Decide,
    Submit,
    Finish,
}

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
}

#[derive(SystemParam)]
struct Receipts<'w, 's> {
    bytes: Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static FileBytes), With<Received>>,
    outputs:
        Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static ToolOutput), With<Received>>,
    done: Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static Done), With<Received>>,
    temporary:
        Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static Directory), With<Received>>,
    pending: Query<'w, 's, &'static Owner, (With<Io>, Without<Received>)>,
}

#[derive(SystemParam)]
struct Artifacts<'w, 's> {
    staging: Query<'w, 's, &'static Directory>,
    names: Query<'w, 's, &'static Name>,
    published: Query<'w, 's, &'static Published>,
    results: Query<
        'w,
        's,
        (Has<Ready>, Option<&'static publication::Failed>),
        With<publication::Drained>,
    >,
}

fn collect<J, V, D>(
    results: Query<
        (
            Entity,
            &Owner,
            &ChildOf,
            &SubmittedParent,
            Option<&Outcome<J, V>>,
            Option<&BlockingTaskFailed<Outcome<J, V>>>,
        ),
        (
            Or<(With<Outcome<J, V>>, With<BlockingTaskFailed<Outcome<J, V>>>)>,
            Without<Received>,
        ),
    >,
    accepted: Query<&AcceptedIo>,
    scopes: Query<&Scope>,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, owner, parent, submitted_parent, outcome, failed) in &results {
        let current = accepted.get(entity).is_ok_and(|input| {
            scopes
                .get(owner.0)
                .is_ok_and(|scope| scope.context == input.context && scope.attempt == input.attempt)
        });
        if !current || parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
            commands
                .entity(entity)
                .insert(Received)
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
        (Entity, &Owner, &ChildOf, &J),
        (
            With<Io>,
            Without<Submitted>,
            Without<BlockingTaskRunning<Outcome<J, V>>>,
        ),
    >,
    scopes: Query<&Scope, Without<Failed>>,
    staging: Query<&Directory>,
    loans: Query<&Lease>,
    wake: Res<JobWake>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) where
    J: Component + Clone,
    V: Send + Sync + 'static,
    Payload<V>: TryFrom<(J, CancelToken), Error = Failure>,
{
    for (entity, owner, parent, job) in &pending {
        let Ok(scope) = scopes.get(owner.0) else {
            continue;
        };
        let loan = loans.get(scope.context).ok().map(|lease| lease.0.clone());
        let temporary = staging
            .get(owner.0)
            .ok()
            .map(|directory| directory.0.clone());
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(
            loan,
            temporary.into_iter().collect(),
            complete,
            wake.0.clone(),
            None,
        ));
        let job = job.clone();
        if !submit.spawn_with_cancel(entity, Lane::Process, move |cancel| Outcome::<J, V> {
            result: Payload::<V>::try_from((job, cancel)).map(|value| value.0),
            _guard: guard,
            _job: PhantomData,
        }) {
            continue;
        }
        commands.spawn((
            Witness {
                owner: owner.0,
                context: scope.context,
            },
            PendingDrain {
                context: scope.context,
            },
            flight.clone(),
            Name::new("Standalone CLI native IO"),
            CreatedAt::now(),
        ));
        commands.entity(entity).insert((
            Submitted,
            SubmittedParent(parent.parent()),
            AcceptedIo {
                context: scope.context,
                attempt: scope.attempt,
            },
            flight,
            OperationState::Running,
        ));
    }
}

fn accept<T: Component + Clone>(
    event: On<Requested<T>>,
    existing: Query<(), With<Scope>>,
    mut commands: Commands,
) {
    if existing.contains(event.entity) {
        return;
    }
    commands.entity(event.entity).insert((
        Scope {
            context: event.context,
            attempt: event.attempt,
        },
        Phase::Start,
        event.input.clone(),
    ));
}

fn cancel(
    requests: Query<(Entity, &Scope, Option<&ChildOf>)>,
    owners: Query<&Attempt>,
    states: Query<&OperationState>,
    io: Query<(Entity, &Owner), With<Io>>,
    mut commands: Commands,
) {
    for (entity, scope, parent) in &requests {
        if SignalPending::from(()).0.is_none()
            && parent.is_some_and(|parent| parent.parent() == scope.context)
            && owners
                .get(entity)
                .is_ok_and(|attempt| attempt.0 == scope.attempt)
            && states
                .get(scope.context)
                .is_ok_and(|state| *state == OperationState::Running)
        {
            continue;
        }
        commands.entity(entity).insert(Failed(Failure::interrupted(
            SignalPending::from(()).0.unwrap_or(15),
        )));
        for (child, owner) in &io {
            if owner.0 == entity {
                commands.entity(child).insert(OperationState::Canceled);
            }
        }
    }
    for (entity, owner) in &io {
        if !requests.contains(owner.0) {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn forget(
    witnesses: Query<(Entity, &Witness, &Flight)>,
    scopes: Query<(), With<Scope>>,
    completed: Query<(), With<Completed>>,
    states: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, witness, flight) in &witnesses {
        if FlightPending::from(flight).0 {
            continue;
        };
        if !scopes.contains(witness.owner) && !completed.contains(witness.owner) {
            if let Ok(state) = states.get(witness.context) {
                if *state != OperationState::Canceled {
                    commands
                        .entity(witness.context)
                        .insert(OperationState::Failed);
                }
                commands
                    .entity(witness.context)
                    .insert(Retirement(Failure::message(
                        "Standalone CLI operation owner disappeared",
                    )));
            }
            if let Ok(mut owner) = commands.get_entity(witness.owner) {
                owner
                    .remove::<Running>()
                    .insert((Completed, OperationState::Failed));
            }
        }
        commands.entity(entity).despawn();
    }
}

fn wake(
    requests: Query<Entity, (With<Scope>, Without<Failed>, Without<Complete>)>,
    published: Query<&Published>,
    io: Query<(&Owner, &OperationState), With<Io>>,
    wake: Res<JobWake>,
) {
    for entity in &requests {
        if published.contains(entity) {
            continue;
        }
        if !io
            .iter()
            .any(|(owner, state)| owner.0 == entity && *state == OperationState::Running)
        {
            wake.0.wake_by_ref();
        }
    }
}

fn finish(
    requests: Query<
        (Entity, &Scope, Option<&Failed>, Option<&Published>),
        Or<(With<Failed>, With<Complete>)>,
    >,
    flights: Query<(&Owner, &Flight)>,
    rows: Query<(Entity, &Owner)>,
    publications: Query<(), With<publication::Drained>>,
    destinations: Query<(&ChildOf, &publication::Destination), With<Ready>>,
    wake: Res<JobWake>,
    mut completions: MessageWriter<Completion>,
    mut commands: Commands,
) {
    for (entity, scope, error, published) in &requests {
        if flights
            .iter()
            .any(|(owner, flight)| owner.0 == entity && FlightPending::from(flight).0)
        {
            continue;
        }
        if published.is_some_and(|published| !publications.contains(published.0)) {
            continue;
        }
        let mut artifacts = Vec::new();
        if let Some(published) = published {
            for (parent, destination) in &destinations {
                if parent.parent() == published.0 {
                    artifacts.push(destination.0.clone());
                }
            }
        }
        let mut remaining = false;
        for (child, owner) in &rows {
            if owner.0 == entity {
                commands.entity(child).despawn();
                remaining = true;
            }
        }
        if remaining {
            if error.is_none() {
                for path in artifacts {
                    commands.spawn((
                        Name::new(path.display().to_string()),
                        Artifact(path),
                        Ready,
                        Completed,
                        CreatedAt::now(),
                        ChildOf(scope.context),
                    ));
                }
            }
            commands.entity(entity).remove::<Published>();
            wake.0.wake_by_ref();
            continue;
        }
        let result = match error {
            Some(error) => Err(error.0.clone()),
            None => Ok(()),
        };
        completions.write(Completion {
            entity,
            context: scope.context,
            attempt: scope.attempt,
            result,
        });
        commands.entity(entity).remove::<Scope>();
        wake.0.wake_by_ref();
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    use vmux_ecs::OperationBundle;
    use vmux_ecs::cli::CliOutcome;

    use crate::Settings;
    use crate::repository::Checkout;
    use crate::storage_runtime::jobs::Capture;

    #[test]
    fn deleting_a_cli_compile_owner_waits_for_its_native_worker_to_exit() {
        let _permit = crate::package::testing::Permit::acquire();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let worker = root.join("worker");
        fs::write(
            &worker,
            "#!/bin/sh\nprintf '%s' \"$$\" > pid.pending && mv pid.pending pid\nexec sleep 60\n",
        )
        .unwrap();
        fs::set_permissions(&worker, fs::Permissions::from_mode(0o755)).unwrap();
        let environment = crate::environment::Environment::current();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_feature::RegistryPlugin,
            crate::DxPlugin,
            crate::package::PackageWorkflowPlugin,
        ));
        let context = app
            .world_mut()
            .spawn((
                crate::Accepted,
                OperationBundle::named("dx.cli.fixture").running(),
                Settings(environment.clone()),
                Checkout {
                    root: root.clone(),
                    target: root.join("target"),
                    build_target: None,
                },
            ))
            .id();
        let step = app
            .world_mut()
            .spawn((
                Scope {
                    context,
                    attempt: 1,
                },
                Compile,
                Phase::Compiling,
                Attempt(1),
                crate::Running,
                crate::Started {
                    context,
                    attempt: 1,
                },
                ChildOf(context),
            ))
            .id();
        app.world_mut().spawn((
            Io {
                purpose: Purpose::Compile,
            },
            Owner(step),
            Capture {
                environment,
                directory: root.clone(),
                program: worker.into_os_string(),
                arguments: Vec::new(),
            },
            OperationBundle::named("dx.cli-package.io"),
            ChildOf(step),
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !root.join("pid").exists() {
            app.update();
            assert!(Instant::now() < deadline, "compile worker did not start");
            std::thread::sleep(Duration::from_millis(5));
        }
        let pid: i32 = fs::read_to_string(root.join("pid"))
            .unwrap()
            .parse()
            .unwrap();
        app.world_mut().entity_mut(step).despawn();
        loop {
            app.update();
            if app.world().get::<CliOutcome>(context).is_some() {
                break;
            };
            assert!(
                Instant::now() < deadline,
                "compile cancellation did not drain"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            app.world().get::<CliOutcome>(context),
            Some(CliOutcome(Err(_)))
        ));
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0);
    }

    #[test]
    fn wrong_release_binary_version_preserves_published_artifacts() {
        let _permit = crate::package::testing::Permit::acquire();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let target = root.join("target");
        fs::create_dir_all(target.join("aarch64-apple-darwin/release")).unwrap();
        fs::create_dir_all(target.join("release")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[workspace.package]\nversion = '9.0.0'\n",
        )
        .unwrap();
        let binary = target.join("aarch64-apple-darwin/release/vmux");
        fs::write(&binary, "#!/bin/sh\nprintf 'vmux 8.0.0\\n'\n").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        let archive = target.join("release/vmux-cli-v9.0.0-aarch64-apple-darwin.tar.gz");
        fs::write(&archive, "previous release").unwrap();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_feature::RegistryPlugin,
            crate::DxPlugin,
            crate::package::PackageWorkflowPlugin,
        ));
        let environment = crate::environment::Environment::current();
        let operation = app
            .world_mut()
            .spawn((
                crate::Accepted,
                OperationBundle::named("dx.cli-release.fixture").running(),
                Checkout {
                    root,
                    target,
                    build_target: None,
                },
                crate::storage::Storage::new(
                    crate::policy::Policy::configured(&environment).unwrap(),
                ),
                Settings(environment),
            ))
            .id();
        app.world_mut().spawn((
            ChildOf(operation),
            Attempt(1),
            OperationState::Pending,
            crate::steps::CliPackageStep(false),
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if let Some(CliOutcome(Ok(code))) = app.world().get::<CliOutcome>(operation) {
                assert_ne!(*code, 0);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "CLI package refusal did not finish"
            );
            std::thread::park_timeout(Duration::from_millis(1));
        }
        assert_eq!(fs::read_to_string(archive).unwrap(), "previous release");
    }
}
