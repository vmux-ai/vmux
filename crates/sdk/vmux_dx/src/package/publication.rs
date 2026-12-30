use std::collections::HashSet;
use std::fs::Metadata;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::{Cwd, JobWake, OperationBundle, OperationState, Order, Ready};
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, CancelToken, JobSet, Lane,
};

use crate::debug::jobs::{Flight, Guard};
use crate::execution::Failure;
use crate::platform::SignalPending;
use crate::reset::jobs::Rename;
use crate::storage_runtime::jobs::{Done, Inspect, PathMetadata, Payload, Remove};
use crate::{Attempt, Completed, Retirement};

use state::{
    Aborting, Backup, Io, IoRequest, Owner, PurposeKind, Received, Reported, State, Submitted,
};
pub(crate) use state::{Destination, Drained, Failed, Move, Publication};

mod state;
mod steps;

pub(crate) struct PublicationPlugin;

impl bevy_app::Plugin for PublicationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<Outcome<Inspect, Option<Metadata>>>::default(),
            BlockingTaskPlugin::<Outcome<Rename, ()>>::default(),
            BlockingTaskPlugin::<Outcome<Remove, ()>>::default(),
            steps::StepsPlugin,
        ))
        .configure_sets(
            Update,
            (
                Stage::Submit.in_set(JobSet::Submit),
                (Stage::Collect, Stage::Decide, Stage::Finish)
                    .chain()
                    .in_set(JobSet::Apply)
                    .after(crate::Stage::Execute),
            ),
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
            (
                collect::<Inspect, Option<Metadata>, PathMetadata>,
                collect::<Rename, (), Done>,
                collect::<Remove, (), Done>,
            )
                .in_set(Stage::Collect),
        )
        .add_systems(
            Update,
            (initialize, cancel).chain().in_set(DecideStep::Start),
        )
        .add_systems(Update, retire.in_set(DecideStep::End))
        .add_systems(
            Update,
            (
                submit::<Inspect, Option<Metadata>>,
                submit::<Rename, ()>,
                submit::<Remove, ()>,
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
    End,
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

impl From<(PurposeKind, Entity)> for Purpose {
    fn from((kind, entity): (PurposeKind, Entity)) -> Self {
        Self {
            kind,
            entity: Some(entity),
        }
    }
}

#[derive(QueryData)]
struct MoveRow {
    entity: Entity,
    parent: &'static ChildOf,
    source: &'static Cwd,
    destination: &'static Destination,
    order: &'static Order,
    state: &'static State,
    backup: Option<&'static Backup>,
}

#[derive(Component)]
struct SubmittedParent(Entity);

#[derive(Component)]
struct Outcome<J, V> {
    result: Result<V, Failure>,
    _guard: Arc<Guard>,
    _job: PhantomData<fn() -> J>,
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
    failed: Query<(), With<Failed>>,
    purposes: Query<&Purpose>,
    moves: Query<Option<&Backup>, With<Move>>,
    mut commands: Commands,
) where
    J: Component,
    V: Send + Sync + 'static + Clone,
    D: Component + From<V>,
{
    for (entity, owner, parent, submitted_parent, outcome, failed_task) in &results {
        if parent.parent() != owner.0 || submitted_parent.0 != parent.parent() {
            continue;
        }
        let value = match (outcome, failed_task) {
            (Some(outcome), _) => outcome.result.clone(),
            (None, Some(failed)) => Err(Failure::message(failed.error.to_string())),
            (None, None) => continue,
        };
        match value {
            Ok(value) => {
                commands.entity(entity).insert((
                    D::from(value),
                    Received,
                    OperationState::Succeeded,
                ));
            }
            Err(error) => {
                if !failed.contains(owner.0) {
                    commands.entity(owner.0).insert(Failed(error));
                }
                commands.entity(owner.0).insert(Aborting);
                commands.entity(entity).insert(OperationState::Failed);
                if let Ok(purpose) = purposes.get(entity) {
                    match purpose {
                        Purpose {
                            kind: PurposeKind::Backup,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(State::BackupFailed);
                        }
                        Purpose {
                            kind: PurposeKind::Publish,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(
                                if moves.get(*target).is_ok_and(|backup| backup.is_some()) {
                                    State::BackedUp
                                } else {
                                    State::Prepared
                                },
                            );
                        }
                        Purpose {
                            kind: PurposeKind::Restore,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(State::RestoreFailed);
                        }
                        Purpose {
                            kind: PurposeKind::Rollback,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(State::Removing);
                        }
                        Purpose {
                            kind: PurposeKind::BackupProbe,
                            entity: Some(target),
                        } => {
                            commands.entity(*target).insert(State::RestoreFailed);
                        }
                        _ => {}
                    }
                }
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
    requests: Query<&Publication, Without<Drained>>,
    wake: Res<JobWake>,
    runtime: Res<BlockingRuntime>,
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
        let loan = request.lease.clone();
        let complete = Arc::new(AtomicBool::new(false));
        let flight = Flight(complete.clone());
        let guard = Arc::new(Guard::new(
            loan,
            vec![request.staging.clone()],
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
            move |cancel: CancelToken| Outcome::<J, V> {
                result: Payload::<V>::try_from((job, cancel)).map(|value| value.0),
                _guard: guard,
                _job: PhantomData,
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

fn initialize(
    incoming: Query<(Entity, &Publication), Without<OperationState>>,
    plans: Query<(&ChildOf, &Cwd, &Destination, &Order), With<Move>>,
    mut commands: Commands,
) {
    for (entity, request) in &incoming {
        let mut orders = HashSet::new();
        let mut destinations = HashSet::new();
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
            .insert(OperationBundle::named("dx.publication").running());
    }
}

fn cancel(
    requests: Query<(Entity, &Publication, Option<&Failed>), Without<Drained>>,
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
        if valid && SignalPending::from(()).0.is_none() {
            continue;
        }
        if failed.is_none() {
            commands.entity(entity).insert(Failed(Failure::interrupted(
                SignalPending::from(()).0.unwrap_or(15),
            )));
        }
        commands.entity(entity).insert(Aborting);
    }
}

fn retire(
    requests: Query<(Entity, &Publication, Option<&Failed>), With<Drained>>,
    owners: Query<(), With<Completed>>,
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
            context.insert(Retirement(error));
        }
        commands.entity(entity).despawn();
    }
}

fn finish(
    requests: Query<
        (Entity, Option<&Failed>),
        (With<Publication>, With<Drained>, Without<Reported>),
    >,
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
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::time::{Duration, Instant};

    use vmux_ecs::cli::CliOutcome;
    use vmux_ecs::time::TimePlugin;

    use super::*;
    use crate::package::testing::Permit;
    use crate::temporary::Temporary;

    struct Fixture {
        _directory: tempfile::TempDir,
        app: App,
        context: Entity,
        request: Entity,
        staging: Arc<Temporary>,
        destination: PathBuf,
        _permit: Permit,
    }

    impl Fixture {
        fn new() -> Self {
            let permit = Permit::acquire();
            let directory = tempfile::tempdir().unwrap();
            let destination = directory.path().canonicalize().unwrap().join("release");
            fs::create_dir(&destination).unwrap();
            let staging = Arc::new(Temporary::create(&destination, ".publication").unwrap());
            let mut app = App::new();
            app.add_plugins((
                TimePlugin,
                vmux_ecs::OperationPlugin,
                crate::DxPlugin,
                crate::package::PackageWorkflowPlugin,
            ));
            let context = app
                .world_mut()
                .spawn(OperationBundle::named("dx.publication.fixture").running())
                .id();
            let step = app.world_mut().spawn((ChildOf(context), Attempt(1))).id();
            let request = app
                .world_mut()
                .spawn((
                    Publication {
                        owner: step,
                        lease: None,
                        context,
                        attempt: 1,
                        staging: staging.clone(),
                    },
                    crate::PendingDrain { context },
                ))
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
                thread::park_timeout(Duration::from_millis(1));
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
                thread::park_timeout(Duration::from_millis(1));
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
            .get::<Publication>(fixture.request)
            .unwrap()
            .owner;
        fixture.app.world_mut().entity_mut(owner).despawn();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            fixture.app.update();
            if fixture
                .app
                .world()
                .get::<CliOutcome>(fixture.context)
                .is_some()
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Publication did not roll back after owner removal"
            );
            thread::sleep(Duration::from_millis(5));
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
        assert!(Arc::<AtomicBool>::from(fixture.staging.as_ref()).load(Ordering::Acquire));
        assert_eq!(
            fs::read_to_string(fixture.staging.path().join(".previous-0")).unwrap(),
            "old app"
        );
    }
}
