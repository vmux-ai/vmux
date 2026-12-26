use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::{OperationBundle, OperationState, Ready};
use vmux_job::JobSet;

use crate::publication;
use crate::storage::cli_jobs::Directory;
use vmux_dx::debug::jobs::{Flight, FlightPending};
use vmux_dx::execution::Failure;
use vmux_dx::storage_runtime::jobs::{Done, FileBytes, ToolOutput};
use vmux_dx::{Attempt, Completion};

mod bundle;
mod io;
mod stage;

pub(crate) struct CliPackagePlugin;

impl bevy_app::Plugin for CliPackagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            io::CliPackageIoPlugin,
            stage::StagePlugin,
            bundle::BundlePlugin,
        ))
        .configure_sets(
            Update,
            (Stage::Collect, Stage::Decide, Stage::Submit, Stage::Finish)
                .chain()
                .in_set(JobSet::Apply)
                .after(vmux_dx::Stage::Execute),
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
        .add_systems(Update, cancel.in_set(DecideStep::Start))
        .add_systems(Update, (forget, wake).chain().in_set(DecideStep::End))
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

#[derive(EntityEvent)]
pub(crate) struct Requested<T: Component> {
    pub entity: Entity,
    pub context: Entity,
    pub attempt: u64,
    pub input: T,
}

#[derive(Component, Clone)]
pub(crate) struct Compile;

#[derive(Component, Clone)]
pub(crate) struct Package {
    pub preview: bool,
}

#[derive(Component)]
#[require(Phase)]
pub(super) struct Scope {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Start,
    Compiling,
    Version,
    Probe,
    Directory,
    Temporary,
    SignBinary,
    Archive,
    SignArchive,
    Verify,
    Publication,
    Done,
}

#[derive(Component)]
pub(super) struct Version(pub(super) String);

#[derive(Component)]
pub(super) struct Published(pub(super) Entity);

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Complete;

#[derive(Component)]
pub(super) struct Io {
    pub(super) purpose: Purpose,
}

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct AcceptedIo {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}

#[derive(Component)]
pub(crate) struct Witness {
    pub(super) owner: Entity,
    pub(crate) context: Entity,
}

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Clone, Copy, Default)]
pub(super) enum Purpose {
    #[default]
    Compile,
    Version,
    Probe,
    Directory,
    Temporary,
    Binary,
    Archive,
    Signature,
    ArchiveBytes,
    SignatureBytes,
}

#[derive(Bundle)]
pub(super) struct IoBundle<J: Component> {
    io: Io,
    owner: Owner,
    job: J,
    operation: OperationBundle,
    parent: ChildOf,
}

impl<J: Component> From<(Entity, Purpose, J)> for IoBundle<J> {
    fn from((root, purpose, job): (Entity, Purpose, J)) -> Self {
        Self {
            io: Io { purpose },
            owner: Owner(root),
            job,
            operation: OperationBundle::named("dx.cli-package.io"),
            parent: ChildOf(root),
        }
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Receipts<'w, 's> {
    pub(super) bytes:
        Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static FileBytes), With<Received>>,
    pub(super) outputs:
        Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static ToolOutput), With<Received>>,
    pub(super) done:
        Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static Done), With<Received>>,
    pub(super) temporary:
        Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static Directory), With<Received>>,
    pub(super) pending: Query<'w, 's, &'static Owner, (With<Io>, Without<Received>)>,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Artifacts<'w, 's> {
    pub(super) staging: Query<'w, 's, &'static Directory>,
    pub(super) names: Query<'w, 's, &'static Name>,
    pub(super) published: Query<'w, 's, &'static Published>,
    pub(super) results: Query<
        'w,
        's,
        (Has<Ready>, Option<&'static publication::Failed>),
        With<publication::Drained>,
    >,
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
        if vmux_dx::platform::SignalPending::from(()).0.is_none()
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
            vmux_dx::platform::SignalPending::from(()).0.unwrap_or(15),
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
    completed: Query<(), With<vmux_dx::Completed>>,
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
                    .insert(vmux_dx::Retirement(Failure::message(
                        "Standalone CLI operation owner disappeared",
                    )));
            }
            if let Ok(mut owner) = commands.get_entity(witness.owner) {
                owner
                    .remove::<vmux_dx::Running>()
                    .insert((vmux_dx::Completed, OperationState::Failed));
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
                        vmux_dx::Artifact(path),
                        Ready,
                        vmux_dx::Completed,
                        vmux_ecs::CreatedAt::now(),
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
    use vmux_ecs::cli::CliOutcome;

    use vmux_dx::Settings;
    use vmux_dx::repository::Checkout;
    use vmux_dx::storage_runtime::jobs::Capture;

    #[test]
    fn deleting_a_cli_compile_owner_waits_for_its_native_worker_to_exit() {
        let _permit = crate::testing::Permit::acquire();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let worker = root.join("worker");
        fs::write(
            &worker,
            "#!/bin/sh\nprintf '%s' \"$$\" > pid.pending && mv pid.pending pid\nexec sleep 60\n",
        )
        .unwrap();
        fs::set_permissions(&worker, fs::Permissions::from_mode(0o755)).unwrap();
        let environment = vmux_dx::environment::Environment::current();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_feature::RegistryPlugin,
            vmux_dx::DxPlugin,
            crate::PackageWorkflowPlugin,
        ));
        let context = app
            .world_mut()
            .spawn((
                vmux_dx::Accepted,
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
                vmux_dx::Running,
                vmux_dx::Started {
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
        let _permit = crate::testing::Permit::acquire();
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
            vmux_dx::DxPlugin,
            crate::PackageWorkflowPlugin,
        ));
        let environment = vmux_dx::environment::Environment::current();
        let operation = app
            .world_mut()
            .spawn((
                vmux_dx::Accepted,
                OperationBundle::named("dx.cli-release.fixture").running(),
                Checkout {
                    root,
                    target,
                    build_target: None,
                },
                vmux_dx::storage::Storage::new(
                    vmux_dx::policy::Policy::configured(&environment).unwrap(),
                ),
                Settings(environment),
            ))
            .id();
        app.world_mut().spawn((
            ChildOf(operation),
            Attempt(1),
            OperationState::Pending,
            vmux_dx::steps::CliPackageStep(false),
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
