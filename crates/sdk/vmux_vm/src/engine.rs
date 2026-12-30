use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use bevy_app::{App, AppExit, Plugin, PostUpdate, ScheduleRunnerPlugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_job::process::ProcessGroup;

use crate::connection::{ConnectionIssue, ConnectionPlugin};
use crate::control::ControlPlugin;
use crate::platform::MachineCommand;
use crate::process::{EnvConfig, Lease, Process, ProcessVmEnv};
use crate::storage::fs::{LocalCommand, ProcessFs};
use crate::{Settings, SettingsIo, SettingsPaths};

pub struct EnginePlugin;

impl Plugin for EnginePlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| EnvConfig::from(ProcessVmEnv));
        app.add_plugins((ConnectionPlugin, ControlPlugin))
            .configure_sets(
                Update,
                (
                    EngineSet::Prepare,
                    EngineSet::Control,
                    EngineSet::Launch,
                    EngineSet::Connect,
                    EngineSet::Observe,
                    EngineSet::Retire,
                )
                    .chain(),
            )
            .add_systems(PostUpdate, (publish, release).chain())
            .add_systems(Update, initialize.in_set(EngineSet::Prepare))
            .add_systems(Update, launch.in_set(EngineSet::Launch))
            .add_systems(Update, observe.in_set(EngineSet::Observe))
            .add_systems(Update, (retire, finish).chain().in_set(EngineSet::Retire));
    }
}

#[derive(Component)]
#[require(Phase)]
pub struct Engine;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Created,
    NetworkStarting,
    DockerStarting,
    Ready,
    Stopping,
    Stopped,
    Failed,
}

#[derive(Component, Clone, Debug)]
pub struct Failure(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct State {
    pub(crate) phase: Phase,
    pub(crate) failure: Option<String>,
    #[serde(default)]
    pub(crate) owner: Option<PathBuf>,
}

#[derive(Component)]
struct ApplicationOwner(PathBuf);

#[derive(Component)]
struct Published(State);

pub(crate) struct StateFile<'a>(pub(crate) &'a Path);

