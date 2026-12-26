use std::collections::VecDeque;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::{Real, Time, Timer, TimerMode};

use crate::DaemonBinary;
use crate::platform::{Host, ServicePlatform};
use crate::registry::Backend;
use vmux_api::protocol::ClientMessage;
use vmux_ecs::JobWake;
use vmux_ecs::service::{
    Restarting, ServiceConnected, ServiceInbound, ServiceMessageIngressSet, ServicePersistent,
    ServiceRequest, ServiceUnavailable, ShutdownSet,
};
use vmux_feature::manifest::FeaturePlugin;

use super::client::{ServiceClient, ServiceHandle, ServiceWake};
use super::retry::ServiceConnectRetry;

#[derive(Component)]
struct ServiceWakeCallback(Option<ServiceWake>);

#[derive(Component)]
struct ServiceConnectTask(crossbeam_channel::Receiver<Option<ServiceHandle>>);

#[derive(Component, Default)]
struct PendingServiceRequests(VecDeque<ClientMessage>);

#[derive(Component)]
struct ServiceDisconnected;

#[derive(Component)]
struct ServiceRegistration(Backend);

#[derive(Component)]
struct DetachedServiceLaunch;

#[derive(Component)]
struct ServiceLaunchCompleted;

pub struct ServicePlugin;

#[derive(Component)]
struct Lifetime {
    socket: std::path::PathBuf,
    lock: std::path::PathBuf,
    child: Option<std::process::Child>,
    launched: bool,
    managed: <Host as ServicePlatform>::ManagedAgent,
}

impl Default for Lifetime {
    fn default() -> Self {
        let paths = crate::ServicePaths::current();
        Self {
            socket: paths.socket(),
            lock: paths.daemon_lock(),
            child: None,
            launched: false,
            managed: Host::default_managed_agent(),
        }
    }
}

impl Drop for Lifetime {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let _ = vmux_job::process::Reaper::start(child);
        }
    }
}

impl Plugin for ServicePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            super::control_delivery::ControlDeliveryPlugin,
            super::remote_storage::RemoteStoragePlugin,
        ))
        .add_message::<ServiceRequest>()
        .add_message::<ServiceInbound>()
        .add_systems(
            Startup,
            (start, ApplyDeferred, register, launch_detached).chain(),
        )
        .add_systems(
            Update,
            (
                receive_messages.in_set(ServiceMessageIngressSet),
                reconnect_disconnected,
                finish_connection,
                start_connection,
                ApplyDeferred,
                register,
                launch_detached,
            )
                .chain(),
        )
        .configure_sets(
            Last,
            vmux_ecs::store::AutoSaveSet::Flush.before(ShutdownSet),
        )
        .add_systems(
            Last,
            (queue_requests, send_requests).chain().before(ShutdownSet),
        )
        .add_systems(Last, shutdown.in_set(ShutdownSet));
        let world = app.world_mut();
        if world.query::<&Lifetime>().iter(world).next().is_none() {
            world.spawn((Name::new("Service lifetime"), Lifetime::default()));
        }
    }
}

