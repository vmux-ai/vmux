use std::path::PathBuf;
use std::sync::Arc;

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, Operation, OperationState, Order, Ready};
use vmux_job::JobSet;

use crate::Attempt;
use crate::driver::reset::Rename;
use crate::driver::storage::{Inspect, Remove, StorageJob};
use crate::execution::Failure;
use crate::signals::Signals;
use crate::temporary::Temporary;

mod io;
mod steps;

pub(crate) struct PublicationPlugin;

impl bevy_app::Plugin for PublicationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            io::IoPlugin::<Inspect>::default(),
            io::IoPlugin::<Rename>::default(),
            io::IoPlugin::<Remove>::default(),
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
            (DecideStep::Start, DecideStep::Apply, DecideStep::End)
                .chain()
                .in_set(Stage::Decide),
        )
        .add_systems(PreUpdate, cancel)
        .add_systems(
            Update,
            (initialize, cancel).chain().in_set(DecideStep::Start),
        )
        .add_systems(Update, retire.in_set(DecideStep::End))
        .add_systems(Update, finish.in_set(Stage::Finish));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum DecideStep {
    Start,
    Apply,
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
pub(crate) struct Request {
    pub owner: Entity,
    pub lease: Option<Arc<crate::target_lock::TargetLock>>,
    pub context: Entity,
    pub attempt: u64,
    pub staging: Arc<Temporary>,
}

#[derive(Component)]
#[require(State)]
pub(crate) struct Move;

#[derive(Component)]
pub(crate) struct Destination(pub PathBuf);

#[derive(Component, Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum State {
    #[default]
    Pending,
    Inspecting,
    Prepared,
    BackingUp,
    BackupFailed,
    BackedUp,
    Publishing,
    Published,
    RollbackInspect,
    Removing,
    Restoring,
    RestoreFailed,
    Restored,
}

