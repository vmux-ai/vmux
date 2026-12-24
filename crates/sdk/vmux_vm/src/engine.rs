use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use bevy_app::{App, AppExit, Plugin, PostUpdate, ScheduleRunnerPlugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::connection::{ConnectionIssue, ConnectionPlugin};
use crate::control::ControlPlugin;
use crate::platform::{Platform, VmPlatform};
use crate::process::{Lease, Process, ProcessVmEnv, VmEnvConfig};
use crate::storage::fs::ProcessFs;
use crate::{Settings, SettingsIo, SettingsPaths};

pub struct EnginePlugin;

impl Plugin for EnginePlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| VmEnvConfig::from(ProcessVmEnv));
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

impl StateFile<'_> {
    pub(crate) fn path(self) -> PathBuf {
        self.0.join("engine-state.json")
    }

    fn write(self, state: &State) -> io::Result<()> {
        vmux_path::AtomicFile::write_encoded(self.path(), state, serde_json::to_vec)
            .map_err(io::Error::other)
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

pub(crate) struct Runtime {
    settings: Settings,
    helper: PathBuf,
}

impl Runtime {
    pub(crate) fn new(settings: Settings, helper: PathBuf) -> Self {
        Self { settings, helper }
    }

    fn bundle(self) -> impl Bundle {
        (
            Name::new("Container engine"),
            Engine,
            self.settings,
            Launch(self.helper),
            Phase::Created,
            Deadline(Instant::now() + Duration::from_secs(240)),
        )
    }

    pub(crate) fn run(self) -> io::Result<()> {
        let (sender, receiver) = channel();
        let mut app = App::new();
        app.add_plugins((
            ScheduleRunnerPlugin::run_loop(Duration::from_millis(50)),
            EnginePlugin,
        ));
        let owner = app.world().resource::<VmEnvConfig>().engine_owner.clone();
        let mut engine = app.world_mut().spawn((self.bundle(), ResultSink(sender)));
        if let Some(owner) = owner {
            engine.insert(ApplicationOwner(owner));
        }
        app.run();
        receiver.recv().map_err(io::Error::other)?
    }
}

type InitializingEngines<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Settings,
        &'static mut Phase,
        &'static Launch,
        &'static Deadline,
        Option<&'static ApplicationOwner>,
    ),
    With<Engine>,
>;

