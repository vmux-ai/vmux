use std::future::Future;
use std::io::{self, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};

use crate::engine::{Engine, EngineSet, Failure, Phase};
use crate::platform::{Platform, VmPlatform};
use crate::process::Lease;
use crate::{Settings, SettingsPaths};

pub(crate) struct ControlPlugin;

impl Plugin for ControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (listen, receive).chain().in_set(EngineSet::Control));
    }
}

#[derive(Component)]
struct Listener(UnixListener);

#[derive(Component)]
struct Request(Task<io::Result<UnixStream>>);

pub(crate) struct GuestControl(PathBuf);

impl GuestControl {
    pub(crate) fn for_settings(settings: &Settings) -> Self {
        Self(SettingsPaths::from(settings).guest_control)
    }

    pub(crate) fn stop(&self) -> io::Result<()> {
        Platform::send_stop_command(&self.0, "guest refused shutdown")
    }
}

type UnboundListeners<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Settings, &'static mut Phase),
    (With<Engine>, With<Lease>, Without<Listener>),
>;

fn listen(mut engines: UnboundListeners, mut commands: Commands) {
    for (entity, settings, mut phase) in &mut engines {
        if !matches!(
            *phase,
            Phase::NetworkStarting | Phase::DockerStarting | Phase::Ready
        ) {
            continue;
        }
        match Platform::bind_control_listener(&SettingsPaths::from(settings).control_socket) {
            Ok(listener) => {
                commands.entity(entity).insert(Listener(listener));
            }
            Err(error) => {
                *phase = Phase::Stopping;
                commands.entity(entity).insert(Failure(error.to_string()));
            }
        }
    }
}

fn receive(
    mut engines: Query<(Entity, &Listener, &mut Phase), With<Engine>>,
    mut requests: Query<(Entity, &ChildOf, &mut Request)>,
    mut commands: Commands,
) {
    let mut context = Context::from_waker(Waker::noop());
    for (entity, owner, mut request) in &mut requests {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut request.0), &mut context) else {
            continue;
        };
        commands.entity(entity).despawn();
        let Ok(mut stream) = result else {
            continue;
        };
        let Ok((_, _, mut phase)) = engines.get_mut(owner.parent()) else {
            continue;
        };
        if !matches!(*phase, Phase::Stopped | Phase::Failed) {
            *phase = Phase::Stopping;
        }
        let _ = stream.write_all(b"STOPPING\n");
    }
    let mut pending = requests.iter().count();
    for (entity, listener, phase) in &engines {
        if matches!(phase, Phase::Stopped | Phase::Failed) {
            commands.entity(entity).remove::<Listener>();
            continue;
        }
        while pending < 16 {
            let stream = match listener.0.accept() {
                Ok((stream, _)) => stream,
                Err(_) => break,
            };
            commands.spawn((
                Name::new("VM stop request"),
                ChildOf(entity),
                Request(IoTaskPool::get().spawn(async move { Platform::read_stop_frame(stream) })),
            ));
            pending += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_fragmented_stop_frame_is_read_after_accepting_a_nonblocking_socket() {
        let (stream, mut client) = UnixStream::pair().unwrap();
        stream.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            client.write_all(b"ST").unwrap();
            std::thread::sleep(Duration::from_millis(10));
            client.write_all(b"OP\n").unwrap();
        });
        Platform::read_stop_frame(stream).unwrap();
        worker.join().unwrap();
    }
}
