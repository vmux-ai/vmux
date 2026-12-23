use std::io::ErrorKind;
use std::path::PathBuf;

use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::{Operation, OperationState};
use vmux_feature::flag::{Attribute, Context, ContextFailure as Failure, Value};
use vmux_feature::{InstallationScope, Set};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
};
use vmux_path::{AtomicFile, BoundedFile, FileLock};

use super::Configured;

#[derive(Clone, Component)]
#[component(immutable)]
struct Read {
    path: PathBuf,
}

#[derive(Component)]
struct PendingRead;

#[derive(Component)]
struct ReadOwner(Option<Entity>);

#[derive(Component)]
struct ReadOutcome(Option<Result<Option<Vec<u8>>, String>>);

#[derive(Clone, Component)]
#[component(immutable)]
struct Create {
    path: PathBuf,
    identity: String,
}

#[derive(Component)]
struct PendingCreate;

#[derive(Component)]
struct CreateOwner(Option<Entity>);

#[derive(Component)]
struct CreateOutcome(Option<Result<bool, String>>);

pub(super) struct IdentityPlugin;

impl bevy_app::Plugin for IdentityPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ReadOutcome>::default(),
            BlockingTaskPlugin::<CreateOutcome>::default(),
        ))
        .add_systems(Startup, start.after(Configured))
        .add_systems(
            Update,
            (
                submit_read.run_if(any_with_component::<PendingRead>),
                submit_create.run_if(any_with_component::<PendingCreate>),
            )
                .in_set(JobSet::Submit),
        )
        .add_systems(
            Update,
            (
                read.run_if(
                    any_with_component::<ReadOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<ReadOutcome>>),
                ),
                created.run_if(
                    any_with_component::<CreateOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<CreateOutcome>>),
                ),
            )
                .chain()
                .after(JobSet::Apply)
                .before(Set::Evaluate),
        );
    }
}

#[derive(Component)]
pub(super) struct Location(pub(super) PathBuf);

#[derive(Component)]
struct Candidate(String);

#[derive(Component)]
struct Retried;

type PendingReads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Read,
        Option<&'static ChildOf>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        With<PendingRead>,
        Without<BlockingTaskRunning<ReadOutcome>>,
    ),
>;

type PendingCreates<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Create,
        Option<&'static ChildOf>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        With<PendingCreate>,
        Without<BlockingTaskRunning<CreateOutcome>>,
    ),
>;

fn submit_read(pending: PendingReads, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingRead>();
            continue;
        }
        let path = job.path.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let run = || -> std::io::Result<Option<Vec<u8>>> {
                let parent = path
                    .parent()
                    .ok_or_else(|| std::io::Error::other("installation identity needs a parent"))?;
                let lock = FileLock::open_regular(parent.join("installation.lock"))?;
                FileLock::lock_shared(&lock)?;
                let _lock = lock;
                let bytes = BoundedFile::read_optional_regular(&path, 128)?;
                if bytes.is_some() {
                    BoundedFile::sync_regular(&path)?;
                }
                Ok(bytes)
            };
            ReadOutcome(Some(run().map_err(|error| error.to_string())))
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingRead>()
                .try_insert((
                    OperationState::Running,
                    ReadOwner(parent.map(ChildOf::parent)),
                ));
        }
    }
}

fn submit_create(pending: PendingCreates, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingCreate>();
            continue;
        }
        let path = job.path.clone();
        let identity = job.identity.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let run = || -> std::io::Result<bool> {
                let parent = path
                    .parent()
                    .ok_or_else(|| std::io::Error::other("installation identity needs a parent"))?;
                let lock = FileLock::open_regular(parent.join("installation.lock"))?;
                FileLock::lock_exclusive(&lock)?;
                let _lock = lock;
                match std::fs::symlink_metadata(&path) {
                    Ok(_) => return Ok(false),
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                AtomicFile::write(&path, identity.as_bytes())?;
                Ok(true)
            };
            CreateOutcome(Some(run().map_err(|error| error.to_string())))
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingCreate>()
                .try_insert((
                    OperationState::Running,
                    CreateOwner(parent.map(ChildOf::parent)),
                ));
        }
    }
}

fn start(
    scopes: Query<(Entity, Option<&Location>), With<InstallationScope>>,
    mut commands: Commands,
) {
    for (entity, location) in &scopes {
        let path = match location {
            Some(location) => location.0.clone(),
            None => vmux_profile::ProfilePaths::current()
                .application_data()
                .join("flags/installation-id"),
        };
        commands.entity(entity).insert(Location(path.clone()));
        commands.spawn((
            Operation::bundle("flags.identity.read").expect("identity read kind"),
            ChildOf(entity),
            Read { path },
            PendingRead,
        ));
    }
}

type Reads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Read,
        &'static ReadOwner,
        Option<&'static mut ReadOutcome>,
        Option<&'static BlockingTaskFailed<ReadOutcome>>,
        Has<Retried>,
    ),
    Or<(With<ReadOutcome>, With<BlockingTaskFailed<ReadOutcome>>)>,
>;