impl From<StateFile<'_>> for PathBuf {
    fn from(file: StateFile<'_>) -> Self {
        file.0.join("engine-state.json")
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EngineSet {
    Prepare,
    Control,
    Launch,
    Connect,
    Observe,
    Retire,
}

#[derive(Component)]
struct Launch(PathBuf);

#[derive(Component)]
pub(crate) struct Network;

#[derive(Component)]
pub(crate) struct Machine;

#[derive(Component)]
struct Terminating(Instant);

#[derive(Component)]
pub(crate) struct ForcedShutdown;

#[derive(Component)]
pub(crate) struct Deadline(pub(crate) Instant);

#[derive(Component)]
struct ResultSink(Sender<io::Result<()>>);

pub(crate) struct Runtime;

impl TryFrom<(Settings, PathBuf)> for Runtime {
    type Error = io::Error;

    fn try_from((settings, helper): (Settings, PathBuf)) -> io::Result<Self> {
        let (sender, receiver) = channel();
        let mut app = App::new();
        app.add_plugins((
            ScheduleRunnerPlugin::run_loop(Duration::from_millis(50)),
            EnginePlugin,
        ));
        let owner = app.world().resource::<EnvConfig>().engine_owner.clone();
        let mut engine = app.world_mut().spawn((
            Name::new("Container engine"),
            Engine,
            settings,
            Launch(helper),
            Phase::Created,
            Deadline(Instant::now() + Duration::from_secs(240)),
            ResultSink(sender),
        ));
        if let Some(owner) = owner {
            engine.insert(ApplicationOwner(owner));
        }
        app.run();
        receiver.recv().map_err(io::Error::other)??;
        Ok(Self)
    }
}

fn initialize(
    mut engines: Query<
        (
            Entity,
            &mut Settings,
            &mut Phase,
            &Launch,
            &Deadline,
            Option<&ApplicationOwner>,
        ),
        With<Engine>,
    >,
    mut commands: Commands,
) {
    for (entity, mut settings, mut phase, launcher, deadline, owner) in &mut engines {
        if *phase != Phase::Created {
            continue;
        }
        if let Err(error) = SettingsIo::try_from(&mut *settings) {
            *phase = Phase::Failed;
            commands.entity(entity).insert(Failure(error.to_string()));
            continue;
        }
        let lease = match Lease::try_from((settings.directory.as_path(), "engine.lock")) {
            Ok(lease) => lease,
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline.0 =>
            {
                continue;
            }
            Err(error) => {
                *phase = Phase::Failed;
                commands.entity(entity).insert(Failure(error.to_string()));
                continue;
            }
        };
        commands.entity(entity).insert(lease);
        let process_fs = ProcessFs::from(&settings.directory);
        if let Err(error) = <()>::try_from(&process_fs) {
            *phase = Phase::Failed;
            commands.entity(entity).insert(Failure(error.to_string()));
            continue;
        }
        if let Err(error) = SettingsIo::try_from(SettingsPaths::from(&*settings)) {
            *phase = Phase::Failed;
            commands.entity(entity).insert(Failure(error.to_string()));
            continue;
        }
        if let Err(error) = SettingsIo::try_from(&*settings) {
            *phase = Phase::Failed;
            commands.entity(entity).insert(Failure(error.to_string()));
            continue;
        }
        let published = Published(State {
            phase: Phase::NetworkStarting,
            failure: None,
            owner: owner.map(|owner| owner.0.clone()),
        });
        if let Err(error) = vmux_path::AtomicFile::write_encoded(
            PathBuf::from(StateFile(&settings.directory)),
            &published.0,
            serde_json::to_vec,
        )
        .map_err(io::Error::other)
        {
            *phase = Phase::Failed;
            commands
                .entity(entity)
                .insert(Failure(format!("publish VM ownership: {error}")));
            continue;
        }
        commands.entity(entity).insert(published);
        let network = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map(|addr| addr.port())
            .and_then(|ssh_port| {
                let helper =
                    ProcessFs::try_from((&process_fs, launcher.0.as_path(), " - Network"))?.0;
                let mut command = Command::from(LocalCommand(helper));
                command
                    .arg("network")
                    .arg(settings.directory.join("settings.ron"))
                    .arg(ssh_port.to_string());
                Process::try_from((&mut command, true))
            });
        match network {
            Ok(process) => {
                *phase = Phase::NetworkStarting;
                commands
                    .entity(entity)
                    .insert(Deadline(Instant::now() + Duration::from_secs(15)));
                commands.spawn((Name::new("VM network"), Network, ChildOf(entity), process));
            }
            Err(error) => {
                *phase = Phase::Failed;
                commands.entity(entity).insert(Failure(error.to_string()));
            }
        }
    }
}

fn launch(
    mut engines: Query<(Entity, &Settings, &Launch, &mut Phase, &Deadline), With<Engine>>,
    mut commands: Commands,
) {
    for (entity, settings, launcher, mut phase, deadline) in &mut engines {
        if *phase != Phase::NetworkStarting {
            continue;
        }
        if !SettingsPaths::from(settings).network_socket.exists() {
            if Instant::now() >= deadline.0 {
                *phase = Phase::Stopping;
                commands
                    .entity(entity)
                    .insert(Failure("network helper did not start".into()));
            }
            continue;
        }
        let configuration = settings.directory.join("settings.ron");
        let process_fs = ProcessFs::from(&settings.directory);
        let machine = ProcessFs::try_from((&process_fs, launcher.0.as_path(), " - Linux"))
            .and_then(|ProcessFs(helper)| {
                let mut command = MachineCommand::try_from((
                    helper.as_path(),
                    settings,
                    configuration.as_path(),
                ))?
                .0;
                command.env("VMUX_ENGINE_PARENT", process::id().to_string());
                Process::try_from((&mut command, false))
            });
        match machine {
            Ok(process) => {
                *phase = Phase::DockerStarting;
                commands
                    .entity(entity)
                    .insert(Deadline(Instant::now() + Duration::from_secs(240)));
                commands.spawn((Name::new("Linux VM"), Machine, ChildOf(entity), process));
            }
            Err(error) => {
                *phase = Phase::Stopping;
                commands.entity(entity).insert(Failure(error.to_string()));
            }
        }
    }
}

fn observe(
    mut processes: Query<(
        Entity,
        &ChildOf,
        &mut Process,
        Option<&Machine>,
        Option<&Network>,
    )>,
    mut engines: Query<&mut Phase, With<Engine>>,
    mut commands: Commands,
) {
    for (entity, owner, mut process, machine, network) in &mut processes {
        let result = match process.child.try_wait() {
            Ok(None) => continue,
            Ok(Some(status)) => {
                if machine.is_some() && status.success() {
                    Ok(())
                } else {
                    Err(format!(
                        "{} exited: {status}",
                        if network.is_some() {
                            "network helper"
                        } else {
                            "VM"
                        }
                    ))
                }
            }
            Err(error) => Err(error.to_string()),
        };
        commands.entity(entity).despawn();
        let Ok(mut phase) = engines.get_mut(owner.parent()) else {
            continue;
        };
        if matches!(*phase, Phase::Stopping | Phase::Stopped | Phase::Failed) {
            continue;
        }
        *phase = Phase::Stopping;
        if let Err(error) = result {
            commands.entity(owner.parent()).insert(Failure(error));
        }
    }
}

fn retire(
    mut processes: Query<(
        Entity,
        &ChildOf,
        &mut Process,
        Option<&Machine>,
        Option<&Terminating>,
    )>,
    engines: Query<(&Phase, Option<&ForcedShutdown>), With<Engine>>,
    machines: Query<&ChildOf, (With<Machine>, With<Process>)>,
    mut commands: Commands,
) {
    for (entity, owner, mut process, machine, terminating) in &mut processes {
        let Ok((phase, forced)) = engines.get(owner.parent()) else {
            continue;
        };
        if !matches!(phase, Phase::Stopping | Phase::Failed) {
            continue;
        }
        if let Some(terminating) = terminating {
            if Instant::now() >= terminating.0 {
                let result = if process.supervised {
                    ProcessGroup::try_from(process.child.id())
                        .and_then(|group| <()>::try_from(&group))
                        .and_then(|()| process.child.wait().map(|_| ()))
                } else {
                    let kill = match process.child.try_wait() {
                        Ok(Some(_)) => Ok(()),
                        Ok(None) | Err(_) => process.child.kill(),
                    };
                    kill.and_then(|()| process.child.wait().map(|_| ()))
                };
                if let Err(error) = result {
                    commands
                        .entity(owner.parent())
                        .insert(Failure(error.to_string()));
                }
            }
            continue;
        }
        if forced.is_none()
            && (machine.is_some()
                || machines
                    .iter()
                    .any(|machine| machine.parent() == owner.parent()))
        {
            continue;
        }
        let result = match process.child.try_wait() {
            Ok(None) if process.supervised => {
                process.child.stdin.take();
                Ok(())
            }
            Ok(None) => process.child.kill(),
            Ok(Some(_)) => Ok(()),
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => {
                commands
                    .entity(entity)
                    .insert(Terminating(Instant::now() + Duration::from_secs(3)));
            }
            Err(error) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.to_string()));
            }
        }
    }
}

