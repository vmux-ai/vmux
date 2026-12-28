use std::env;
use std::ffi::OsStr;
use std::fs::Metadata;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Cwd, JobWake, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, CancelToken,
    JobSet, Lane,
};

use crate::debug::jobs::{Flight, FlightPending, Guard};
use crate::execution::Failure;
use crate::platform::{Host, SignalPending};
use crate::process_observation;
use crate::storage_runtime::jobs::{
    CanonicalPath, Canonicalize, Capture, DirectoryEntries, Done, Inspect, PathMetadata, Payload,
    ReadDirectory, Remove, ToolOutput,
};
use crate::{Attempt, Completion, Lease, Settings};
use jobs::Rename;

pub(crate) use state::Requested;
use state::{
    Candidate, Complete, Development, Enumerated, Failed, Io, IoBundle, Observation, Owner,
    PendingReset, Phase, PurposeKind, Received, Session, Store, Submitted, Suffix,
};

pub mod jobs;
mod state;
mod steps;

pub(crate) struct ResetPlugin;

impl bevy_app::Plugin for ResetPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
            BlockingTaskPlugin::<Outcome<Canonicalize, PathBuf>>::default(),
            BlockingTaskPlugin::<Outcome<ReadDirectory, Vec<(PathBuf, Metadata)>>>::default(),
            BlockingTaskPlugin::<Outcome<Capture, Output>>::default(),
            BlockingTaskPlugin::<Outcome<Remove, ()>>::default(),
            BlockingTaskPlugin::<Outcome<Rename, ()>>::default(),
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
            (DecideStep::Start, DecideStep::Apply, DecideStep::Wake)
                .chain()
                .in_set(Stage::Decide),
        )
        .add_observer(accept)
        .add_systems(PreUpdate, cancel)
        .add_systems(
            Update,
            (
                collect::<Inspect, Option<Metadata>, PathMetadata>,
                collect::<Canonicalize, PathBuf, CanonicalPath>,
                collect::<ReadDirectory, Vec<(PathBuf, Metadata)>, DirectoryEntries>,
                collect::<Capture, Output, ToolOutput>,
                collect::<Remove, (), Done>,
                collect::<Rename, (), Done>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (cancel, initialize).chain().in_set(DecideStep::Start),
        )
        .add_systems(Update, wake.in_set(DecideStep::Wake))
        .add_systems(
            Update,
            (
                submit::<Inspect, Option<Metadata>>,
                submit::<Canonicalize, PathBuf>,
                submit::<ReadDirectory, Vec<(PathBuf, Metadata)>>,
                submit::<Capture, Output>,
                submit::<Remove, ()>,
                submit::<Rename, ()>,
            )
                .in_set(Stage::Submit),
        )
        .add_systems(Update, finish.in_set(Stage::Finish));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DecideStep {
    Start,
    Apply,
    Wake,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Stage {
    Collect,
    Decide,
    Submit,
    Finish,
}

#[derive(Component, Clone, Copy)]
struct Purpose {
    kind: PurposeKind,
    entity: Option<Entity>,
}

impl Purpose {
    fn new(kind: PurposeKind) -> Self {
        Self { kind, entity: None }
    }

    fn targeted(kind: PurposeKind, entity: Entity) -> Self {
        Self {
            kind,
            entity: Some(entity),
        }
    }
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
    metadata: Query<
        'w,
        's,
        (
            Entity,
            &'static Owner,
            &'static Purpose,
            &'static PathMetadata,
        ),
    >,
    done: Query<'w, 's, (Entity, &'static Owner, &'static Purpose, &'static Done)>,
    entries: Query<
        'w,
        's,
        (
            Entity,
            &'static Owner,
            &'static Purpose,
            &'static DirectoryEntries,
        ),
    >,
    pending: Query<'w, 's, &'static Owner, (With<Io>, Without<Received>)>,
}

#[derive(SystemParam)]
struct Layout<'w, 's> {
    paths: Query<'w, 's, &'static Cwd>,
    files: Query<
        'w,
        's,
        (Entity, &'static Owner, &'static Cwd),
        (With<Candidate>, Without<Submitted>),
    >,
    sessions: Query<'w, 's, &'static Owner, With<Session>>,
    suffixes: Query<'w, 's, &'static Suffix>,
    development: Query<'w, 's, (), With<Development>>,
    enumerated: Query<'w, 's, (), With<Enumerated>>,
}

#[derive(SystemParam)]
struct Lifetimes<'w, 's> {
    rows: Query<'w, 's, (Entity, &'static Owner)>,
    flights: Query<'w, 's, (&'static Owner, &'static Flight)>,
    observations: Query<'w, 's, &'static Observation>,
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
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, owner, parent, submitted_parent, outcome, failed) in &results {
        if parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
            commands
                .entity(entity)
                .insert(OperationState::Canceled)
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
    requests: Query<&PendingReset, Without<Failed>>,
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
        let Ok(request) = requests.get(owner.0) else {
            continue;
        };
        let loan = loans.get(request.context).ok().map(|lease| lease.0.clone());
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(loan, Vec::new(), complete, wake.0.clone(), None));
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Process, move |cancel| Outcome::<J, V> {
            result: Payload::<V>::try_from((job, cancel)).map(|value| value.0),
            _guard: guard,
            _job: PhantomData,
        }) {
            commands.entity(entity).insert((
                Submitted,
                SubmittedParent(parent.parent()),
                flight,
                OperationState::Running,
            ));
        }
    }
}

fn accept(event: On<Requested>, existing: Query<(), With<PendingReset>>, mut commands: Commands) {
    if existing.contains(event.entity) {
        return;
    }
    commands.entity(event.entity).insert((
        PendingReset {
            context: event.context,
            attempt: event.attempt,
        },
        Phase::Select,
    ));
}

fn initialize(
    incoming: Query<(Entity, &PendingReset, &Phase), (Without<Cwd>, Without<Failed>)>,
    contexts: Query<&Settings>,
    mut commands: Commands,
) {
    for (entity, request, phase) in &incoming {
        if *phase != Phase::Select {
            continue;
        }
        let Ok(settings) = contexts.get(request.context) else {
            continue;
        };
        let development = settings
            .0
            .get("VMUX_BUILD_PROFILE")
            .unwrap_or(OsStr::new("dev"))
            == "dev";
        let base = if Host::IS_MACOS {
            match settings.0.required("HOME") {
                Ok(home) => PathBuf::from(home).join("Library/Application Support/Vmux"),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from_error(error)));
                    continue;
                }
            }
        } else {
            env::temp_dir().join("Vmux")
        };
        let path = settings
            .0
            .get("VMUX_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or(base);
        if development {
            commands.entity(entity).insert(Development);
        }
        commands.entity(entity).insert(Cwd(path));
    }
}