fn shutdown(
    mut exits: MessageReader<AppExit>,
    restarting: Option<Res<Restarting>>,
    mut lifetimes: Query<&mut Lifetime>,
) {
    if exits.read().count() == 0 || restarting.is_some() {
        return;
    }
    let Ok(mut lifetime) = lifetimes.single_mut() else {
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while lifetime.launched && (!lifetime.socket.exists() || !lifetime.lock.exists()) {
        if let Some(child) = &mut lifetime.child
            && matches!(child.try_wait(), Ok(Some(_)))
        {
            lifetime.child = None;
            return;
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let ready = lifetime.socket.exists() && lifetime.lock.exists();
    let result = if lifetime.launched && !ready {
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "Vmux service did not finish startup before shutdown",
        ))
    } else {
        crate::RuntimeHandoff::shutdown_runtime(
            &lifetime.socket,
            &lifetime.lock,
            deadline.saturating_duration_since(std::time::Instant::now()),
        )
    };
    let mut result = if lifetime.child.is_none()
        && let Err(error) = &result
        && matches!(
            error.kind(),
            std::io::ErrorKind::TimedOut
                | std::io::ErrorKind::WouldBlock
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
        ) {
        match Host::bootout_managed_agent(&lifetime.managed) {
            Ok(true) => crate::RuntimeHandoff::shutdown_runtime(
                &lifetime.socket,
                &lifetime.lock,
                std::time::Duration::from_secs(3),
            ),
            Ok(false) => result,
            Err(error) => Err(error),
        }
    } else {
        result
    };
    if let Some(mut child) = lifetime.child.take() {
        while matches!(child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.kill();
        }
        if let Err(error) = child.wait()
            && result.is_ok()
        {
            result = Err(error);
        }
    }
    if let Err(error) = result {
        tracing::error!(%error, "application service shutdown failed");
    }
}

fn start(mut commands: Commands, wake: Option<Res<JobWake>>) {
    let wake = wake.map(|wake| wake.0.clone());
    let mut service = commands.spawn((
        Name::new("vmux service"),
        ServiceConnectRetry::default(),
        ServiceWakeCallback(wake),
        PendingServiceRequests::default(),
    ));
    if ServiceHandle::service_running() {
        tracing::info!("service already running");
        if let Ok(binary) = DaemonBinary::current() {
            service.insert(binary);
        }
        return;
    }
    let binary = match DaemonBinary::current() {
        Ok(binary) => binary,
        Err(error) => {
            tracing::error!(%error, "could not locate vmux_service binary");
            service.insert(ServiceUnavailable(error.to_string()));
            return;
        }
    };
    if Backend::requires_registration(&binary, crate::ServicePaths::build_profile()) {
        let backend = Backend::for_binary(&binary);
        service.insert((binary, ServiceRegistration(backend)));
    } else {
        service.insert((binary, DetachedServiceLaunch));
    }
}

fn register(
    registrations: Query<(Entity, &DaemonBinary, &ServiceRegistration)>,
    mut commands: Commands,
    mut lifetimes: Query<&mut Lifetime>,
) {
    let Ok(mut lifetime) = lifetimes.single_mut() else {
        return;
    };
    for (entity, binary, registration) in &registrations {
        let result = Host::execute_registration(&registration.0, binary);
        let mut service = commands.entity(entity);
        service.remove::<ServiceRegistration>();
        match result {
            Ok(()) => {
                lifetime.launched = true;
                service.insert(ServiceLaunchCompleted);
            }
            Err(error) => {
                tracing::error!(?error, "service registration failed");
                service.insert(ServiceUnavailable(format!(
                    "service registration failed: {error:?}"
                )));
            }
        }
    }
}

fn launch_detached(
    launches: Query<(Entity, &DaemonBinary), With<DetachedServiceLaunch>>,
    mut commands: Commands,
    mut lifetimes: Query<&mut Lifetime>,
) {
    let Ok(mut lifetime) = lifetimes.single_mut() else {
        return;
    };
    for (entity, binary) in &launches {
        Backend::prepare_detached_spawn(binary);
        let result = Host::spawn_detached(&binary.0);
        let mut service = commands.entity(entity);
        service.remove::<DetachedServiceLaunch>();
        match result {
            Ok(child) => {
                lifetime.child = Some(child);
                lifetime.launched = true;
                service.insert(ServiceLaunchCompleted);
            }
            Err(error) => {
                tracing::error!(%error, "failed to spawn vmux_service");
                service.insert(ServiceUnavailable(format!(
                    "failed to spawn vmux_service: {error}"
                )));
            }
        }
    }
}

type ConnectRuntime = (
    Entity,
    &'static mut ServiceConnectRetry,
    &'static ServiceWakeCallback,
    Option<&'static DaemonBinary>,
);
type DisconnectedService = (
    Without<ServiceClient>,
    Without<ServiceConnectTask>,
    Without<ServiceRegistration>,
    Without<DetachedServiceLaunch>,
);

fn start_connection(
    mut runtimes: Query<ConnectRuntime, DisconnectedService>,
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
    mut lifetimes: Query<&mut Lifetime>,
) {
    let mut lifetime = lifetimes.single_mut().ok();
    let delta = real_time.map_or_else(
        || virtual_time.map_or(std::time::Duration::ZERO, |time| time.delta()),
        |time| time.delta(),
    );
    for (entity, mut retry, wake, binary) in &mut runtimes {
        retry.timer.tick(delta);
        if !retry.timer.just_finished() {
            if let Some(wake) = job_wake.as_deref()
                && std::pin::Pin::new(&mut retry.wake_timer)
                    .poll(&mut std::task::Context::from_waker(&wake.0))
                    .is_ready()
            {
                let remaining = retry.timer.remaining();
                if !remaining.is_zero() {
                    retry.wake_timer = async_io::Timer::after(remaining);
                    let _ = std::pin::Pin::new(&mut retry.wake_timer)
                        .poll(&mut std::task::Context::from_waker(&wake.0));
                }
            }
            continue;
        }
        if let Some(lt) = lifetime.as_deref_mut()
            && lt
                .child
                .as_mut()
                .is_some_and(|c| c.try_wait().ok().flatten().is_some())
        {
            lt.child = None;
        }
        if crate::ServicePaths::current().socket().exists() {
            let (sender, receiver) = crossbeam_channel::bounded(1);
            let wake = wake.0.clone();
            if std::thread::Builder::new()
                .name("service-connect-worker".into())
                .spawn(move || {
                    let _ = sender.send(ServiceHandle::connect(wake.clone()));
                    if let Some(wake) = &wake {
                        wake.wake_by_ref();
                    }
                })
                .is_ok()
            {
                commands.entity(entity).insert(ServiceConnectTask(receiver));
                continue;
            }
        } else if let (Some(binary), Some(lifetime)) = (binary, lifetime.as_deref_mut())
            && lifetime.child.is_none()
            && !ServiceHandle::service_running()
        {
            let reg = Backend::requires_registration(binary, crate::ServicePaths::build_profile());
            if !(reg && lifetime.launched) {
                lifetime.child = None;
                let mut svc = commands.entity(entity);
                if reg {
                    svc.insert(ServiceRegistration(Backend::for_binary(binary)));
                } else {
                    svc.insert(DetachedServiceLaunch);
                }
            }
        }
        retry.remaining_attempts = retry.remaining_attempts.saturating_sub(1);
        let unavailable =
            (retry.remaining_attempts == 0 && !retry.reported_unavailable).then(|| {
                retry.reported_unavailable = true;
                "vmux service unavailable — run `vmux service logs` for details."
            });
        retry.next_delay_ms = (retry.next_delay_ms * 2).min(1600);
        let delay = std::time::Duration::from_millis(retry.next_delay_ms);
        retry.timer = Timer::new(delay, TimerMode::Once);
        retry.wake_timer = async_io::Timer::after(delay);
        if let Some(wake) = job_wake.as_deref() {
            let _ = std::pin::Pin::new(&mut retry.wake_timer)
                .poll(&mut std::task::Context::from_waker(&wake.0));
        }
        if let Some(message) = unavailable {
            tracing::error!(message);
            commands
                .entity(entity)
                .insert(ServiceUnavailable(message.to_string()));
        }
    }
}

fn finish_connection(
    mut tasks: Query<(Entity, &mut ServiceConnectRetry, &ServiceConnectTask)>,
    job_wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, mut retry, task) in &mut tasks {
        match task.0.try_recv() {
            Ok(Some(handle)) => {
                commands
                    .entity(entity)
                    .remove::<(ServiceConnectTask, ServiceConnectRetry, ServiceUnavailable)>()
                    .insert((ServiceClient(handle), ServiceConnected, ServicePersistent));
            }
            Err(crossbeam_channel::TryRecvError::Empty) => {}
            Ok(None) | Err(crossbeam_channel::TryRecvError::Disconnected) => {
                commands.entity(entity).remove::<ServiceConnectTask>();
                retry.remaining_attempts = retry.remaining_attempts.saturating_sub(1);
                let unavailable = (retry.remaining_attempts == 0 && !retry.reported_unavailable)
                    .then(|| {
                        retry.reported_unavailable = true;
                        "vmux service unavailable — run `vmux service logs` for details."
                    });
                retry.next_delay_ms = (retry.next_delay_ms * 2).min(1600);
                let delay = std::time::Duration::from_millis(retry.next_delay_ms);
                retry.timer = Timer::new(delay, TimerMode::Once);
                retry.wake_timer = async_io::Timer::after(delay);
                if let Some(wake) = job_wake.as_deref()
                    && std::pin::Pin::new(&mut retry.wake_timer)
                        .poll(&mut std::task::Context::from_waker(&wake.0))
                        .is_ready()
                {
                    let remaining = retry.timer.remaining();
                    if !remaining.is_zero() {
                        retry.wake_timer = async_io::Timer::after(remaining);
                        let _ = std::pin::Pin::new(&mut retry.wake_timer)
                            .poll(&mut std::task::Context::from_waker(&wake.0));
                    }
                }
                if let Some(message) = unavailable {
                    tracing::error!(message);
                    commands
                        .entity(entity)
                        .insert(ServiceUnavailable(message.to_string()));
                }
            }
        }
    }
}