fn read(
    mut results: Reads,
    scopes: Query<(&Location, Option<&Context>), With<InstallationScope>>,
    mut commands: Commands,
) {
    for (entity, owner, request, accepted, outcome, failed, retried) in &mut results {
        let scope = owner.parent();
        let Ok((location, existing)) = scopes.get(scope) else {
            commands.entity(entity).despawn();
            continue;
        };
        if accepted.0 != Some(scope) || request.path != location.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("consumed identity read".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).despawn();
        match result {
            Ok(Some(bytes)) => {
                let identity = match std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| Uuid::parse_str(text.trim()).ok())
                {
                    Some(identity) => identity,
                    None => {
                        commands
                            .entity(scope)
                            .insert(Failure("installation identity is corrupt".into()));
                        continue;
                    }
                };
                let mut context = Context::installation(&identity.to_string());
                context.generation =
                    existing.map_or(1, |current| current.generation.saturating_add(1));
                if let Some(existing) = existing {
                    for attribute in [Attribute::Account, Attribute::Workspace] {
                        if let Some(value) = existing.attributes.get(&attribute) {
                            context.attributes.insert(attribute, value.clone());
                        }
                    }
                }
                context.attributes.insert(
                    Attribute::Platform,
                    Value::String(std::env::consts::OS.into()),
                );
                context.attributes.insert(
                    Attribute::AppVersion,
                    Value::String(env!("CARGO_PKG_VERSION").into()),
                );
                commands.entity(scope).insert(context).remove::<Failure>();
            }
            Ok(None) if !retried => {
                let identity = Uuid::new_v4().to_string();
                commands.spawn((
                    Operation::bundle("flags.identity.create").expect("identity create kind"),
                    ChildOf(scope),
                    Candidate(identity.clone()),
                    Create {
                        path: location.0.clone(),
                        identity,
                    },
                    PendingCreate,
                ));
            }
            Ok(None) => {
                commands
                    .entity(scope)
                    .insert(Failure("installation identity was not created".into()));
            }
            Err(error) => {
                commands.entity(scope).insert(Failure(error));
            }
        }
    }
}

type Creates<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Candidate,
        &'static Create,
        &'static CreateOwner,
        Option<&'static mut CreateOutcome>,
        Option<&'static BlockingTaskFailed<CreateOutcome>>,
    ),
    Or<(With<CreateOutcome>, With<BlockingTaskFailed<CreateOutcome>>)>,
>;

fn created(
    mut results: Creates,
    scopes: Query<(&Location, Option<&Context>), With<InstallationScope>>,
    mut commands: Commands,
) {
    for (entity, owner, candidate, request, accepted, outcome, failed) in &mut results {
        let scope = owner.parent();
        let Ok((location, existing)) = scopes.get(scope) else {
            commands.entity(entity).despawn();
            continue;
        };
        if accepted.0 != Some(scope) || request.path != location.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let result = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("consumed identity creation".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).despawn();
        match result {
            Ok(true) => {
                let mut context = Context::installation(&candidate.0);
                context.generation =
                    existing.map_or(1, |current| current.generation.saturating_add(1));
                if let Some(existing) = existing {
                    for attribute in [Attribute::Account, Attribute::Workspace] {
                        if let Some(value) = existing.attributes.get(&attribute) {
                            context.attributes.insert(attribute, value.clone());
                        }
                    }
                }
                context.attributes.insert(
                    Attribute::Platform,
                    Value::String(std::env::consts::OS.into()),
                );
                context.attributes.insert(
                    Attribute::AppVersion,
                    Value::String(env!("CARGO_PKG_VERSION").into()),
                );
                commands.entity(scope).insert(context).remove::<Failure>();
            }
            Ok(false) | Err(_) => {
                commands.spawn((
                    Operation::bundle("flags.identity.read").expect("identity reread kind"),
                    ChildOf(scope),
                    Retried,
                    Read {
                        path: location.0.clone(),
                    },
                    PendingRead,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    struct Fixture {
        app: App,
        scope: Entity,
    }

    impl Fixture {
        fn new(path: &std::path::Path) -> Self {
            let mut app = App::new();
            app.add_plugins((vmux_job::JobsPlugin, IdentityPlugin));
            let scope = app
                .world_mut()
                .spawn((
                    Name::new("Installation flags"),
                    InstallationScope,
                    Location(path.to_path_buf()),
                ))
                .id();
            Self { app, scope }
        }

        fn settle(&mut self) -> Result<String, String> {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                self.app.update();
                if let Some(context) = self.app.world().get::<Context>(self.scope) {
                    return Ok(context.subject.key.clone());
                }
                if let Some(failure) = self.app.world().get::<Failure>(self.scope) {
                    return Err(failure.0.clone());
                }
                assert!(
                    Instant::now() < until,
                    "installation identity did not settle"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn first_run_and_restart_keep_the_same_durable_installation_subject() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("flags/installation-id");
        let first = Fixture::new(&path).settle().unwrap();
        assert!(Uuid::parse_str(&first).is_ok());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
        assert_eq!(Fixture::new(&path).settle().unwrap(), first);
    }

    #[test]
    fn competing_writers_adopt_the_same_subject_without_overwriting_an_identity() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("installation-id");
        let mut first = Fixture::new(&path);
        let mut second = Fixture::new(&path);
        first.app.update();
        second.app.update();
        let first = first.settle().unwrap();
        assert_eq!(second.settle().unwrap(), first);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
    }

    #[test]
    fn a_corrupt_identity_preserves_its_bytes_and_never_publishes_context() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("installation-id");
        std::fs::write(&path, "corrupt previous identity").unwrap();
        let mut fixture = Fixture::new(&path);
        assert!(fixture.settle().unwrap_err().contains("corrupt"));
        assert!(fixture.app.world().get::<Context>(fixture.scope).is_none());
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "corrupt previous identity"
        );
    }
}