fn cancel(
    requests: Query<(Entity, &PendingReset, Option<&ChildOf>)>,
    owners: Query<(&Attempt, &ChildOf)>,
    states: Query<&OperationState>,
    io: Query<(Entity, &Owner), With<Io>>,
    mut commands: Commands,
) {
    for (entity, request, parent) in &requests {
        let valid = owners.get(entity).is_ok_and(|(attempt, actual_parent)| {
            attempt.0 == request.attempt
                && actual_parent.parent() == request.context
                && parent.is_some_and(|parent| parent.parent() == request.context)
        }) && states
            .get(request.context)
            .is_ok_and(|state| *state == OperationState::Running);
        if valid && SignalPending::from(()).0.is_none() {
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
}

fn wake(
    mut requests: Query<(Entity, &PendingReset, &mut Phase), (Without<Failed>, Without<Complete>)>,
    pending: Query<(&Owner, &OperationState), With<Io>>,
    observations: Query<&Observation>,
    facts: process_observation::Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, phase) in &mut requests {
        if *phase == Phase::Done {
            commands.entity(entity).insert(Complete);
            continue;
        }
        if observations
            .get(entity)
            .is_ok_and(|observation| !facts.drained(observation.0))
        {
            continue;
        }
        if !pending
            .iter()
            .any(|(owner, state)| owner.0 == entity && *state == OperationState::Running)
        {
            wake.0.wake_by_ref();
        }
    }
}

fn finish(
    requests: Query<
        (Entity, &PendingReset, Option<&ChildOf>, Option<&Failed>),
        Or<(With<Failed>, With<Complete>)>,
    >,
    lifetimes: Lifetimes,
    facts: process_observation::Facts,
    paths: Query<&Cwd>,
    wake: Res<JobWake>,
    mut completions: MessageWriter<Completion>,
    mut commands: Commands,
) {
    for (entity, request, _parent, failed) in &requests {
        if lifetimes
            .flights
            .iter()
            .any(|(owner, flight)| owner.0 == entity && FlightPending::from(flight).0)
        {
            continue;
        }
        if lifetimes
            .observations
            .get(entity)
            .is_ok_and(|observation| !facts.drained(observation.0))
        {
            continue;
        }
        let mut remaining = false;
        for (child, owner) in &lifetimes.rows {
            if owner.0 == entity {
                commands.entity(child).despawn();
                remaining = true;
            }
        }
        if remaining {
            commands.entity(entity).remove::<Observation>();
            wake.0.wake_by_ref();
            continue;
        }
        let result = if let Some(error) = failed {
            Err(error.0.clone())
        } else {
            if let Ok(path) = paths.get(entity) {
                println!("Layout reset: {}", path.0.display());
            }
            Ok(())
        };
        completions.write(Completion {
            entity,
            context: request.context,
            attempt: request.attempt,
            result,
        });
        commands.entity(entity).remove::<PendingReset>();
        wake.0.wake_by_ref();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    use vmux_ecs::OperationBundle;
    use vmux_ecs::cli::CliOutcome;

    use crate::repository::Checkout;

    struct Fixture {
        _directory: tempfile::TempDir,
        app: App,
        root: PathBuf,
        data: PathBuf,
        operation: Entity,
        step: Entity,
        _permit: crate::testing::Permit,
    }

    impl Fixture {
        fn new(profile: &str) -> Self {
            let permit = crate::testing::Permit::acquire();
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().canonicalize().unwrap();
            let data = root.join("data with spaces");
            fs::create_dir_all(root.join("bin")).unwrap();
            fs::create_dir(&data).unwrap();
            for (name, body) in [
                ("ps", "printf '12 vmux_desktop\\n'"),
                ("id", "printf '501\\n'"),
                ("lsof", "exec /bin/cat opened"),
                ("date", "printf '20261115-123456\\n'"),
            ] {
                let path = root.join("bin").join(name);
                fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            fs::write(root.join("opened"), "p12\nn/unrelated\n").unwrap();
            let mut environment = crate::environment::Environment::current();
            environment.set(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join("bin").display()),
            );
            environment.set("VMUX_DATA_DIR", data.as_os_str());
            environment.set("VMUX_BUILD_PROFILE", profile);
            let policy = crate::policy::Policy::configured(&environment).unwrap();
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
                    OperationBundle::named("dx.reset.fixture").running(),
                    Checkout {
                        root: root.clone(),
                        target: root.join("target"),
                        build_target: None,
                    },
                    Settings(environment),
                    crate::storage::Storage::new(policy),
                ))
                .id();
            let step = app
                .world_mut()
                .spawn((
                    ChildOf(operation),
                    Attempt(1),
                    OperationState::Pending,
                    crate::steps::ResetLayoutStep,
                ))
                .id();
            Self {
                _permit: permit,
                _directory: directory,
                app,
                root,
                data,
                operation,
                step,
            }
        }

        fn write(&self, path: &str, value: &str) -> PathBuf {
            let path = self.data.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, value).unwrap();
            path
        }

        fn run(&mut self) -> u8 {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                self.app.update();
                if let Some(CliOutcome(Ok(code))) =
                    self.app.world().get::<CliOutcome>(self.operation)
                {
                    return *code;
                }
                assert!(
                    Instant::now() < deadline,
                    "layout reset did not finish: phase {:?}, request {}, failed {}, step state {:?}",
                    self.app.world().get::<Phase>(self.step),
                    self.app.world().get::<PendingReset>(self.step).is_some(),
                    self.app.world().get::<Failed>(self.step).is_some(),
                    self.app.world().get::<OperationState>(self.step)
                );
                std::thread::park_timeout(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn development_reset_removes_layout_and_logs_but_keeps_other_data_and_external_profiles() {
        let mut fixture = Fixture::new("dev");
        fixture.write("store.ron", "layout");
        fixture.write("store.version", "version");
        fixture.write("logs/application.log", "diagnostics");
        fixture.write("profiles/one/session.ron", "session");
        fixture.write("profiles/one/credentials", "secret");
        let outside = fixture.root.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("session.ron"), "external session").unwrap();
        std::os::unix::fs::symlink(&outside, fixture.data.join("profiles/external")).unwrap();
        assert_eq!(fixture.run(), 0);
        assert!(!fixture.data.join("store.ron").exists());
        assert!(!fixture.data.join("store.version").exists());
        assert!(!fixture.data.join("logs").exists());
        assert!(!fixture.data.join("profiles/one/session.ron").exists());
        assert_eq!(
            fs::read_to_string(fixture.data.join("profiles/one/credentials")).unwrap(),
            "secret"
        );
        assert_eq!(
            fs::read_to_string(outside.join("session.ron")).unwrap(),
            "external session"
        );
    }

    #[test]
    fn nondevelopment_reset_preserves_layout_backups_and_logs() {
        let mut fixture = Fixture::new("local");
        fixture.write("store.ron", "previous layout");
        fixture.write("store.version", "previous version");
        fixture.write("logs/application.log", "diagnostics");
        fixture.write("profiles/one/session.ron", "session");
        assert_eq!(fixture.run(), 0);
        assert_eq!(
            fs::read_to_string(fixture.data.join("store.ron.cleanup-20261115-123456")).unwrap(),
            "previous layout"
        );
        assert_eq!(
            fs::read_to_string(fixture.data.join("store.version.cleanup-20261115-123456")).unwrap(),
            "previous version"
        );
        assert_eq!(
            fs::read_to_string(fixture.data.join("logs/application.log")).unwrap(),
            "diagnostics"
        );
        assert!(!fixture.data.join("store.ron").exists());
        assert!(!fixture.data.join("profiles/one/session.ron").exists());
    }

    #[test]
    fn running_profile_refuses_reset_before_any_file_mutation() {
        let mut fixture = Fixture::new("dev");
        fixture.write("store.ron", "layout");
        fixture.write("logs/application.log", "diagnostics");
        fs::write(
            fixture.root.join("opened"),
            format!("p12\nn{}\n", fixture.data.display()),
        )
        .unwrap();
        assert_ne!(fixture.run(), 0);
        assert_eq!(
            fs::read_to_string(fixture.data.join("store.ron")).unwrap(),
            "layout"
        );
        assert_eq!(
            fs::read_to_string(fixture.data.join("logs/application.log")).unwrap(),
            "diagnostics"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn development_reset_without_data_dir_targets_shared_vmux_root() {
        let mut fixture = Fixture::new("dev");
        let fake_home = fixture.root.join("home");
        let shared = fake_home.join("Library/Application Support/Vmux");
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join("store.ron"), "shared layout").unwrap();
        let mut settings = fixture
            .app
            .world_mut()
            .get_mut::<Settings>(fixture.operation)
            .unwrap();
        settings.0.remove("VMUX_DATA_DIR");
        settings.0.set("HOME", fake_home.as_os_str());
        assert_eq!(fixture.run(), 0);
        assert!(!shared.join("store.ron").exists());
    }
}
