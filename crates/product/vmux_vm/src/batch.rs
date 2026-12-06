use std::io;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;

use crate::Owner;
use crate::docker::{Client, Condition, Container, Dependency, RunState};
use execute::ExecutePlugin;
use plan::PlanPlugin;

mod execute;
mod plan;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum BatchSet {
    Cancel,
    Plan,
    Execute,
}

struct BatchPlugin;

impl Plugin for BatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Container>()
            .configure_sets(
                Update,
                (BatchSet::Cancel, BatchSet::Plan, BatchSet::Execute).chain(),
            )
            .add_plugins((PlanPlugin, ExecutePlugin))
            .add_systems(Update, cancel.in_set(BatchSet::Cancel));
    }
}

pub(crate) struct Runtime;

impl Runtime {
    pub(crate) fn run(client: Client, ids: &[String], owner: Option<&Owner>) -> io::Result<()> {
        if let Some(owner) = owner {
            owner.check()?;
        }
        let containers = client.list()?;
        let mut app = App::new();
        app.add_plugins(BatchPlugin);
        let root = app
            .world_mut()
            .spawn((
                Name::new("Docker startup"),
                Scope,
                Stage::Ingest,
                Endpoint(client),
                Requested(ids.to_vec()),
                Deadline(Instant::now() + Duration::from_secs(120)),
                Sequence::default(),
            ))
            .id();
        if let Some(owner) = owner {
            app.world_mut()
                .entity_mut(root)
                .insert(Cancellation(owner.clone()));
        }
        app.world_mut().write_message_batch(containers);
        let mut finished = app.world_mut().query_filtered::<Entity, With<Finished>>();
        let mut completed = 0;
        loop {
            app.update();
            if let Some(completion) = app.world().get::<Completion>(root) {
                return completion
                    .0
                    .clone()
                    .map_err(|(kind, error)| io::Error::new(kind, error));
            }
            let next = finished.iter(app.world()).count();
            if next == completed {
                std::thread::sleep(Duration::from_millis(50));
            }
            completed = next;
        }
    }
}

#[derive(Component)]
#[require(Stage)]
struct Scope;

#[derive(Component)]
struct Cancellation(Owner);

fn cancel(
    mut roots: Query<(Entity, &Cancellation, &mut Stage), With<Scope>>,
    effects: Query<(Entity, &ChildOf), With<Effect>>,
    mut commands: Commands,
) {
    for (root, cancellation, mut stage) in &mut roots {
        if *stage == Stage::Done {
            continue;
        }
        if let Err(error) = cancellation.0.check() {
            *stage = Stage::Done;
            commands
                .entity(root)
                .insert(Completion(Err((error.kind(), error.to_string()))));
            for (entity, parent) in &effects {
                if parent.parent() == root {
                    commands.entity(entity).remove::<(Effect, RetryAt)>();
                }
            }
        }
    }
}

#[derive(Component, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Ingest,
    Link,
    Select,
    Expand,
    Order,
    Execute,
    Done,
}

#[derive(Component)]
struct Endpoint(Client);

#[derive(Component)]
struct Requested(Vec<String>);

#[derive(Component)]
struct Deadline(Instant);

#[derive(Component, Default)]
struct Sequence {
    position: usize,
    rank: usize,
}

#[derive(Component)]
struct Completion(std::result::Result<(), (io::ErrorKind, String)>);

#[derive(Component)]
struct Entry;

#[derive(Component)]
struct Identifier(String);

#[derive(Component)]
struct Project(String);

#[derive(Component)]
struct Service(String);

#[derive(Component)]
struct SourceOrder(usize);

#[derive(Component)]
struct Incoming(Vec<Dependency>);

#[derive(Component)]
struct Links(Vec<(Entity, Condition)>);

#[derive(Component)]
struct Position(usize);

#[derive(Component)]
struct Rank(usize);

#[derive(Component)]
struct Finished;

#[derive(Component)]
struct Effect;

#[derive(Component)]
struct Failure(String);

#[derive(Component)]
struct ReadError {
    kind: io::ErrorKind,
    message: String,
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        Self {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

struct ReadErrorCheck<'a>(&'a ReadError);

impl ReadErrorCheck<'_> {
    fn retryable(&self) -> bool {
        matches!(
            self.0.kind,
            io::ErrorKind::WouldBlock
                | io::ErrorKind::TimedOut
                | io::ErrorKind::Interrupted
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::ConnectionRefused
                | io::ErrorKind::UnexpectedEof
        )
    }
}

#[derive(Component)]
struct RetryAt(Instant);

#[derive(Component)]
struct Poll {
    candidate: Entity,
    next: Instant,
}

#[derive(Component)]
struct Observation(RunState);

struct ObservationCheck<'a>(&'a Observation);

impl ObservationCheck<'_> {
    fn assess(&self, condition: Condition) -> Result<bool, String> {
        let state = &self.0.0;
        let ready = match condition {
            Condition::Started => state.running,
            Condition::Healthy => {
                state.running
                    && state
                        .health
                        .as_ref()
                        .is_some_and(|health| health.status == "healthy")
            }
            Condition::Completed => {
                !state.running && state.status == "exited" && state.exit_code == 0
            }
        };
        if ready {
            return Ok(true);
        }
        if !state.running && matches!(state.status.as_str(), "exited" | "dead") {
            return Err(format!(
                "container stopped with exit code {}",
                state.exit_code
            ));
        }
        if condition == Condition::Healthy
            && state
                .health
                .as_ref()
                .is_none_or(|health| health.status == "unhealthy")
        {
            return Err("container healthcheck is missing or unhealthy".into());
        }
        Ok(false)
    }
}