fn finish(
    mut engines: Query<
        (
            Entity,
            &Settings,
            &mut Phase,
            Option<&Lease>,
            Option<&Failure>,
            Option<&ResultSink>,
        ),
        With<Engine>,
    >,
    processes: Query<&ChildOf, With<Process>>,
    mut exits: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    for (entity, settings, mut phase, lease, failure, sink) in &mut engines {
        if !matches!(*phase, Phase::Stopping | Phase::Failed)
            || processes.iter().any(|owner| owner.parent() == entity)
            || (lease.is_none() && sink.is_none())
        {
            continue;
        }
        let cleanup = if lease.is_some() {
            SettingsIo::try_from(SettingsPaths::from(settings)).map(|_| ())
        } else {
            Ok(())
        };
        if let Err(error) = &cleanup {
            commands.entity(entity).insert(Failure(error.to_string()));
        }
        let result = match failure {
            Some(failure) => Err(io::Error::other(failure.0.clone())),
            None => cleanup,
        };
        *phase = if result.is_ok() {
            Phase::Stopped
        } else {
            Phase::Failed
        };
        commands.entity(entity).remove::<ConnectionIssue>();
        if let Some(sink) = sink {
            let exit = if result.is_ok() {
                AppExit::Success
            } else {
                AppExit::error()
            };
            let _ = sink.0.send(result);
            commands.entity(entity).remove::<ResultSink>();
            exits.write(exit);
        }
    }
}

