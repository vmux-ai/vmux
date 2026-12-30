use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task, TaskPoolBuilder};

use crate::control::GuestControl;
use crate::engine::{Deadline, Engine, EngineSet, Failure, ForcedShutdown, Machine, Phase};
use crate::http::{Response, UnixHttp};
use crate::ports::PortForwarder;
use crate::process::Process;
use crate::storage::ssh::SshConfig;
use crate::{Settings, SettingsPaths};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ConnectionPhase {
    Prepare,
    Connect,
    Shutdown,
}

pub(crate) struct ConnectionPlugin;

impl Plugin for ConnectionPlugin {
    fn build(&self, app: &mut App) {
        IoTaskPool::get_or_init(|| {
            TaskPoolBuilder::new()
                .num_threads(2)
                .thread_name("VM I/O".into())
                .build()
        });
        app.configure_sets(
            Update,
            (
                ConnectionPhase::Prepare,
                ConnectionPhase::Connect,
                ConnectionPhase::Shutdown,
            )
                .chain()
                .in_set(EngineSet::Connect),
        )
        .add_systems(
            Update,
            (initialize, expire)
                .chain()
                .in_set(ConnectionPhase::Prepare),
        )
        .add_systems(
            Update,
            (transport, forward, docker, ports)
                .chain()
                .in_set(ConnectionPhase::Connect),
        )
        .add_systems(Update, shutdown.in_set(ConnectionPhase::Shutdown));
    }
}

#[derive(Component, Clone, Debug)]
pub(crate) struct ConnectionIssue(pub(crate) String);

#[derive(Component)]
struct Connection {
    stage: Stage,
    next: Instant,
    ports: Option<PortForwarder>,
}

impl Default for Connection {
    fn default() -> Self {
        Self {
            stage: Stage::Transport,
            next: Instant::now(),
            ports: None,
        }
    }
}

#[derive(Clone, Copy)]
enum Stage {
    Transport,
    Forwarding,
    Docker,
    Ports,
}

#[derive(Component)]
struct TransportTask(Task<bool>);

#[derive(Component)]
struct ForwardingTask(Task<io::Result<()>>);

#[derive(Component)]
struct DockerTask(Task<bool>);

#[derive(Component)]
struct PortsTask(Task<(PortForwarder, io::Result<()>)>);

#[derive(Component)]
struct StopWindow {
    deadline: Instant,
    next: Instant,
}

#[derive(Component)]
struct StopTask(Task<io::Result<()>>);

fn initialize(
    engines: Query<(Entity, &Phase), (With<Engine>, Without<Connection>)>,
    mut commands: Commands,
) {
    for (entity, phase) in &engines {
        if matches!(*phase, Phase::DockerStarting | Phase::Ready) {
            commands.entity(entity).insert(Connection::default());
        }
    }
}

fn expire(
    mut engines: Query<(Entity, &mut Phase, &Deadline), With<Engine>>,
    mut commands: Commands,
) {
    for (entity, mut phase, deadline) in &mut engines {
        if *phase == Phase::DockerStarting && Instant::now() >= deadline.0 {
            *phase = Phase::Stopping;
            commands
                .entity(entity)
                .insert(Failure("Docker did not become ready".into()));
        }
        if !matches!(*phase, Phase::DockerStarting | Phase::Ready) {
            commands
                .entity(entity)
                .remove::<(TransportTask, ForwardingTask, DockerTask, PortsTask)>();
        }
    }
}

fn transport(
    mut engines: Query<
        (
            Entity,
            &Settings,
            &Phase,
            &mut Connection,
            Option<&mut TransportTask>,
        ),
        With<Engine>,
    >,
    mut commands: Commands,
) {
    for (entity, settings, phase, mut connection, task) in &mut engines {
        if !matches!(*phase, Phase::DockerStarting | Phase::Ready)
            || !matches!(connection.stage, Stage::Transport)
        {
            continue;
        }
        if let Some(mut task) = task {
            let mut context = Context::from_waker(Waker::noop());
            let Poll::Ready(ready) = Future::poll(Pin::new(&mut task.0), &mut context) else {
                continue;
            };
            commands.entity(entity).remove::<TransportTask>();
            connection.next = Instant::now() + Duration::from_millis(250);
            if ready {
                connection.stage = Stage::Forwarding;
            }
            continue;
        }
        if Instant::now() < connection.next {
            continue;
        }
        let settings = settings.clone();
        commands
            .entity(entity)
            .insert(TransportTask(IoTaskPool::get().spawn(async move {
                Response::try_from((
                    &UnixHttp::from(SettingsPaths::from(&settings).transport_socket.as_path()),
                    "/_ping",
                ))
                .and_then(Vec::<u8>::try_from)
                .is_ok_and(|body| body == b"OK")
            })));
    }
}

