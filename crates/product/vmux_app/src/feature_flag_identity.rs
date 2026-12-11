use std::fs::OpenOptions;
use std::io::{ErrorKind, Read as _, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::Operation;
use vmux_feature::flag::{Attribute, Context, ContextFailure as Failure, Value};
use vmux_feature::{InstallationScope, Set};
use vmux_job::{Job, JobOwner, JobOwnerOps, JobPlugin, JobRequest, JobResult, JobSet};

use crate::feature_flags::Configured;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Component)]
#[component(immutable)]
struct Read {
    path: PathBuf,
}

impl Job for Read {
    type Output = Result<Option<Vec<u8>>, String>;

    fn run(self) -> Self::Output {
        let run = || -> std::io::Result<Option<Vec<u8>>> {
            let parent = self
                .path
                .parent()
                .ok_or_else(|| std::io::Error::other("installation identity needs a parent"))?;
            std::fs::create_dir_all(parent)?;
            let mut lock_options = OpenOptions::new();
            lock_options
                .read(true)
                .write(true)
                .create(true)
                .truncate(false);
            #[cfg(unix)]
            lock_options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let lock = lock_options.open(parent.join("installation.lock"))?;
            if !lock.metadata()?.file_type().is_file() {
                return Err(std::io::Error::new(
                    ErrorKind::InvalidInput,
                    "installation lock must be a regular file",
                ));
            }
            while let Err(error) = lock.lock_shared() {
                if error.kind() != ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            let _lock = lock;
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let file = match options.open(&self.path) {
                Ok(file) => file,
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error),
            };
            if !file.metadata()?.file_type().is_file() {
                return Err(std::io::Error::new(
                    ErrorKind::InvalidInput,
                    "installation identity must be a regular file",
                ));
            }
            let mut bytes = Vec::new();
            (&file).take(129).read_to_end(&mut bytes)?;
            if bytes.len() > 128 {
                return Err(std::io::Error::other(
                    "installation identity exceeds 128 bytes",
                ));
            }
            file.sync_all()?;
            OpenOptions::new().read(true).open(parent)?.sync_all()?;
            Ok(Some(bytes))
        };
        run().map_err(|error| error.to_string())
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
struct Create {
    path: PathBuf,
    identity: String,
}

impl Job for Create {
    type Output = Result<bool, String>;

    fn run(self) -> Self::Output {
        let run = || -> std::io::Result<bool> {
            let parent = self
                .path
                .parent()
                .ok_or_else(|| std::io::Error::other("installation identity needs a parent"))?;
            std::fs::create_dir_all(parent)?;
            let mut lock_options = OpenOptions::new();
            lock_options
                .read(true)
                .write(true)
                .create(true)
                .truncate(false);
            #[cfg(unix)]
            lock_options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let lock = lock_options.open(parent.join("installation.lock"))?;
            if !lock.metadata()?.file_type().is_file() {
                return Err(std::io::Error::new(
                    ErrorKind::InvalidInput,
                    "installation lock must be a regular file",
                ));
            }
            while let Err(error) = lock.lock() {
                if error.kind() != ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            let _lock = lock;
            match std::fs::symlink_metadata(&self.path) {
                Ok(_) => return Ok(false),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let temp_path =
                parent.join(format!(".installation-id.{}.{seq}.tmp", std::process::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW);
            let mut temp_file = options.open(&temp_path)?;
            let result = (|| {
                temp_file.write_all(self.identity.as_bytes())?;
                temp_file.sync_all()?;
                drop(temp_file);
                std::fs::rename(&temp_path, &self.path)?;
                OpenOptions::new().read(true).open(parent)?.sync_all()?;
                Ok(true)
            })();
            if result.is_err() {
                let _ = std::fs::remove_file(&temp_path);
            }
            result
        };
        run().map_err(|error| error.to_string())
    }
}

pub(crate) struct IdentityPlugin;

impl bevy_app::Plugin for IdentityPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((JobPlugin::<Read>::default(), JobPlugin::<Create>::default()))
            .add_systems(Startup, start.after(Configured))
            .add_systems(
                Update,
                (read, created)
                    .chain()
                    .after(JobSet::Apply)
                    .before(Set::Evaluate),
            );
    }
}

#[derive(Component)]
pub(crate) struct Location(pub(crate) PathBuf);

#[derive(Component)]
struct Candidate(String);

#[derive(Component)]
struct Retried;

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
            Read { path: path.clone() },
            JobRequest(Read { path }),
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
        &'static JobOwner<Read>,
        &'static mut JobResult<Read>,
        Has<Retried>,
    ),
>;

fn read(
    mut results: Reads,
    scopes: Query<(&Location, Option<&Context>), With<InstallationScope>>,
    mut commands: Commands,
) {
    for (entity, owner, request, accepted, mut result, retried) in &mut results {
        let scope = owner.parent();
        let Ok((location, existing)) = scopes.get(scope) else {
            commands.entity(entity).despawn();
            continue;
        };
        if !JobOwnerOps(accepted).accepts(Some(owner)) || request.path != location.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let result = match std::mem::replace(&mut result.0, Err("consumed identity read".into())) {
            Ok(result) => result,
            Err(error) => Err(error),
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
                        identity: identity.clone(),
                    },
                    JobRequest(Create {
                        path: location.0.clone(),
                        identity,
                    }),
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
        &'static JobOwner<Create>,
        &'static mut JobResult<Create>,
    ),
>;

fn created(
    mut results: Creates,
    scopes: Query<(&Location, Option<&Context>), With<InstallationScope>>,
    mut commands: Commands,
) {
    for (entity, owner, candidate, request, accepted, mut result) in &mut results {
        let scope = owner.parent();
        let Ok((location, existing)) = scopes.get(scope) else {
            commands.entity(entity).despawn();
            continue;
        };
        if !JobOwnerOps(accepted).accepts(Some(owner)) || request.path != location.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let result =
            match std::mem::replace(&mut result.0, Err("consumed identity creation".into())) {
                Ok(result) => result,
                Err(error) => Err(error),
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
                    JobRequest(Read {
                        path: location.0.clone(),
                    }),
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
            app.add_plugins(IdentityPlugin);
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
