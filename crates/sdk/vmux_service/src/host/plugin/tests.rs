use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_time::Time;
use rkyv::rancor;
use vmux_api::protocol::ClientMessage;
use vmux_process::{Liveness, Signal, SignalDelivery, SignalKind};
use vmux_test::{JobWake as TestJobWake, TempDir};
use vmux_transport::framing::LengthPrefixedBlockingRead;
use vmux_transport::service::ServiceCodec;
use vmux_transport::{Restarting, ServiceConnected, ServiceUnavailable};

use super::super::client::{ServiceClient, ServiceHandle};
use super::super::retry::ServiceConnectRetry;
use super::connect::ConnectPlugin;
use super::*;
use crate::DaemonBinary;
use crate::platform::UnmanagedAgent;

#[test]
fn quitting_during_daemon_startup_waits_for_and_stops_the_owned_child() {
    let directory = TempDir::new("vmux-svc-startup-quit").unwrap();
    let socket = directory.path().join("own.sock");
    let lock = directory.path().join("own.lock");
    let child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
    let pid = child.id();
    let mut app = App::new();
    app.add_plugins((vmux_manifest::RegistryPlugin, ServicePlugin::default()))
        .add_message::<AppExit>();
    *app.world_mut()
        .query::<&mut Lifetime>()
        .single_mut(app.world_mut())
        .unwrap() = Lifetime {
        socket: socket.clone(),
        lock: lock.clone(),
        child: Some(child),
        launched: true,
        managed: UnmanagedAgent::from(()).0,
    };
    let server = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        let lease = File::create(lock).unwrap();
        lease.lock().unwrap();
        let listener = UnixListener::bind(socket).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        let payload =
            LengthPrefixedBlockingRead::try_from((ServiceCodec::default().framing, &mut stream))
                .unwrap()
                .0
                .unwrap();
        assert!(matches!(
            rkyv::from_bytes::<ClientMessage, rancor::Error>(&payload).unwrap(),
            ClientMessage::Shutdown
        ));
        assert_eq!(
            SignalDelivery::try_from((Signal::from(pid), SignalKind::Terminate)).unwrap(),
            SignalDelivery::Delivered
        );
    });
    app.world_mut().write_message(AppExit::Success);
    app.world_mut().run_schedule(Last);
    server.join().unwrap();
    assert!(
        app.world_mut()
            .query::<&Lifetime>()
            .single(app.world())
            .unwrap()
            .child
            .is_none()
    );
    assert_eq!(Liveness::from(Signal::from(pid)), Liveness::NotFound);
}