#[derive(Component)]
pub(super) struct Backup(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Aborting;

#[derive(Component)]
pub(crate) struct Failed(pub Failure);

#[derive(Component)]
pub(crate) struct Drained;

#[derive(Component)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(super) struct Io;

#[derive(Component)]
pub(super) struct Submitted;

#[derive(Component)]
pub(super) struct Received;

#[derive(Component)]
struct Reported;

#[derive(Component, Clone, Copy)]
pub(super) struct Purpose {
    pub(super) kind: PurposeKind,
    pub(super) entity: Option<Entity>,
}

impl Purpose {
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PurposeKind {
    Inspect,
    Backup,
    BackupProbe,
    Publish,
    Remove,
    Restore,
    Rollback,
}

type Incoming<'w, 's> = Query<'w, 's, (Entity, &'static Request), Without<OperationState>>;
pub(super) type Moves<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Cwd,
        &'static Destination,
        &'static Order,
        &'static State,
        Option<&'static Backup>,
    ),
    With<Move>,
>;
pub(super) type Replies<'w, 's, T> =
    Query<'w, 's, (Entity, &'static Owner, &'static Purpose, &'static T), With<Received>>;

type Active<'w, 's> =
    Query<'w, 's, (Entity, &'static Request, Option<&'static Failed>), Without<Drained>>;

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Writer<'w, 's> {
    pub(super) commands: Commands<'w, 's>,
}

impl Writer<'_, '_> {
    pub(super) fn request<J: StorageJob>(&mut self, root: Entity, purpose: Purpose, job: J) {
        self.commands.spawn((
            Io,
            Owner(root),
            purpose,
            job,
            Operation::bundle("dx.publication.io").unwrap(),
            ChildOf(root),
        ));
    }
}

type InitializePlans<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        &'static Cwd,
        &'static Destination,
        &'static Order,
    ),
    With<Move>,
>;

type FinishRequests<'w, 's> = Query<
    'w,
    's,
    (Entity, Option<&'static Failed>),
    (With<Request>, With<Drained>, Without<Reported>),
>;

fn initialize(incoming: Incoming, plans: InitializePlans, mut commands: Commands) {
    for (entity, request) in &incoming {
        let mut orders = std::collections::HashSet::new();
        let mut destinations = std::collections::HashSet::new();
        let mut invalid = false;
        for (parent, source, destination, order) in &plans {
            if parent.parent() != entity {
                continue;
            }
            if source.0.parent() != Some(request.staging.path())
                || destination.0.parent() != request.staging.path().parent()
                || source.0.file_name() != destination.0.file_name()
                || !orders.insert(order.0)
                || !destinations.insert(destination.0.clone())
            {
                invalid = true;
                break;
            }
        }
        if invalid {
            commands.entity(entity).insert((
                Aborting,
                Failed(Failure::message("Invalid or duplicate publication target")),
            ));
        }
        commands
            .entity(entity)
            .insert(Operation::bundle("dx.publication").unwrap().running());
    }
}

fn cancel(
    requests: Active,
    owners: Query<(&Attempt, &ChildOf)>,
    states: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, request, failed) in &requests {
        let valid = owners.get(request.owner).is_ok_and(|(attempt, context)| {
            attempt.0 == request.attempt && context.parent() == request.context
        }) && states
            .get(request.context)
            .is_ok_and(|state| *state == OperationState::Running);
        if valid && Signals::pending().is_none() {
            continue;
        }
        if failed.is_none() {
            commands.entity(entity).insert(Failed(Failure::interrupted(
                Signals::pending().unwrap_or(15),
            )));
        }
        commands.entity(entity).insert(Aborting);
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct Drains<'w, 's> {
    requests: Query<'w, 's, &'static Request>,
}

impl Drains<'_, '_> {
    pub(crate) fn pending(&self, context: Entity) -> bool {
        self.requests
            .iter()
            .any(|request| request.context == context)
    }
}

fn retire(
    requests: Query<(Entity, &Request, Option<&Failed>), With<Drained>>,
    owners: Query<(), With<crate::Completed>>,
    existing: Query<()>,
    mut commands: Commands,
) {
    for (entity, request, failure) in &requests {
        if owners.contains(request.owner) {
            commands.entity(entity).despawn();
            continue;
        };
        if existing.contains(request.owner) {
            continue;
        };
        let error = failure
            .map(|error| error.0.clone())
            .unwrap_or_else(|| Failure::message("Publication owner disappeared"));
        if let Ok(mut context) = commands.get_entity(request.context) {
            context.insert(crate::Retirement(error));
        }
        commands.entity(entity).despawn();
    }
}

fn finish(
    requests: FinishRequests,
    moves: Query<(Entity, &ChildOf, &State), With<Move>>,
    mut commands: Commands,
) {
    for (root, failed) in &requests {
        for (entity, parent, state) in &moves {
            if parent.parent() == root && *state != State::Published {
                commands.entity(entity).remove::<Ready>();
            }
        }
        if let Some(error) = failed {
            eprintln!("Artifact publication failed: {}", error.0);
            commands.entity(root).insert(OperationState::Failed);
        } else {
            commands.entity(root).insert(OperationState::Succeeded);
        }
        commands.entity(root).insert(Reported);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    struct Fixture {
        _directory: tempfile::TempDir,
        app: App,
        context: Entity,
        request: Entity,
        staging: Arc<Temporary>,
        destination: PathBuf,
        _permit: crate::testing::Permit,
    }

    impl Fixture {
        fn new() -> Self {
            let permit = crate::testing::Permit::acquire();
            let directory = tempfile::tempdir().unwrap();
            let destination = directory.path().canonicalize().unwrap().join("release");
            fs::create_dir(&destination).unwrap();
            let staging = Arc::new(Temporary::create(&destination, ".publication").unwrap());
            let mut app = App::new();
            app.add_plugins(crate::DxPlugin);
            let context = app
                .world_mut()
                .spawn(
                    Operation::bundle("dx.publication.fixture")
                        .unwrap()
                        .running(),
                )
                .id();
            let step = app.world_mut().spawn((ChildOf(context), Attempt(1))).id();
            let request = app
                .world_mut()
                .spawn((Request {
                    owner: step,
                    lease: None,
                    context,
                    attempt: 1,
                    staging: staging.clone(),
                },))
                .id();
            Self {
                _permit: permit,
                _directory: directory,
                app,
                context,
                request,
                staging,
                destination,
            }
        }

        fn artifact(
            &mut self,
            name: &str,
            previous: &str,
            next: Option<&str>,
            order: u32,
        ) -> Entity {
            fs::write(self.destination.join(name), previous).unwrap();
            if let Some(next) = next {
                fs::write(self.staging.path().join(name), next).unwrap();
            }
            self.app
                .world_mut()
                .spawn((
                    Move,
                    Cwd(self.staging.path().join(name)),
                    Destination(self.destination.join(name)),
                    Order(order),
                    ChildOf(self.request),
                ))
                .id()
        }

        fn run(&mut self) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while self.app.world().get::<Drained>(self.request).is_none() {
                self.app.update();
                assert!(Instant::now() < deadline, "publication did not drain");
                std::thread::park_timeout(Duration::from_millis(1));
            }
        }

        fn wait(&mut self, entity: Entity, state: State) {
            let deadline = Instant::now() + Duration::from_secs(5);
            while self.app.world().get::<State>(entity) != Some(&state) {
                self.app.update();
                assert!(
                    self.app.world().get::<Drained>(self.request).is_none(),
                    "publication ended before mutation boundary"
                );
                assert!(
                    Instant::now() < deadline,
                    "publication never reached mutation boundary"
                );
                std::thread::park_timeout(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn successful_publication_replaces_all_outputs() {
        let mut fixture = Fixture::new();
        fixture.artifact("app", "old app", Some("new app"), 0);
        fixture.artifact("signature", "old signature", Some("new signature"), 1);
        fixture.run();
        assert!(fixture.app.world().get::<Failed>(fixture.request).is_none());
        assert_eq!(
            fs::read_to_string(fixture.destination.join("app")).unwrap(),
            "new app"
        );
        assert_eq!(
            fs::read_to_string(fixture.destination.join("signature")).unwrap(),
            "new signature"
        );
    }

    #[test]
    fn later_move_failure_restores_all_previous_outputs() {
        let mut fixture = Fixture::new();
        fixture.artifact("app", "old app", Some("new app"), 0);
        fixture.artifact("signature", "old signature", None, 1);
        fixture.run();
        assert!(fixture.app.world().get::<Failed>(fixture.request).is_some());
        assert_eq!(
            fs::read_to_string(fixture.destination.join("app")).unwrap(),
            "old app"
        );
        assert_eq!(
            fs::read_to_string(fixture.destination.join("signature")).unwrap(),
            "old signature"
        );
    }

    #[test]
    fn cancellation_adopts_an_inflight_move_and_rolls_it_back_before_draining() {
        let mut fixture = Fixture::new();
        let artifact = fixture.artifact("app", "old app", Some("new app"), 0);
        fixture.wait(artifact, State::Publishing);
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.context)
            .insert(OperationState::Canceled);
        fixture.run();
        assert!(fixture.app.world().get::<Failed>(fixture.request).is_some());
        assert_eq!(
            fs::read_to_string(fixture.destination.join("app")).unwrap(),
            "old app"
        );
    }

    #[test]
    fn removing_the_package_owner_preserves_and_rolls_back_its_inflight_publication() {
        let mut fixture = Fixture::new();
        let artifact = fixture.artifact("app", "old app", Some("new app"), 0);
        fixture.wait(artifact, State::Publishing);
        let owner = fixture
            .app
            .world()
            .get::<Request>(fixture.request)
            .unwrap()
            .owner;
        fixture.app.world_mut().entity_mut(owner).despawn();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            fixture.app.update();
            if fixture
                .app
                .world()
                .get::<vmux_ecs::cli::CliResult>(fixture.context)
                .is_some()
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Publication did not roll back after owner removal"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            fs::read_to_string(fixture.destination.join("app")).unwrap(),
            "old app"
        );
        assert!(fixture.app.world().get_entity(fixture.request).is_err());
    }

    #[test]
    fn failed_restore_retains_the_staging_backup() {
        let mut fixture = Fixture::new();
        let artifact = fixture.artifact("app", "old app", Some("new app"), 0);
        fixture.artifact("signature", "old signature", None, 1);
        fixture.wait(artifact, State::Restoring);
        fs::create_dir(fixture.destination.join("app")).unwrap();
        fs::write(fixture.destination.join("app/blocker"), "keep").unwrap();
        fixture.run();
        assert!(fixture.app.world().get::<Failed>(fixture.request).is_some());
        assert!(fixture.staging.retention().load(Ordering::Acquire));
        assert_eq!(
            fs::read_to_string(fixture.staging.path().join(".previous-0")).unwrap(),
            "old app"
        );
    }
}
