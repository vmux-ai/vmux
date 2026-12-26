use std::io;
use std::path::{Path, PathBuf};
use std::task::Waker;

use bevy_app::{App, AppExit, Last, Plugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::{IoTaskPool, Task, TaskPoolBuilder};
use vmux_ecs::service::{Restarting, ShutdownSet};
use vmux_ecs::{
    JobWake, OperationBundle, OperationCompleted, OperationState, OperationTarget, TaskPoll,
};
use vmux_vm::{EngineClient, Owner, Settings, Status};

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
        app.add_plugins(vmux_runner::WinitWakePlugin)
            .add_plugins((EngineControlPlugin, ContainerOperationsPlugin))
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
            owner: Owner::new(vmux_profile::ProfilePaths::current().profile()),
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
    lifetime.owner.cancel();
    for settings in &configured {
        if let Err(error) = EngineClient::new(settings.clone()).stop_owned(&lifetime.owner) {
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
struct Mutation {
    starting: bool,
    stopping: bool,
}

#[derive(Component)]
struct ControlTask<R: Send + Sync + 'static>(Task<io::Result<R>>);

#[derive(Component)]
struct RequestOwner(Owner);

#[derive(SystemParam)]
struct Admission<'w, 's> {
    busy: Query<'w, 's, &'static Busy>,
    owners: Query<'w, 's, &'static RequestOwner>,
    wake: Option<Res<'w, JobWake>>,
    lifetime: Single<'w, 's, &'static Lifetime>,
    commands: Commands<'w, 's>,
}

impl Admission<'_, '_> {
    pub(super) fn execute_start(
        request: &Start,
        helper: &Path,
        owner: &Owner,
    ) -> io::Result<Started> {
        let client = EngineClient::new(request.target.settings.clone());
        let status = match request.ownership {
            Ownership::Independent => client.start(helper)?,
            Ownership::Application => client.start_owned(helper, owner)?,
        };
        Ok(Started(status))
    }

    fn accept<R: Send + Sync + 'static>(
        &mut self,
        entity: Entity,
        target: &Target,
        name: &'static str,
        mutation: Option<Mutation>,
    ) -> Option<(Entity, PathBuf, Owner, Option<Waker>)> {
        if let Some(mutation) = mutation
            && let Ok(busy) = self.busy.get(entity)
        {
            if mutation.stopping && busy.starting {
                if let Ok(owner) = self.owners.get(busy.operation) {
                    owner.0.cancel();
                }
            } else {
                self.commands.trigger(Finished::<R> {
                    entity: target.reply,
                    result: Err("An engine operation is already running".into()),
                    mutates: true,
                    requester: target.requester,
                });
                return None;
            }
        }
        let helper = match std::env::current_exe() {
            Ok(path) => path.with_file_name("vmux_vm"),
            Err(error) => {
                self.commands.trigger(Finished::<R> {
                    entity: target.reply,
                    result: Err(error.to_string()),
                    mutates: mutation.is_some(),
                    requester: target.requester,
                });
                return None;
            }
        };
        let operation = match OperationBundle::try_new(name) {
            Ok(operation) => operation,
            Err(error) => {
                self.commands.trigger(Finished::<R> {
                    entity: target.reply,
                    result: Err(error.to_string()),
                    mutates: mutation.is_some(),
                    requester: target.requester,
                });
                return None;
            }
        };
        let owner = self.lifetime.owner.operation();
        let mut operation = self.commands.spawn((
            Name::new(name),
            operation,
            OperationTarget::new(entity),
            target.clone(),
            RequestOwner(owner.clone()),
        ));
        operation.insert(OperationState::Running);
        if let Some(mutation) = mutation {
            operation.insert(mutation);
        }
        let operation = operation.id();
        if let Some(mutation) = mutation {
            self.commands.entity(entity).insert(Busy {
                starting: mutation.starting,
                stopping: mutation.stopping,
                operation,
            });
        }
        Some((
            operation,
            helper,
            owner,
            self.wake.as_deref().map(|wake: &JobWake| wake.0.clone()),
        ))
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
    use std::io::{Read, Write};
    use std::time::Duration;
    use vmux_test::{TestDriver, TestTempDir};

    #[test]
    fn stop_supersedes_start_without_accepting_its_old_completion() {
        let directory = TestTempDir::new("vc").unwrap();
        let mut settings = Settings::new(directory.join("engine"), directory.path());
        vmux_vm::SettingsIo::validate(&mut settings).unwrap();
        let lease = std::fs::File::create(settings.directory.join("start.lock")).unwrap();
        lease.lock().unwrap();
        let mut app = App::new();
        app.add_plugins((vmux_ecs::OperationPlugin, ControlPlugin));
        let target = app.world_mut().spawn_empty().id();
        let owner = app
            .world_mut()
            .query::<&Lifetime>()
            .single(app.world())
            .unwrap()
            .owner
            .operation();
        let status = EngineClient::new(settings.clone()).status();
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
        let error = EngineClient::new(settings)
            .start_owned(Path::new("unused"), &owner)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        TestDriver(&mut app)
            .drive_until(Duration::from_secs(2), |world| {
                world.get::<ControlTask<Started>>(old).is_none()
            })
            .unwrap();
        assert_eq!(
            app.world().get::<Busy>(target).unwrap().operation,
            replacement
        );
        drop(lease);
        TestDriver(&mut app)
            .drive_until(Duration::from_secs(2), |world| {
                world.get::<Busy>(target).is_none()
            })
            .unwrap();
    }

    #[test]
    fn application_cancellation_cannot_cancel_an_independent_cli_start() {
        let directory = TestTempDir::new("vc").unwrap();
        let mut settings = Settings::new(directory.join("engine"), directory.path());
        settings.cpus = 0;
        let owner = Owner::new(directory.join("profile"));
        owner.cancel();
        let application = Admission::execute_start(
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
        );
        let Err(application) = application else {
            panic!("cancelled application start was accepted");
        };
        assert_eq!(application.kind(), io::ErrorKind::Interrupted);
        let independent = Admission::execute_start(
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
        );
        let Err(independent) = independent else {
            panic!("invalid resource configuration was accepted");
        };
        assert_eq!(
            independent.kind(),
            if <crate::platform::Host as crate::platform::ContainerPlatform>::supports_container_vm(
            ) {
                io::ErrorKind::InvalidInput
            } else {
                io::ErrorKind::Unsupported
            }
        );
    }

    #[test]
    fn quitting_a_restarted_gui_stops_configured_owned_engines_without_a_new_start() {
        for restarting in [false, true] {
            let temp = TestTempDir::new("vc").unwrap();
            let profile = temp.create_dir("profile").unwrap().canonicalize().unwrap();
            let mut settings = Settings::new(temp.join("engine"), temp.path());
            vmux_vm::SettingsIo::validate(&mut settings).unwrap();
            let lease = std::fs::File::create(settings.directory.join("engine.lock")).unwrap();
            lease.lock().unwrap();
            std::fs::write(
                settings.directory.join("engine-state.json"),
                serde_json::to_vec(
                    &serde_json::json!({"phase":"ready", "failure":null, "owner":profile}),
                )
                .unwrap(),
            )
            .unwrap();
            let listener = std::os::unix::net::UnixListener::bind(
                vmux_vm::SettingsPaths::from(&settings).control_socket,
            )
            .unwrap();
            listener.set_nonblocking(true).unwrap();
            let server = std::thread::spawn(move || {
                if restarting {
                    std::thread::sleep(Duration::from_millis(50));
                    assert!(
                        matches!(listener.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
                    );
                } else {
                    let deadline = std::time::Instant::now() + Duration::from_secs(2);
                    let mut stream = loop {
                        match listener.accept() {
                            Ok((stream, _)) => break stream,
                            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                                assert!(
                                    std::time::Instant::now() < deadline,
                                    "Quit did not stop its configured VM"
                                );
                                std::thread::sleep(Duration::from_millis(10));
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
                    owner: Owner::new(profile),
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