fn forward(
    mut engines: Query<
        (
            Entity,
            &Settings,
            &Phase,
            &mut Connection,
            Option<&mut ForwardingTask>,
        ),
        With<Engine>,
    >,
    mut commands: Commands,
) {
    for (entity, settings, phase, mut connection, task) in &mut engines {
        if !matches!(*phase, Phase::DockerStarting | Phase::Ready)
            || !matches!(connection.stage, Stage::Forwarding)
        {
            continue;
        }
        if let Some(mut task) = task {
            let mut context = Context::from_waker(Waker::noop());
            let Poll::Ready(result) = Future::poll(Pin::new(&mut task.0), &mut context) else {
                continue;
            };
            commands.entity(entity).remove::<ForwardingTask>();
            connection.next = Instant::now() + Duration::from_millis(250);
            match result {
                Ok(()) => connection.stage = Stage::Docker,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(ConnectionIssue(error.to_string()));
                }
            }
            continue;
        }
        if Instant::now() < connection.next {
            continue;
        }
        let settings = settings.clone();
        commands.entity(entity).insert(ForwardingTask(
            IoTaskPool::get().spawn(async move { <()>::try_from(&SshConfig::from(&settings)) }),
        ));
    }
}

fn docker(
    mut engines: Query<
        (
            Entity,
            &Settings,
            &mut Phase,
            &mut Connection,
            Option<&mut DockerTask>,
        ),
        With<Engine>,
    >,
    mut commands: Commands,
) {
    for (entity, settings, mut phase, mut connection, task) in &mut engines {
        if !matches!(*phase, Phase::DockerStarting | Phase::Ready)
            || !matches!(connection.stage, Stage::Docker)
        {
            continue;
        }
        if let Some(mut task) = task {
            let mut context = Context::from_waker(Waker::noop());
            let Poll::Ready(ready) = Future::poll(Pin::new(&mut task.0), &mut context) else {
                continue;
            };
            commands.entity(entity).remove::<DockerTask>();
            connection.next = Instant::now() + Duration::from_millis(250);
            if ready {
                *phase = Phase::Ready;
                connection.stage = Stage::Ports;
                let paths = SettingsPaths::from(settings);
                connection.ports = Some(PortForwarder::from((
                    paths.socket.as_path(),
                    paths.network_api.as_path(),
                )));
                commands.entity(entity).remove::<ConnectionIssue>();
            }
            continue;
        }
        if Instant::now() < connection.next {
            continue;
        }
        let settings = settings.clone();
        commands
            .entity(entity)
            .insert(DockerTask(IoTaskPool::get().spawn(async move {
                Response::try_from((
                    &UnixHttp::from(SettingsPaths::from(&settings).socket.as_path()),
                    "/_ping",
                ))
                .and_then(Vec::<u8>::try_from)
                .is_ok_and(|body| body == b"OK")
            })));
    }
}

fn ports(
    mut engines: Query<
        (
            Entity,
            &Settings,
            &Phase,
            &mut Connection,
            Option<&mut PortsTask>,
        ),
        With<Engine>,
    >,
    mut commands: Commands,
) {
    for (entity, settings, phase, mut connection, task) in &mut engines {
        if !matches!(*phase, Phase::DockerStarting | Phase::Ready)
            || !matches!(connection.stage, Stage::Ports)
        {
            continue;
        }
        if let Some(mut task) = task {
            let mut context = Context::from_waker(Waker::noop());
            let Poll::Ready((ports, result)) = Future::poll(Pin::new(&mut task.0), &mut context)
            else {
                continue;
            };
            commands.entity(entity).remove::<PortsTask>();
            connection.ports = Some(ports);
            connection.next = Instant::now() + Duration::from_secs(1);
            match result {
                Ok(()) => {
                    commands.entity(entity).remove::<ConnectionIssue>();
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                            | io::ErrorKind::ConnectionReset
                            | io::ErrorKind::ConnectionAborted
                            | io::ErrorKind::ConnectionRefused
                            | io::ErrorKind::UnexpectedEof
                    ) => {}
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(ConnectionIssue(error.to_string()));
                }
            }
            continue;
        }
        if Instant::now() < connection.next {
            continue;
        }
        let paths = SettingsPaths::from(settings);
        let mut ports = match connection.ports.take() {
            Some(ports) => ports,
            None => PortForwarder::from((paths.socket.as_path(), paths.network_api.as_path())),
        };
        commands
            .entity(entity)
            .insert(PortsTask(IoTaskPool::get().spawn(async move {
                let result = <()>::try_from(&mut ports);
                (ports, result)
            })));
    }
}