fn publish(
    mut engines: Query<
        (
            Entity,
            &Settings,
            &mut Phase,
            Option<&Failure>,
            Option<&ConnectionIssue>,
            Option<&Published>,
            Option<&ApplicationOwner>,
        ),
        (With<Engine>, With<Lease>),
    >,
    mut commands: Commands,
) {
    for (entity, settings, mut phase, failure, issue, previous, owner) in &mut engines {
        let message = match failure {
            Some(failure) => Some(failure.0.clone()),
            None => issue.map(|issue| issue.0.clone()),
        };
        let state = State {
            phase: *phase,
            failure: message,
            owner: owner.map(|owner| owner.0.clone()),
        };
        if previous.is_some_and(|previous| previous.0 == state) {
            continue;
        }
        let published = Published(state);
        if let Err(error) = vmux_path::AtomicFile::write_encoded(
            PathBuf::from(StateFile(&settings.directory)),
            &published.0,
            serde_json::to_vec,
        )
        .map_err(io::Error::other)
        {
            if !matches!(*phase, Phase::Stopped | Phase::Failed) {
                *phase = Phase::Stopping;
            }
            if failure.is_none() {
                commands.entity(entity).insert(Failure(error.to_string()));
            }
            continue;
        }
        commands.entity(entity).insert(published);
    }
}