type Roots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Stage,
        &'static Endpoint,
        &'static Requested,
        &'static Deadline,
        &'static mut Sequence,
    ),
    With<Scope>,
>;

#[derive(QueryData)]
struct EntryView {
    entity: Entity,
    id: &'static Identifier,
    name: &'static Name,
    project: &'static Project,
    service: &'static Service,
    source: &'static SourceOrder,
    incoming: Option<&'static Incoming>,
    links: Option<&'static Links>,
    position: Option<&'static Position>,
    rank: Option<&'static Rank>,
    finished: Option<&'static Finished>,
    parent: &'static ChildOf,
}

type Entries<'w, 's> = Query<'w, 's, EntryView, With<Entry>>;

type Observations<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static Observation>,
        Option<&'static ReadError>,
        Option<&'static Poll>,
        Option<&'static Failure>,
    ),
    With<Entry>,
>;

type Effects<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Identifier,
        &'static ChildOf,
        Option<&'static RetryAt>,
    ),
    With<Effect>,
>;

#[derive(SystemParam)]
struct Rows<'w, 's> {
    entries: Entries<'w, 's>,
    observations: Observations<'w, 's>,
}

impl Rows<'_, '_> {
    fn candidate(&self, root: Entity) -> Option<Entity> {
        let mut selected = None;
        let mut lowest = usize::MAX;
        for row in &self.entries {
            if row.parent.parent() != root || row.position.is_none() || row.finished.is_some() {
                continue;
            }
            let Some(rank) = row.rank else {
                continue;
            };
            if rank.0 < lowest {
                selected = Some(row.entity);
                lowest = rank.0;
            }
        }
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_an_authorized_start_retires_its_effect_before_more_io() {
        let directory = tempfile::tempdir().unwrap();
        let owner = Owner::new(directory.path().join("profile"));
        let mut app = App::new();
        app.add_plugins(BatchPlugin);
        let root = app
            .world_mut()
            .spawn((
                Scope,
                Stage::Execute,
                Endpoint(Client::new(&directory.path().join("missing.sock"))),
                Requested(vec!["aaaaaaaaaaaa".into()]),
                Deadline(Instant::now() + Duration::from_secs(1)),
                Sequence::default(),
                Cancellation(owner.clone()),
            ))
            .id();
        let entry = app
            .world_mut()
            .spawn((
                Entry,
                Identifier("aaaaaaaaaaaa".into()),
                Name::new("account"),
                Project("vmux-cloud".into()),
                Service("account".into()),
                SourceOrder(0),
                Position(0),
                Rank(0),
                Links(Vec::new()),
                ChildOf(root),
                Effect,
                RetryAt(Instant::now()),
            ))
            .id();
        owner.cancel();
        app.update();
        let completion = app.world().get::<Completion>(root).unwrap();
        let Err((kind, _)) = &completion.0 else {
            panic!("cancelled Start completed successfully");
        };
        assert_eq!(*kind, io::ErrorKind::Interrupted);
        assert!(app.world().get::<Effect>(entry).is_none());
        assert!(app.world().get::<RetryAt>(entry).is_none());
        app.update();
        assert_eq!(
            app.world()
                .get::<Completion>(root)
                .unwrap()
                .0
                .as_ref()
                .unwrap_err()
                .0,
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn a_cancelled_owner_refuses_inventory_io_before_creating_a_batch() {
        let directory = tempfile::tempdir().unwrap();
        let owner = Owner::new(directory.path().join("profile"));
        owner.cancel();
        let error = Client::new(&directory.path().join("missing.sock"))
            .start_many_owned(&["aaaaaaaaaaaa".into()], &owner)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn missing_required_dependency_is_refused_before_execution() {
        let mut app = App::new();
        app.add_plugins(BatchPlugin);
        let root = app
            .world_mut()
            .spawn((
                Scope,
                Stage::Ingest,
                Endpoint(Client::new(std::path::Path::new("/missing/docker.sock"))),
                Requested(vec!["aaaaaaaaaaaa".into()]),
                Deadline(Instant::now() + Duration::from_secs(1)),
                Sequence::default(),
            ))
            .id();
        app.world_mut().write_message(Container {
            id: "aaaaaaaaaaaa".into(),
            name: "app".into(),
            image: String::new(),
            state: "created".into(),
            status: String::new(),
            project: "stack".into(),
            service: "app".into(),
            dependencies: vec![Dependency {
                service: "db".into(),
                condition: Condition::Healthy,
            }],
            ports: Vec::new(),
        });
        app.update();
        let completion = app.world().get::<Completion>(root).unwrap();
        let Err((kind, message)) = &completion.0 else {
            panic!("missing required dependency was accepted");
        };
        assert_eq!(*kind, io::ErrorKind::NotFound);
        assert!(message.contains("required dependency db"));
        assert!(
            app.world_mut()
                .query::<&Effect>()
                .iter(app.world())
                .next()
                .is_none()
        );
    }
}