fn queue_requests(
    mut requests: MessageReader<ServiceRequest>,
    mut runtimes: Query<&mut PendingServiceRequests>,
) {
    let Ok(mut pending) = runtimes.single_mut() else {
        requests.clear();
        return;
    };
    for request in requests.read() {
        pending.0.push_back(request.0.clone());
    }
}

fn send_requests(
    mut runtimes: Query<
        (Entity, &ServiceClient, &mut PendingServiceRequests),
        Without<ServiceDisconnected>,
    >,
    mut commands: Commands,
) {
    let Ok((entity, client, mut pending)) = runtimes.single_mut() else {
        return;
    };
    while let Some(message) = pending.0.front().cloned() {
        if !client.0.send(message) {
            commands.entity(entity).insert(ServiceDisconnected);
            return;
        }
        pending.0.pop_front();
    }
}

fn receive_messages(
    clients: Query<(Entity, &ServiceClient, &ServiceWakeCallback), Without<ServiceDisconnected>>,
    mut inbound: MessageWriter<ServiceInbound>,
    mut commands: Commands,
) {
    let Ok((entity, client, wake)) = clients.single() else {
        return;
    };
    let drained = client.0.drain_with_status();
    for message in drained.messages {
        inbound.write(ServiceInbound(message));
    }
    if drained.disconnected {
        commands.entity(entity).insert(ServiceDisconnected);
    }
    if drained.capped
        && let Some(wake) = &wake.0
    {
        wake.wake_by_ref();
    }
}

