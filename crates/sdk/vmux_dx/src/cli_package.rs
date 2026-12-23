use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::{Operation, OperationState, Ready};
use vmux_job::JobSet;

use crate::debug::jobs::{Flight, PendingFlight};
use crate::execution::Failure;
use crate::platform::{DxPlatform, Host};
use crate::publication;
use crate::storage_runtime::jobs::{Capture, Done, FileBytes, ReadFile, StorageJob, ToolOutput};
use crate::tooling::jobs::CreateDirectory;
use crate::{Attempt, Completion};
use jobs::{CreateTemporary, Directory, ReadArchive, WriteArchive};

mod bundle;
mod io;
pub(crate) mod jobs;
mod stage;

pub(crate) struct CliPackagePlugin;

impl bevy_app::Plugin for CliPackagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            io::IoPlugin::<Capture>::default(),
            io::IoPlugin::<ReadFile>::default(),
            io::IoPlugin::<CreateDirectory>::default(),
            io::IoPlugin::<CreateTemporary>::default(),
            io::IoPlugin::<WriteArchive>::default(),
            io::IoPlugin::<ReadArchive>::default(),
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
pub(super) struct Witness {
    pub(super) owner: Entity,
    pub(super) context: Entity,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct Drains<'w, 's> {
    witnesses: Query<'w, 's, &'static Witness>,
}

impl Drains<'_, '_> {
    pub(crate) fn pending(&self, context: Entity) -> bool {
        self.witnesses
            .iter()
            .any(|witness| witness.context == context)
    }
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

pub(super) type Requests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Scope, &'static mut Phase),
    (Without<Failed>, Without<Complete>),
>;
pub(super) type Packages<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Scope, &'static Package, &'static mut Phase),
    (Without<Failed>, Without<Complete>),
>;
pub(super) type Replies<'w, 's, T> =
    Query<'w, 's, (Entity, &'static Owner, &'static Io, &'static T), With<Received>>;

pub(super) type Pending<'w, 's> = Query<'w, 's, &'static Owner, (With<Io>, Without<Received>)>;
type Closing<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Scope,
        Option<&'static Failed>,
        Option<&'static Published>,
    ),
    Or<(With<Failed>, With<Complete>)>,
>;

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Writer<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
}

impl Writer<'_, '_> {
    pub(super) fn fail(&mut self, entity: Entity, failure: Failure) {
        self.commands.entity(entity).insert(Failed(failure));
    }

    pub(super) fn request<J: StorageJob>(&mut self, root: Entity, purpose: Purpose, job: J) {
        self.commands.spawn((
            Io { purpose },
            Owner(root),
            job,
            Operation::bundle("dx.cli-package.io").unwrap(),
            ChildOf(root),
        ));
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Receipts<'w, 's> {
    pub(super) bytes: Replies<'w, 's, FileBytes>,
    pub(super) outputs: Replies<'w, 's, ToolOutput>,
    pub(super) done: Replies<'w, 's, Done>,
    pub(super) temporary: Replies<'w, 's, Directory>,
    pub(super) pending: Pending<'w, 's>,
}

pub(super) type ArtifactsStaging<'w, 's> = Query<'w, 's, &'static Directory>;

pub(super) type ArtifactsNames<'w, 's> = Query<'w, 's, &'static Name>;

pub(super) type ArtifactsPublished<'w, 's> = Query<'w, 's, &'static Published>;

pub(super) type ArtifactsResults<'w, 's> =
    Query<'w, 's, (Has<Ready>, Option<&'static publication::Failed>), With<publication::Drained>>;

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Artifacts<'w, 's> {
    pub(super) staging: ArtifactsStaging<'w, 's>,
    pub(super) names: ArtifactsNames<'w, 's>,
    pub(super) published: ArtifactsPublished<'w, 's>,
    pub(super) results: ArtifactsResults<'w, 's>,
}

type LifetimesFlights<'w, 's> = Query<'w, 's, (&'static Owner, &'static Flight)>;

type LifetimesRows<'w, 's> = Query<'w, 's, (Entity, &'static Owner)>;

type LifetimesPublications<'w, 's> = Query<'w, 's, (), With<publication::Drained>>;

type LifetimesDestinations<'w, 's> =
    Query<'w, 's, (&'static ChildOf, &'static publication::Destination), With<Ready>>;

#[derive(bevy_ecs::system::SystemParam)]
struct Lifetimes<'w, 's> {
    flights: LifetimesFlights<'w, 's>,
    rows: LifetimesRows<'w, 's>,
    publications: LifetimesPublications<'w, 's>,
    destinations: LifetimesDestinations<'w, 's>,
}

type WakeRequests<'w, 's> =
    Query<'w, 's, Entity, (With<Scope>, Without<Failed>, Without<Complete>)>;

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
        if Host::signal_pending().is_none()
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
            Host::signal_pending().unwrap_or(15),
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
    completed: Query<(), With<crate::Completed>>,
    states: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, witness, flight) in &witnesses {
        if (flight).pending() {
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
                    .insert(crate::Retirement(Failure::message(
                        "Standalone CLI operation owner disappeared",
                    )));
            }
            if let Ok(mut owner) = commands.get_entity(witness.owner) {
                owner
                    .remove::<crate::Running>()
                    .insert((crate::Completed, OperationState::Failed));
            }
        }
        commands.entity(entity).despawn();
    }
}

fn wake(
    requests: WakeRequests,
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
    requests: Closing,
    lifetimes: Lifetimes,
    wake: Res<JobWake>,
    mut completions: MessageWriter<Completion>,
    mut commands: Commands,
) {
    for (entity, scope, error, published) in &requests {
        if lifetimes
            .flights
            .iter()
            .any(|(owner, flight)| owner.0 == entity && (flight).pending())
        {
            continue;
        }
        if published.is_some_and(|published| !lifetimes.publications.contains(published.0)) {
            continue;
        }
        let mut artifacts = Vec::new();
        if let Some(published) = published {
            for (parent, destination) in &lifetimes.destinations {
                if parent.parent() == published.0 {
                    artifacts.push(destination.0.clone());
                }
            }
        }
        let mut remaining = false;
        for (child, owner) in &lifetimes.rows {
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
                        crate::Artifact(path),
                        Ready,
                        crate::Completed,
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
    use vmux_ecs::cli::CliResult;

    use crate::Settings;
    use crate::repository::Checkout;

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
        let environment = crate::environment::Environment::current();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_feature::RegistryPlugin,
            crate::DxPlugin,
        ));
        let context = app
            .world_mut()
            .spawn((
                crate::Accepted,
                Operation::bundle("dx.cli.fixture").unwrap().running(),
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
            Operation::bundle("dx.cli-package.io").unwrap(),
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
            if app.world().get::<CliResult>(context).is_some() {
                break;
            };
            assert!(
                Instant::now() < deadline,
                "compile cancellation did not drain"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(
            app.world().get::<CliResult>(context),
            Some(CliResult(Err(_)))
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
            crate::DxPlugin,
        ));
        let operation = app
            .world_mut()
            .spawn((
                crate::Accepted,
                Operation::bundle("dx.cli-release.fixture")
                    .unwrap()
                    .running(),
                Checkout {
                    root,
                    target,
                    build_target: None,
                },
                Settings(crate::environment::Environment::current()),
                crate::storage::Storage::new(crate::policy::Policy::environment().unwrap()),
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
            if let Some(CliResult(Ok(code))) = app.world().get::<CliResult>(operation) {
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