fn initialize(mut engines: InitializingEngines, mut commands: Commands) {
    for (entity, mut settings, mut phase, launcher, deadline, owner) in &mut engines {
        if *phase != Phase::Created {
            continue;
        }
        if let Err(error) = SettingsIo::validate(&mut settings) {
            *phase = Phase::Failed;
            commands.entity(entity).insert(Failure(error.to_string()));
            continue;
        }
        let lease = match Lease::new(&settings.directory, "engine.lock") {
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
        let process_fs = ProcessFs::new(&settings.directory);
        if let Err(error) = process_fs.retired() {
            *phase = Phase::Failed;
            commands.entity(entity).insert(Failure(error.to_string()));
            continue;
        }
        if let Err(error) = SettingsIo::clean_sockets(&settings) {
            *phase = Phase::Failed;
            commands.entity(entity).insert(Failure(error.to_string()));
            continue;
        }
        if let Err(error) = SettingsIo::save(&settings) {
            *phase = Phase::Failed;
            commands.entity(entity).insert(Failure(error.to_string()));
            continue;
        }
        let published = Published(State {
            phase: Phase::NetworkStarting,
            failure: None,
            owner: owner.map(|owner| owner.0.clone()),
        });
        if let Err(error) = StateFile(&settings.directory).write(&published.0) {
            *phase = Phase::Failed;
            commands
                .entity(entity)
                .insert(Failure(format!("publish VM ownership: {error}")));
            continue;
        }
        commands.entity(entity).insert(published);
        let network = ProcessFs::reserve_loopback_port().and_then(|ssh_port| {
            Process::new(
                Command::new(process_fs.named_helper(&launcher.0, " - Network")?)
                    .arg("network")
                    .arg(settings.directory.join("settings.ron"))
                    .arg(ssh_port.to_string()),
                true,
            )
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
        let machine = ProcessFs::new(&settings.directory)
            .named_helper(&launcher.0, " - Linux")
            .and_then(|helper| {
                let mut command = Platform::machine_command(&helper, settings, &configuration)?;
                command.env("VMUX_ENGINE_PARENT", std::process::id().to_string());
                Process::new(&mut command, false)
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

type ObservedProcesses<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static mut Process,
        Option<&'static Machine>,
        Option<&'static Network>,
    ),
>;

fn observe(
    mut processes: ObservedProcesses,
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

type RetiringProcesses<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static mut Process,
        Option<&'static Machine>,
        Option<&'static Terminating>,
    ),
>;

fn retire(
    mut processes: RetiringProcesses,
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
                    vmux_job::process::ProcessGroup::of(process.child.id())
                        .and_then(|group| group.kill())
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

type CompletingEngines<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Settings,
        &'static mut Phase,
        Option<&'static Lease>,
        Option<&'static Failure>,
        Option<&'static ResultSink>,
    ),
    With<Engine>,
>;

fn finish(
    mut engines: CompletingEngines,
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
            SettingsIo::clean_sockets(settings)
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

type PublishedEngines<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Settings,
        &'static mut Phase,
        Option<&'static Failure>,
        Option<&'static ConnectionIssue>,
        Option<&'static Published>,
        Option<&'static ApplicationOwner>,
    ),
    (With<Engine>, With<Lease>),
>;

fn publish(mut engines: PublishedEngines, mut commands: Commands) {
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
        if let Err(error) = StateFile(&settings.directory).write(&published.0) {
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

type LeasedEngines<'w, 's> = Query<'w, 's, (Entity, &'static Phase), (With<Engine>, With<Lease>)>;

fn release(
    engines: LeasedEngines,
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
    use super::*;
    use crate::EngineClient;

    struct Fixture {
        app: App,
        engine: Entity,
        _directory: tempfile::TempDir,
    }

    impl Fixture {
        fn new(phase: Phase, deadline: Instant) -> Self {
            let directory = tempfile::tempdir().unwrap();
            let mut settings = Settings::new(directory.path().join("engine"), directory.path());
            SettingsIo::validate(&mut settings).unwrap();
            let lease = Lease::new(&settings.directory, "engine.lock").unwrap();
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
                Process::new(&mut command, false).unwrap(),
            ));
        }

        fn machine(&mut self, program: &str) {
            let mut command = Command::new("sh");
            command.args(["-c", program]);
            self.app.world_mut().spawn((
                Machine,
                Name::new("Test machine"),
                ChildOf(self.engine),
                Process::new(&mut command, false).unwrap(),
            ));
        }

        fn settle(&mut self) -> Phase {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                self.app.update();
                let phase = *self.app.world().get::<Phase>(self.engine).unwrap();
                if matches!(phase, Phase::Stopped | Phase::Failed) {
                    return phase;
                }
                assert!(Instant::now() < deadline, "engine lifecycle did not settle");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn retired(&mut self) -> bool {
            let mut processes = self.app.world_mut().query::<&Process>();
            processes.iter(self.app.world()).next().is_none()
                && self.app.world().get::<Lease>(self.engine).is_none()
        }
    }

    #[test]
    fn startup_retries_a_probe_lease_and_requires_ownership_publication_before_launch() {
        let directory = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(directory.path().join("engine"), directory.path());
        SettingsIo::validate(&mut settings).unwrap();
        std::fs::create_dir(settings.directory.join("engine-state.json")).unwrap();
        let lease = Lease::new(&settings.directory, "engine.lock").unwrap();
        let mut app = App::new();
        app.add_plugins(EnginePlugin);
        let engine = app
            .world_mut()
            .spawn((
                Runtime::new(settings, PathBuf::from("unused")).bundle(),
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
        let status = EngineClient::new(settings).status();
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
                Process::new(&mut command, true).unwrap(),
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