#[test]
fn final_application_frame_stops_its_service_while_restart_preserves_it() {
    for restarting in [false, true] {
        let directory = TempDir::new("vmux-svc-final-frame").unwrap();
        let socket = directory.path().join("own.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        if restarting {
            listener.set_nonblocking(true).unwrap();
        }
        let server = thread::spawn(move || {
            if restarting {
                thread::sleep(Duration::from_millis(50));
                assert!(
                    matches!(listener.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
                );
            } else {
                let (mut stream, _) = listener.accept().unwrap();
                let payload = LengthPrefixedBlockingRead::try_from((
                    ServiceCodec::default().framing,
                    &mut stream,
                ))
                .unwrap()
                .0
                .unwrap();
                let message = rkyv::from_bytes::<ClientMessage, rancor::Error>(&payload).unwrap();
                assert!(matches!(message, ClientMessage::Shutdown));
            }
        });
        let mut app = App::new();
        app.add_plugins((vmux_manifest::RegistryPlugin, ServicePlugin::default()))
            .add_message::<AppExit>();
        *app.world_mut()
            .query::<&mut Lifetime>()
            .single_mut(app.world_mut())
            .unwrap() = Lifetime {
            socket,
            lock: directory.path().join("own.lock"),
            child: None,
            launched: false,
            managed: UnmanagedAgent::from(()).0,
        };
        if restarting {
            app.insert_resource(Restarting);
        }
        app.world_mut().write_message(AppExit::Success);
        app.world_mut().run_schedule(Last);
        server.join().unwrap();
    }
}

#[test]
fn disconnected_service_retries_without_dropping_requests() {
    let mut app = App::new();
    app.add_message::<ServiceRequest>()
        .add_message::<ServiceInbound>()
        .add_plugins(ConnectPlugin);
    let runtime = app
        .world_mut()
        .spawn((
            ServiceClient(ServiceHandle::disconnected()),
            ServiceConnected,
            ServiceWakeCallback(None),
            PendingServiceRequests::default(),
        ))
        .id();
    app.world_mut()
        .write_message(ServiceRequest(ClientMessage::Shutdown));

    app.update();

    assert!(app.world().get::<ServiceClient>(runtime).is_none());
    assert!(app.world().get::<ServiceConnected>(runtime).is_none());
    assert!(app.world().get::<ServiceConnectRetry>(runtime).is_some());
    assert_eq!(
        app.world()
            .get::<PendingServiceRequests>(runtime)
            .expect("request queue should remain")
            .0
            .len(),
        1
    );
}

struct DataDirGuard(Option<OsString>);

impl DataDirGuard {
    fn set(path: &Path) -> Self {
        let previous = env::var_os("VMUX_DATA_DIR");
        unsafe { env::set_var("VMUX_DATA_DIR", path) };
        Self(previous)
    }
}

impl Drop for DataDirGuard {
    fn drop(&mut self) {
        match self.0.take() {
            Some(previous) => unsafe { env::set_var("VMUX_DATA_DIR", previous) },
            None => unsafe { env::remove_var("VMUX_DATA_DIR") },
        }
    }
}

#[test]
#[serial_test::serial]
fn connect_worker_wakes_bevy_promptly_after_sending_connect_result() {
    let directory = TempDir::new("vmux-svc-connect-wake").unwrap();
    let _guard = DataDirGuard::set(directory.path());
    let socket = crate::ServicePaths::current().socket();
    fs::create_dir_all(socket.parent().unwrap()).unwrap();
    fs::write(&socket, b"").unwrap();

    let (wake, wake_rx) = TestJobWake::channel(4);

    let mut app = App::new();
    let mut time = Time::<()>::default();
    time.advance_by(Duration::from_millis(100));
    app.insert_resource(time)
        .add_message::<ServiceRequest>()
        .add_message::<ServiceInbound>()
        .add_plugins(ConnectPlugin);
    let initial_retry = ServiceConnectRetry::default();
    let initial_attempts = initial_retry.remaining_attempts;
    let runtime = app
        .world_mut()
        .spawn((initial_retry, ServiceWakeCallback(Some(wake.0))))
        .id();

    app.update();
    assert!(app.world().get::<ServiceConnectTask>(runtime).is_some());

    wake_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("connect worker must wake Bevy after sending result");

    app.world_mut()
        .resource_mut::<Time<()>>()
        .advance_by(Duration::ZERO);
    app.update();
    assert!(app.world().get::<ServiceConnectTask>(runtime).is_none());
    assert_eq!(
        app.world()
            .get::<ServiceConnectRetry>(runtime)
            .unwrap()
            .remaining_attempts,
        initial_attempts - 1
    );
}

#[test]
#[serial_test::serial]
fn repeated_relaunch_backs_off_and_surfaces_service_unavailable() {
    let directory = TempDir::new("vmux-svc-backoff").unwrap();
    let _guard = DataDirGuard::set(directory.path());

    let mut app = App::new();
    let mut time = Time::<()>::default();
    time.advance_by(Duration::from_millis(60));
    app.insert_resource(time)
        .add_message::<ServiceRequest>()
        .add_message::<ServiceInbound>()
        .add_plugins(ConnectPlugin);
    app.world_mut().spawn(Lifetime {
        socket: directory.path().join("missing.sock"),
        lock: directory.path().join("missing.lock"),
        child: None,
        launched: false,
        managed: UnmanagedAgent::from(()).0,
    });
    let runtime = app
        .world_mut()
        .spawn((
            ServiceConnectRetry::default(),
            ServiceWakeCallback(None),
            DaemonBinary(PathBuf::from("/usr/bin/false")),
        ))
        .id();

    let mut delays = Vec::new();
    for _ in 0..6 {
        app.update();
        let delay = app
            .world()
            .get::<ServiceConnectRetry>(runtime)
            .unwrap()
            .next_delay_ms;
        delays.push(delay);
        app.world_mut()
            .entity_mut(runtime)
            .remove::<(DetachedServiceLaunch, ServiceRegistration)>();
        app.world_mut()
            .resource_mut::<Time<()>>()
            .advance_by(Duration::from_millis(delay + 1));
    }

    assert_eq!(delays, vec![100, 200, 400, 800, 1600, 1600]);
    assert!(app.world().get::<ServiceUnavailable>(runtime).is_some());
}