fn shutdown(
    mut engines: Query<
        (
            Entity,
            &Settings,
            &Phase,
            Option<&mut StopWindow>,
            Option<&mut StopTask>,
        ),
        With<Engine>,
    >,
    machines: Query<&ChildOf, (With<Machine>, With<Process>)>,
    mut commands: Commands,
) {
    for (entity, settings, phase, window, task) in &mut engines {
        if !matches!(phase, Phase::Stopping | Phase::Failed)
            || !machines.iter().any(|machine| machine.parent() == entity)
        {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(TransportTask, ForwardingTask, DockerTask, PortsTask)>();
        let Some(mut window) = window else {
            commands.entity(entity).insert(StopWindow {
                deadline: Instant::now() + Duration::from_secs(60),
                next: Instant::now(),
            });
            continue;
        };
        if Instant::now() >= window.deadline {
            commands
                .entity(entity)
                .insert((ForcedShutdown, Failure("VM did not finish shutdown".into())))
                .remove::<StopTask>();
            continue;
        }
        if let Some(mut task) = task {
            let mut context = Context::from_waker(Waker::noop());
            let Poll::Ready(result) = Future::poll(Pin::new(&mut task.0), &mut context) else {
                continue;
            };
            commands.entity(entity).remove::<StopTask>();
            window.next = Instant::now() + Duration::from_secs(1);
            match result {
                Ok(()) => {
                    commands.entity(entity).remove::<ConnectionIssue>();
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(ConnectionIssue(error.to_string()));
                }
            }
            continue;
        }
        if Instant::now() < window.next {
            continue;
        }
        let control = GuestControl::from(settings);
        commands.entity(entity).insert(StopTask(
            IoTaskPool::get().spawn(async move { <()>::try_from(&control) }),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::thread;

    use vmux_test::{Driver, TempDir};

    use super::*;
    use crate::{EnginePlugin, SettingsIo};

    #[test]
    fn accepted_stop_retires_an_unresponsive_guest_after_the_shutdown_deadline() {
        let directory = TempDir::new("vm").unwrap();
        let mut settings = Settings::from((directory.join("engine"), directory.path()));
        SettingsIo::try_from(&mut settings).unwrap();
        let lease =
            crate::process::Lease::try_from((settings.directory.as_path(), "engine.lock")).unwrap();
        let mut app = App::new();
        app.add_plugins(EnginePlugin);
        let engine = app
            .world_mut()
            .spawn((Engine, settings.clone(), Phase::Ready, lease))
            .id();
        let mut process = Command::new("sleep");
        process.arg("60");
        app.world_mut().spawn((
            Name::new("Unresponsive test VM"),
            Machine,
            ChildOf(engine),
            Process::try_from((&mut process, false)).unwrap(),
        ));
        app.update();
        let client = thread::spawn(move || crate::EngineClient::from(settings).request_stop());
        Driver(&mut app)
            .drive_until(Duration::from_secs(3), |world| {
                world.get::<Phase>(engine) == Some(&Phase::Stopping)
            })
            .expect("stop request was not adopted by the supervisor");
        client.join().unwrap().unwrap();
        app.world_mut()
            .get_mut::<StopWindow>(engine)
            .unwrap()
            .deadline = Instant::now() - Duration::from_secs(1);
        Driver(&mut app)
            .drive_until(Duration::from_secs(3), |world| {
                world.get::<crate::process::Lease>(engine).is_none()
            })
            .expect("unresponsive guest retained its VM lease");
        assert_eq!(app.world().get::<Phase>(engine), Some(&Phase::Failed));
        assert!(
            app.world_mut()
                .query::<&Process>()
                .iter(app.world())
                .next()
                .is_none()
        );
    }
    #[test]
    fn transient_port_reads_preserve_the_last_forwarding_result() {
        for (kind, previous, expected) in [
            (io::ErrorKind::WouldBlock, None, None),
            (
                io::ErrorKind::TimedOut,
                Some("address already in use"),
                Some("address already in use"),
            ),
            (io::ErrorKind::PermissionDenied, None, Some("read failed")),
        ] {
            let directory = TempDir::new("vm").unwrap();
            let settings = Settings::from((directory.path(), directory.path()));
            let paths = SettingsPaths::from(&settings);
            let ports = PortForwarder::from((paths.socket.as_path(), paths.network_api.as_path()));
            let mut app = App::new();
            app.add_plugins(EnginePlugin);
            let entity =
                app.world_mut()
                    .spawn((
                        Engine,
                        settings,
                        Phase::Ready,
                        Connection {
                            stage: Stage::Ports,
                            next: Instant::now(),
                            ports: None,
                        },
                        PortsTask(IoTaskPool::get().spawn(async move {
                            (ports, Err(io::Error::new(kind, "read failed")))
                        })),
                        Deadline(Instant::now() + Duration::from_secs(3)),
                    ))
                    .id();
            if let Some(previous) = previous {
                app.world_mut()
                    .entity_mut(entity)
                    .insert(ConnectionIssue(previous.into()));
            }
            Driver(&mut app)
                .drive_until(Duration::from_secs(3), |world| {
                    world.get::<PortsTask>(entity).is_none()
                })
                .unwrap();
            assert_eq!(
                app.world()
                    .get::<ConnectionIssue>(entity)
                    .map(|issue| issue.0.as_str()),
                expected
            );
        }
    }
}
