use std::ffi::OsStr;
use std::path::PathBuf;

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::{Cwd, Operation, OperationState};
use vmux_job::JobSet;

use crate::driver::debug::Flight;
use crate::driver::reset::Rename;
use crate::driver::storage::{
    Canonicalize, Capture, DirectoryEntries, Done, Inspect, PathMetadata, ReadDirectory, Remove,
    StorageJob,
};
use crate::execution::Failure;
use crate::process_observation;
use crate::signals::Signals;
use crate::{Attempt, Completion, Settings};

mod io;
mod steps;

pub(crate) struct ResetPlugin;

impl bevy_app::Plugin for ResetPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            io::IoPlugin::<Inspect>::default(),
            io::IoPlugin::<Canonicalize>::default(),
            io::IoPlugin::<ReadDirectory>::default(),
            io::IoPlugin::<Capture>::default(),
            io::IoPlugin::<Remove>::default(),
            io::IoPlugin::<Rename>::default(),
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
            (cancel, initialize).chain().in_set(DecideStep::Start),
        )
        .add_systems(Update, wake.in_set(DecideStep::Wake))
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

#[derive(EntityEvent)]
pub(crate) struct Requested {
    pub entity: Entity,
    pub context: Entity,
    pub attempt: u64,
}

#[derive(Component)]
#[require(Phase)]
pub(super) struct Request {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Phase {
    #[default]
    Select,
    Inspect,
    Canonical,
    Observe,
    Timestamp,
    Stores,
    Sessions,
    Logs,
    Done,
}

#[derive(Component)]
pub(super) struct Development;

#[derive(Component)]
pub(super) struct Suffix(pub(super) String);

#[derive(Component)]
pub(super) struct Observation(pub(super) Entity);

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct Io;

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
pub(super) struct Failed(pub(super) Failure);

#[derive(Component)]
pub(super) struct Complete;

#[derive(Component)]
pub(super) struct Enumerated;

#[derive(Component)]
pub(super) struct Store;

#[derive(Component)]
pub(super) struct Session;

#[derive(Component)]
pub(super) struct Candidate;

#[derive(Component, Clone, Copy)]
pub(super) struct Purpose {
    kind: PurposeKind,
    entity: Option<Entity>,
}

impl Purpose {
    pub(super) fn new(kind: PurposeKind) -> Self {
        Self { kind, entity: None }
    }

    pub(super) fn targeted(kind: PurposeKind, entity: Entity) -> Self {
        Self {
            kind,
            entity: Some(entity),
        }
    }

    pub(super) fn target(&self, kind: PurposeKind) -> Option<&Entity> {
        if self.kind != kind {
            return None;
        }
        self.entity.as_ref()
    }

