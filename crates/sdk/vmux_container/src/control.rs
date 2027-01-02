use std::env;
use std::io;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use bevy_app::{App, AppExit, Last, Plugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use bevy_tasks::{IoTaskPool, Task, TaskPoolBuilder};
use vmux_ecs::{
    JobWake, OperationBundle, OperationCompleted, OperationState, OperationTarget, TaskPoll,
};
use vmux_transport::{Restarting, ShutdownSet};
use vmux_vm::{OwnedShutdown, Owner, Settings, Status};

use self::containers::ContainerOperationsPlugin;
use self::engine::EngineControlPlugin;

mod containers;
mod engine;

pub(crate) struct ControlPlugin;

impl Plugin for ControlPlugin {
    fn build(&self, app: &mut App) {
        IoTaskPool::get_or_init(|| {
            TaskPoolBuilder::new()
                .num_threads(2)
                .thread_name("Container I/O".into())
                .build()
        });
        app.add_plugins((EngineControlPlugin, ContainerOperationsPlugin))
            .add_systems(Last, shutdown.before(ShutdownSet))
            .add_systems(
                Update,
                (
                    poll::<Started>,
                    poll::<Stopped>,
                    poll::<StatusRead>,
                    poll::<LogText>,
                    poll::<Configured>,
                    poll::<Changed>,
                )
                    .in_set(ControlSet::Complete),
            );
        if app
            .world_mut()
            .query::<&Lifetime>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Container lifetime"), Lifetime::default()));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ControlSet {
    Complete,
}

#[derive(Component)]
struct Lifetime {
    owner: Owner,
}

impl Default for Lifetime {
    fn default() -> Self {
        Self {
            owner: Owner::from(PathBuf::from(vmux_profile::StateDirectory(
                &vmux_profile::Paths::from(()),
            ))),
        }
    }
}

fn shutdown(
    mut exits: PopulatedMessageReader<AppExit>,
    restarting: Option<Res<Restarting>>,
    lifetime: Single<&Lifetime>,
    configured: Query<&Settings, With<crate::host::EngineView>>,
) {
    let _ = exits.read().count();
    if restarting.is_some() {
        return;
    }
    lifetime.owner.cancelled.store(true, Ordering::Release);
    for settings in &configured {
        if let Err(error) = OwnedShutdown::try_from((settings, &lifetime.owner)) {
            tracing::error!(%error, "application-owned VM shutdown failed");
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Ownership {
    Independent,
    Application,
}

#[derive(Component, Clone)]
pub(crate) struct Target {
    pub(crate) reply: Entity,
    pub(crate) settings: Settings,
    pub(crate) requester: Entity,
}

#[derive(EntityEvent)]
pub(crate) struct Start {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
    pub(crate) ownership: Ownership,
}

#[derive(EntityEvent)]
pub(crate) struct Stop {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
}

#[derive(EntityEvent)]
pub(crate) struct Inspect {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
}

#[derive(EntityEvent)]
pub(crate) struct ReadLogs {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
}

#[derive(EntityEvent)]
pub(crate) struct Configure {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
}

#[derive(EntityEvent)]
pub(crate) struct StartContainers {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
    pub(crate) ids: Vec<String>,
}

#[derive(EntityEvent)]
pub(crate) struct StopContainers {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
    pub(crate) ids: Vec<String>,
}

#[derive(EntityEvent)]
pub(crate) struct RestartContainers {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
    pub(crate) ids: Vec<String>,
}

#[derive(EntityEvent)]
pub(crate) struct RemoveContainers {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) target: Target,
    pub(crate) ids: Vec<String>,
}

#[derive(EntityEvent)]
pub(crate) struct Finished<R: Send + Sync + 'static> {
    #[event_target]
    pub(crate) entity: Entity,
    pub(crate) result: Result<R, String>,
    pub(crate) mutates: bool,
    pub(crate) requester: Entity,
}

#[derive(Component, Clone)]
pub(crate) struct Started(pub(crate) Status);
#[derive(Component, Clone)]
pub(crate) struct Stopped(pub(crate) Status);
#[derive(Component, Clone)]
pub(crate) struct StatusRead(pub(crate) Status);
#[derive(Component, Clone)]
pub(crate) struct LogText(pub(crate) String);
#[derive(Component, Clone)]
pub(crate) struct Configured(pub(crate) Settings);
#[derive(Component, Clone)]
pub(crate) struct Changed;

#[derive(Component)]
pub(crate) struct Busy {
    pub(crate) starting: bool,
    pub(crate) stopping: bool,
    operation: Entity,
}

#[derive(Component, Clone, Copy)]
pub(super) struct Mutation {
    starting: bool,
    stopping: bool,
}

#[derive(Component)]
struct ControlTask<R: Send + Sync + 'static>(Task<io::Result<R>>);

#[derive(Component)]
struct RequestOwner(Owner);

impl TryFrom<(&Start, &Path, &Owner)> for Started {
    type Error = io::Error;

    fn try_from((request, helper, owner): (&Start, &Path, &Owner)) -> io::Result<Self> {
        let status = match request.ownership {
            Ownership::Independent => Status::try_from((&request.target.settings, helper))?,
            Ownership::Application => Status::try_from((&request.target.settings, helper, owner))?,
        };
        Ok(Self(status))
    }
}

pub(super) struct AdmitOperation<R, F> {
    pub(super) entity: Entity,
    pub(super) target: Target,
    pub(super) name: &'static str,
    pub(super) mutation: Option<Mutation>,
    pub(super) work: F,
    pub(super) result: PhantomData<R>,
}

impl<R, F> Command for AdmitOperation<R, F>
where
    R: Send + Sync + 'static,
    F: FnOnce(PathBuf, Owner) -> io::Result<R> + Send + 'static,
{
    type Out = ();

    fn apply(self, world: &mut World) {
        let Self {
            entity,
            target,
            name,
            mutation,
            work,
            ..
        } = self;
        if let Some(mutation) = mutation
            && let Some(busy) = world.get::<Busy>(entity)
        {
            if mutation.stopping && busy.starting {
                let active_operation = busy.operation;
                if let Some(owner) = world.get::<RequestOwner>(active_operation) {
                    owner.0.cancelled.store(true, Ordering::Release);
                }
            } else {
                world.trigger(Finished::<R> {
                    entity: target.reply,
                    result: Err("An engine operation is already running".into()),
                    mutates: true,
                    requester: target.requester,
                });
                return;
            }
        }
        let helper = match env::current_exe() {
            Ok(path) => path.with_file_name("vmux_vm"),
            Err(error) => {
                world.trigger(Finished::<R> {
                    entity: target.reply,
                    result: Err(error.to_string()),
                    mutates: mutation.is_some(),
                    requester: target.requester,
                });
                return;
            }
        };
        let operation = match OperationBundle::try_new(name) {
            Ok(operation) => operation,
            Err(error) => {
                world.trigger(Finished::<R> {
                    entity: target.reply,
                    result: Err(error.to_string()),
                    mutates: mutation.is_some(),
                    requester: target.requester,
                });
                return;
            }
        };
        let Ok(lifetime) = world.query::<&Lifetime>().single(world) else {
            return;
        };
        let owner = Owner::from(&lifetime.owner);
        let wake = world.get_resource::<JobWake>().map(|wake| wake.0.clone());
        let task_owner = owner.clone();
        let task = IoTaskPool::get().spawn(async move {
            let result = work(helper, task_owner);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        let mut spawned = world.spawn((
            Name::new(name),
            operation,
            OperationTarget::new(entity),
            target,
            RequestOwner(owner),
            ControlTask(task),
        ));
        spawned.insert(OperationState::Running);
        if let Some(mutation) = mutation {
            spawned.insert(mutation);
        }
        let operation_entity = spawned.id();
        if let Some(mutation) = mutation {
            world.entity_mut(entity).insert(Busy {
                starting: mutation.starting,
                stopping: mutation.stopping,
                operation: operation_entity,
            });
        }
    }
}

fn poll<R: Component + Clone>(
    mut operations: Query<(
        Entity,
        &OperationTarget,
        &Target,
        Option<&Mutation>,
        &mut ControlTask<R>,
    )>,
    busy: Query<&Busy>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, operation_target, target, mutation, mut task) in &mut operations {
        let Some(result) = poll.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(ControlTask<R>, RequestOwner)>();
        let current = mutation.is_none()
            || busy
                .get(operation_target.entity())
                .is_ok_and(|busy| busy.operation == entity);
        if mutation.is_some() && current {
            commands.entity(operation_target.entity()).remove::<Busy>();
        }
        let result = result.map_err(|error| error.to_string());
        if let Ok(value) = &result {
            commands.entity(entity).insert(value.clone());
        }
        let completion = match &result {
            Ok(_) => Ok(()),
            Err(error) => Err(error.clone()),
        };
        commands.trigger(OperationCompleted {
            entity,
            result: completion,
        });
        if !current {
            continue;
        }
        commands.trigger(Finished {
            entity: target.reply,
            result,
            mutates: mutation.is_some(),
            requester: target.requester,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::thread;
    use std::time::{Duration, Instant};
    use vmux_test::{Driver, TempDir};

    #[test]
    fn stop_supersedes_start_without_accepting_its_old_completion() {
        let directory = TempDir::new("vc").unwrap();
        let mut settings = Settings::from((directory.join("engine"), directory.path()));
        vmux_vm::SettingsIo::try_from(&mut settings).unwrap();
        let lease = fs::File::create(settings.directory.join("start.lock")).unwrap();
        lease.lock().unwrap();
        let mut app = App::new();
        app.add_plugins((vmux_ecs::OperationPlugin, ControlPlugin));
        let target = app.world_mut().spawn_empty().id();
        let owner = Owner::from(
            &app.world_mut()
                .query::<&Lifetime>()
                .single(app.world())
                .unwrap()
                .owner,
        );
        let status = Status::from(&settings);
        let old = app
            .world_mut()
            .spawn((
                OperationBundle::try_new("container.start").unwrap(),
                OperationTarget::new(target),
                Target {
                    reply: target,
                    requester: target,
                    settings: settings.clone(),
                },
                Mutation {
                    starting: true,
                    stopping: false,
                },
                RequestOwner(owner.clone()),
                ControlTask(IoTaskPool::get().spawn(async move { Ok(Started(status)) })),
            ))
            .insert(OperationState::Running)
            .id();
        app.world_mut().entity_mut(target).insert(Busy {
            starting: true,
            stopping: false,
            operation: old,
        });
        app.world_mut().trigger(Stop {
            entity: target,
            target: Target {
                reply: target,
                requester: target,
                settings: settings.clone(),
            },
        });
        app.world_mut().flush();
        let replacement = app.world().get::<Busy>(target).unwrap().operation;
        assert_ne!(replacement, old);
        let error = Status::try_from((&settings, Path::new("unused"), &owner)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        Driver(&mut app)
            .drive_until(Duration::from_secs(2), |world| {
                world.get::<ControlTask<Started>>(old).is_none()
            })
            .unwrap();
        assert_eq!(
            app.world().get::<Busy>(target).unwrap().operation,
            replacement
        );
        drop(lease);
        Driver(&mut app)
            .drive_until(Duration::from_secs(2), |world| {
                world.get::<Busy>(target).is_none()
            })
            .unwrap();
    }

    #[test]
    fn application_cancellation_cannot_cancel_an_independent_cli_start() {
        let directory = TempDir::new("vc").unwrap();
        let mut settings = Settings::from((directory.join("engine"), directory.path()));
        settings.cpus = 0;
        let owner = Owner::from(directory.join("profile"));
        owner.cancelled.store(true, Ordering::Release);
        let application = Started::try_from((
            &Start {
                entity: Entity::PLACEHOLDER,
                target: Target {
                    reply: Entity::PLACEHOLDER,
                    requester: Entity::PLACEHOLDER,
                    settings: settings.clone(),
                },
                ownership: Ownership::Application,
            },
            Path::new("unused helper"),
            &owner,
        ));
        let Err(application) = application else {
            panic!("cancelled application start was accepted");
        };
        assert_eq!(application.kind(), io::ErrorKind::Interrupted);
        let independent = Started::try_from((
            &Start {
                entity: Entity::PLACEHOLDER,
                target: Target {
                    reply: Entity::PLACEHOLDER,
                    requester: Entity::PLACEHOLDER,
                    settings,
                },
                ownership: Ownership::Independent,
            },
            Path::new("unused helper"),
            &owner,
        ));
        let Err(independent) = independent else {
            panic!("invalid resource configuration was accepted");
        };
        assert_eq!(
            independent.kind(),
            if crate::platform::SUPPORTS_CONTAINER_VM {
                io::ErrorKind::InvalidInput
            } else {
                io::ErrorKind::Unsupported
            }
        );
    }

    #[test]
    fn quitting_a_restarted_gui_stops_configured_owned_engines_without_a_new_start() {
        for restarting in [false, true] {
            let temp = TempDir::new("vc").unwrap();
            let profile = temp.create_dir("profile").unwrap().canonicalize().unwrap();
            let mut settings = Settings::from((temp.join("engine"), temp.path()));
            vmux_vm::SettingsIo::try_from(&mut settings).unwrap();
            let lease = fs::File::create(settings.directory.join("engine.lock")).unwrap();
            lease.lock().unwrap();
            fs::write(
                settings.directory.join("engine-state.json"),
                serde_json::to_vec(
                    &serde_json::json!({"phase":"ready", "failure":null, "owner":profile}),
                )
                .unwrap(),
            )
            .unwrap();
            let listener =
                UnixListener::bind(vmux_vm::SettingsPaths::from(&settings).control_socket).unwrap();
            listener.set_nonblocking(true).unwrap();
            let server = thread::spawn(move || {
                if restarting {
                    thread::sleep(Duration::from_millis(50));
                    assert!(
                        matches!(listener.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
                    );
                } else {
                    let deadline = Instant::now() + Duration::from_secs(2);
                    let mut stream = loop {
                        match listener.accept() {
                            Ok((stream, _)) => break stream,
                            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                                assert!(
                                    Instant::now() < deadline,
                                    "Quit did not stop its configured VM"
                                );
                                thread::sleep(Duration::from_millis(10));
                            }
                            Err(error) => panic!("accept shutdown: {error}"),
                        }
                    };
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut request = [0; 5];
                    stream.read_exact(&mut request).unwrap();
                    assert_eq!(&request, b"STOP\n");
                    stream.write_all(b"STOPPING\n").unwrap();
                }
                drop(lease);
            });
            let mut app = App::new();
            app.world_mut().spawn((
                Name::new("Container lifetime"),
                Lifetime {
                    owner: Owner::from(profile),
                },
            ));
            app.add_plugins((vmux_ecs::OperationPlugin, ControlPlugin))
                .add_message::<AppExit>();
            app.world_mut().spawn((crate::host::EngineView, settings));
            if restarting {
                app.insert_resource(Restarting);
            }
            app.world_mut().write_message(AppExit::Success);
            app.world_mut().run_schedule(Last);
            server.join().unwrap();
        }
    }
}