fn release(
    engines: Query<(Entity, &Phase), (With<Engine>, With<Lease>)>,
    processes: Query<&ChildOf, With<Process>>,
    mut commands: Commands,
) {
    for (entity, phase) in &engines {
        if matches!(phase, Phase::Stopped | Phase::Failed)
            && !processes.iter().any(|owner| owner.parent() == entity)
        {
            commands.entity(entity).remove::<Lease>();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use vmux_test::{Driver, TempDir};

    use super::*;
    use crate::Status;

    struct Fixture {
        app: App,
        engine: Entity,
        _directory: TempDir,
    }

    impl Fixture {
        fn new(phase: Phase, deadline: Instant) -> Self {
            let directory = TempDir::new("vm").unwrap();
            let mut settings = Settings::from((directory.join("engine"), directory.path()));
            SettingsIo::try_from(&mut settings).unwrap();
            let lease = Lease::try_from((settings.directory.as_path(), "engine.lock")).unwrap();
            let mut app = App::new();
            app.add_plugins(EnginePlugin);
            let engine = app
                .world_mut()
                .spawn((
                    Name::new("Test engine"),
                    Engine,
                    settings,
                    Launch(PathBuf::from("unused")),
                    phase,
                    Deadline(deadline),
                    lease,
                ))
                .id();
            Self {
                app,
                engine,
                _directory: directory,
            }
        }

        fn network(&mut self, program: &str) {
            let mut command = Command::new("sh");
            command.args(["-c", program]);
            self.app.world_mut().spawn((
                Network,
                Name::new("Test network"),
                ChildOf(self.engine),
                Process::try_from((&mut command, false)).unwrap(),
            ));
        }

        fn machine(&mut self, program: &str) {
            let mut command = Command::new("sh");
            command.args(["-c", program]);
            self.app.world_mut().spawn((
                Machine,
                Name::new("Test machine"),
                ChildOf(self.engine),
                Process::try_from((&mut command, false)).unwrap(),
            ));
        }

        fn settle(&mut self) -> Phase {
            let engine = self.engine;
            Driver(&mut self.app)
                .drive_until(Duration::from_secs(3), |world| {
                    matches!(
                        world.get::<Phase>(engine),
                        Some(Phase::Stopped | Phase::Failed)
                    )
                })
                .expect("engine lifecycle did not settle");
            *self.app.world().get::<Phase>(engine).unwrap()
        }

        fn retired(&mut self) -> bool {
            let mut processes = self.app.world_mut().query::<&Process>();
            processes.iter(self.app.world()).next().is_none()
                && self.app.world().get::<Lease>(self.engine).is_none()
        }
    }

    #[test]
    fn startup_retries_a_probe_lease_and_requires_ownership_publication_before_launch() {
        let directory = TempDir::new("vm").unwrap();
        let mut settings = Settings::from((directory.join("engine"), directory.path()));
        SettingsIo::try_from(&mut settings).unwrap();
        fs::create_dir(settings.directory.join("engine-state.json")).unwrap();
        let lease = Lease::try_from((settings.directory.as_path(), "engine.lock")).unwrap();
        let mut app = App::new();
        app.add_plugins(EnginePlugin);
        let engine = app
            .world_mut()
            .spawn((
                Name::new("Container engine"),
                Engine,
                settings,
                Launch(PathBuf::from("unused")),
                Phase::Created,
                Deadline(Instant::now() + Duration::from_secs(240)),
                ApplicationOwner(directory.path().join("profile")),
            ))
            .id();
        app.update();
        assert_eq!(*app.world().get::<Phase>(engine).unwrap(), Phase::Created);
        assert!(app.world().get::<Failure>(engine).is_none());
        drop(lease);
        app.update();
        assert_eq!(*app.world().get::<Phase>(engine).unwrap(), Phase::Failed);
        assert!(
            app.world()
                .get::<Failure>(engine)
                .unwrap()
                .0
                .contains("publish VM ownership")
        );
        assert!(
            app.world_mut()
                .query::<&Process>()
                .iter(app.world())
                .next()
                .is_none()
        );
        assert!(app.world().get::<Lease>(engine).is_none());
    }

    #[test]
    fn network_exit_fails_startup_and_releases_the_engine_lease() {
        let mut fixture = Fixture::new(
            Phase::NetworkStarting,
            Instant::now() + Duration::from_secs(15),
        );
        fixture.network("exit 7");
        assert_eq!(fixture.settle(), Phase::Failed);
        assert!(fixture.retired());
        assert!(fixture.app.world().get::<Failure>(fixture.engine).is_some());
        let settings = fixture
            .app
            .world()
            .get::<Settings>(fixture.engine)
            .unwrap()
            .clone();
        let status = Status::from(&settings);
        assert!(!status.running);
        assert_eq!(status.phase, Phase::Failed);
        assert!(status.failure.unwrap().contains("network helper exited"));
    }

    #[test]
    fn network_timeout_reaps_the_owned_process_before_completion() {
        let mut fixture = Fixture::new(
            Phase::NetworkStarting,
            Instant::now() - Duration::from_secs(1),
        );
        fixture.network("exec sleep 60");
        assert_eq!(fixture.settle(), Phase::Failed);
        assert!(fixture.retired());
    }

    #[test]
    fn an_unresponsive_network_supervisor_is_killed_after_its_grace_deadline() {
        let mut fixture = Fixture::new(Phase::Stopping, Instant::now() + Duration::from_secs(60));
        let mut command = Command::new("sh");
        command.args(["-c", "exec sleep 60"]);
        let network = fixture
            .app
            .world_mut()
            .spawn((
                Network,
                ChildOf(fixture.engine),
                Process::try_from((&mut command, true)).unwrap(),
            ))
            .id();
        fixture.app.update();
        assert_eq!(
            *fixture.app.world().get::<Phase>(fixture.engine).unwrap(),
            Phase::Stopping
        );
        assert!(
            fixture
                .app
                .world_mut()
                .get_mut::<Process>(network)
                .unwrap()
                .child
                .try_wait()
                .unwrap()
                .is_none()
        );
        fixture
            .app
            .world_mut()
            .get_mut::<Terminating>(network)
            .unwrap()
            .0 = Instant::now();
        assert_eq!(fixture.settle(), Phase::Stopped);
        assert!(fixture.retired());
    }

    #[test]
    fn successful_machine_exit_retires_network_before_stopped() {
        let mut fixture = Fixture::new(
            Phase::DockerStarting,
            Instant::now() + Duration::from_secs(240),
        );
        fixture.network("exec sleep 60");
        fixture.machine("exit 0");
        assert_eq!(fixture.settle(), Phase::Stopped);
        assert!(fixture.retired());
        assert!(fixture.app.world().get::<Failure>(fixture.engine).is_none());
    }
}