    pub(super) fn is(&self, kind: PurposeKind) -> bool {
        self.kind == kind && self.entity.is_none()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PurposeKind {
    Root,
    Store,
    Profiles,
    Session,
    Logs,
}

pub(super) type Requests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Request, &'static mut Phase),
    (Without<Failed>, Without<Complete>),
>;
type Owners<'w, 's> = Query<'w, 's, (&'static Attempt, &'static ChildOf)>;
type Incoming<'w, 's> =
    Query<'w, 's, (Entity, &'static Request, &'static Phase), (Without<Cwd>, Without<Failed>)>;
pub(super) type Replies<'w, 's, T> =
    Query<'w, 's, (Entity, &'static Owner, &'static Purpose, &'static T)>;

pub(super) type Pending<'w, 's> = Query<'w, 's, &'static Owner, (With<Io>, Without<Received>)>;
pub(super) type PendingFiles<'w, 's> =
    Query<'w, 's, (Entity, &'static Owner, &'static Cwd), (With<Candidate>, Without<Submitted>)>;
type Closing<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        Option<&'static ChildOf>,
        Option<&'static Failed>,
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

    pub(super) fn request<J: StorageJob>(&mut self, owner: Entity, purpose: Purpose, job: J) {
        self.commands.spawn((
            Io,
            Owner(owner),
            purpose,
            job,
            Operation::bundle("dx.reset.io").unwrap(),
            ChildOf(owner),
        ));
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Receipts<'w, 's> {
    pub(super) metadata: Replies<'w, 's, PathMetadata>,
    pub(super) done: Replies<'w, 's, Done>,
    pub(super) entries: Replies<'w, 's, DirectoryEntries>,
    pub(super) pending: Pending<'w, 's>,
}

pub(super) type LayoutPaths<'w, 's> = Query<'w, 's, &'static Cwd>;

pub(super) type LayoutSessions<'w, 's> = Query<'w, 's, &'static Owner, With<Session>>;

pub(super) type LayoutSuffixes<'w, 's> = Query<'w, 's, &'static Suffix>;

pub(super) type LayoutDevelopment<'w, 's> = Query<'w, 's, (), With<Development>>;

pub(super) type LayoutEnumerated<'w, 's> = Query<'w, 's, (), With<Enumerated>>;

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Layout<'w, 's> {
    pub(super) paths: LayoutPaths<'w, 's>,
    pub(super) files: PendingFiles<'w, 's>,
    pub(super) sessions: LayoutSessions<'w, 's>,
    pub(super) suffixes: LayoutSuffixes<'w, 's>,
    pub(super) development: LayoutDevelopment<'w, 's>,
    pub(super) enumerated: LayoutEnumerated<'w, 's>,
}

type LifetimesRows<'w, 's> = Query<'w, 's, (Entity, &'static Owner)>;

type LifetimesFlights<'w, 's> = Query<'w, 's, (&'static Owner, &'static Flight)>;

type LifetimesObservations<'w, 's> = Query<'w, 's, &'static Observation>;

#[derive(bevy_ecs::system::SystemParam)]
struct Lifetimes<'w, 's> {
    rows: LifetimesRows<'w, 's>,
    flights: LifetimesFlights<'w, 's>,
    observations: LifetimesObservations<'w, 's>,
}

fn accept(event: On<Requested>, existing: Query<(), With<Request>>, mut commands: Commands) {
    if existing.contains(event.entity) {
        return;
    }
    commands.entity(event.entity).insert((
        Request {
            context: event.context,
            attempt: event.attempt,
        },
        Phase::Select,
    ));
}

fn initialize(incoming: Incoming, contexts: Query<&Settings>, mut commands: Commands) {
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
        let base = if cfg!(target_os = "macos") {
            let home = match settings.0.required("HOME") {
                Ok(home) => PathBuf::from(home),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from_error(error)));
                    continue;
                }
            };
            home.join("Library/Application Support/Vmux")
        } else {
            std::env::temp_dir().join("Vmux")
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
    requests: Query<(Entity, &Request, Option<&ChildOf>)>,
    owners: Owners,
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
        if valid && Signals::pending().is_none() {
            continue;
        }
        commands.entity(entity).insert(Failed(Failure::interrupted(
            Signals::pending().unwrap_or(15),
        )));
        for (child, owner) in &io {
            if owner.0 == entity {
                commands.entity(child).insert(OperationState::Canceled);
            }
        }
    }
}

fn wake(
    mut requests: Requests,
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
    requests: Closing,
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
            .any(|(owner, flight)| owner.0 == entity && flight.pending())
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
        commands.entity(entity).remove::<Request>();
        wake.0.wake_by_ref();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    use vmux_ecs::cli::CliResult;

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
            app.add_plugins(crate::DxPlugin);
            let operation = app
                .world_mut()
                .spawn((
                    crate::Accepted,
                    Operation::bundle("dx.reset.fixture").unwrap().running(),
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
                if let Some(CliResult(Ok(code))) = self.app.world().get::<CliResult>(self.operation)
                {
                    return *code;
                }
                assert!(
                    Instant::now() < deadline,
                    "layout reset did not finish: phase {:?}, request {}, failed {}, step state {:?}",
                    self.app.world().get::<Phase>(self.step),
                    self.app.world().get::<Request>(self.step).is_some(),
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