fn reconnect_disconnected(
    disconnected: Query<Entity, Added<ServiceDisconnected>>,
    job_wake: Option<Res<JobWake>>,
    mut lifetimes: Query<&mut Lifetime>,
    mut commands: Commands,
) {
    let mut lifetime = lifetimes.single_mut().ok();
    for entity in &disconnected {
        if let Some(lifetime) = lifetime.as_deref_mut() {
            lifetime.launched = false;
        }
        commands
            .entity(entity)
            .remove::<ServiceClient>()
            .remove::<ServiceConnected>()
            .remove::<ServiceUnavailable>()
            .remove::<ServiceDisconnected>()
            .insert(ServiceConnectRetry::default());
        if let Some(wake) = job_wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::{TestJobWake, TestTempDir};

    use super::*;

    #[test]
    fn quitting_during_daemon_startup_waits_for_and_stops_the_owned_child() {
        let directory = TestTempDir::new("vmux-svc-startup-quit").unwrap();
        let socket = directory.path().join("own.sock");
        let lock = directory.path().join("own.lock");
        let child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut app = App::new();
        app.add_plugins((vmux_feature::RegistryPlugin, ServicePlugin))
            .add_message::<AppExit>();
        *app.world_mut()
            .query::<&mut Lifetime>()
            .single_mut(app.world_mut())
            .unwrap() = Lifetime {
            socket: socket.clone(),
            lock: lock.clone(),
            child: Some(child),
            launched: true,
            managed: Host::unmanaged_agent(),
        };
        let server = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let lease = std::fs::File::create(lock).unwrap();
            lease.lock().unwrap();
            let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            let payload = vmux_transport::service::ServiceCodec::default()
                .read_raw_blocking(&mut stream)
                .unwrap()
                .unwrap();
            assert!(matches!(
                rkyv::from_bytes::<ClientMessage, rkyv::rancor::Error>(&payload).unwrap(),
                ClientMessage::Shutdown
            ));
            assert_eq!(
                vmux_process::ProcessSignal::terminate(pid).unwrap(),
                vmux_process::SignalDelivery::Delivered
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
        assert_eq!(
            vmux_process::ProcessSignal::liveness(pid),
            vmux_process::ProcessLiveness::NotFound
        );
    }

    #[test]
    fn final_application_frame_stops_its_service_while_restart_preserves_it() {
        for restarting in [false, true] {
            let directory = TestTempDir::new("vmux-svc-final-frame").unwrap();
            let socket = directory.path().join("own.sock");
            let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
            if restarting {
                listener.set_nonblocking(true).unwrap();
            }
            let server = std::thread::spawn(move || {
                if restarting {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    assert!(
                        matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
                    );
                } else {
                    let (mut stream, _) = listener.accept().unwrap();
                    let payload = vmux_transport::service::ServiceCodec::default()
                        .read_raw_blocking(&mut stream)
                        .unwrap()
                        .unwrap();
                    let message =
                        rkyv::from_bytes::<ClientMessage, rkyv::rancor::Error>(&payload).unwrap();
                    assert!(matches!(message, ClientMessage::Shutdown));
                }
            });
            let mut app = App::new();
            app.add_plugins((vmux_feature::RegistryPlugin, ServicePlugin))
                .add_message::<AppExit>();
            *app.world_mut()
                .query::<&mut Lifetime>()
                .single_mut(app.world_mut())
                .unwrap() = Lifetime {
                socket,
                lock: directory.path().join("own.lock"),
                child: None,
                launched: false,
                managed: Host::unmanaged_agent(),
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
            .add_systems(Update, (receive_messages, reconnect_disconnected).chain())
            .add_systems(Last, (queue_requests, send_requests).chain());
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

    struct DataDirGuard(Option<std::ffi::OsString>);

    impl DataDirGuard {
        fn set(path: &std::path::Path) -> Self {
            let previous = std::env::var_os("VMUX_DATA_DIR");
            unsafe { std::env::set_var("VMUX_DATA_DIR", path) };
            Self(previous)
        }
    }

    impl Drop for DataDirGuard {
        fn drop(&mut self) {
            match self.0.take() {
                Some(previous) => unsafe { std::env::set_var("VMUX_DATA_DIR", previous) },
                None => unsafe { std::env::remove_var("VMUX_DATA_DIR") },
            }
        }
    }

    #[test]
    #[serial_test::serial]
    fn connect_worker_wakes_bevy_promptly_after_sending_connect_result() {
        let directory = TestTempDir::new("vmux-svc-connect-wake").unwrap();
        let _guard = DataDirGuard::set(directory.path());
        let socket = crate::ServicePaths::current().socket();
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        std::fs::write(&socket, b"").unwrap();

        let (wake, wake_rx) = TestJobWake::channel(4);

        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(100));
        app.insert_resource(time)
            .add_systems(Update, (finish_connection, start_connection).chain());
        let initial_retry = ServiceConnectRetry::default();
        let initial_attempts = initial_retry.remaining_attempts;
        let runtime = app
            .world_mut()
            .spawn((initial_retry, ServiceWakeCallback(Some(wake.0))))
            .id();

        app.update();
        assert!(app.world().get::<ServiceConnectTask>(runtime).is_some());

        wake_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("connect worker must wake Bevy after sending result");

        app.world_mut()
            .resource_mut::<Time<()>>()
            .advance_by(std::time::Duration::ZERO);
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
        let directory = TestTempDir::new("vmux-svc-backoff").unwrap();
        let _guard = DataDirGuard::set(directory.path());

        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(60));
        app.insert_resource(time)
            .add_systems(Update, start_connection);
        app.world_mut().spawn(Lifetime {
            socket: directory.path().join("missing.sock"),
            lock: directory.path().join("missing.lock"),
            child: None,
            launched: false,
            managed: Host::unmanaged_agent(),
        });
        let runtime = app
            .world_mut()
            .spawn((
                ServiceConnectRetry::default(),
                ServiceWakeCallback(None),
                DaemonBinary(std::path::PathBuf::from("/usr/bin/false")),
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
                .advance_by(std::time::Duration::from_millis(delay + 1));
        }

        assert_eq!(delays, vec![100, 200, 400, 800, 1600, 1600]);
        assert!(app.world().get::<ServiceUnavailable>(runtime).is_some());
    }
}
