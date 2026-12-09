use std::{collections::VecDeque, sync::Arc};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::{Real, Time};

use crate::DaemonBinary;
#[cfg(target_os = "macos")]
use crate::registry::RegistrationStep;
use crate::registry::{Backend, RegistrationError};
use vmux_api::protocol::ClientMessage;
use vmux_ecs::JobWake;
use vmux_ecs::service::{
    Restarting, ServiceConnected, ServiceInbound, ServiceMessageIngressSet, ServiceRequest,
    ServiceUnavailable, ShutdownSet,
};
use vmux_feature::manifest::FeaturePlugin;

use super::client::{ServiceClient, ServiceHandle, ServiceWake};
use super::retry::{RetryBackoff, ServiceConnectRetry};

#[derive(Component)]
#[allow(unknown_lints, vmux_ecs_ownership)]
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

#[derive(Resource)]
struct Lifetime {
    socket: std::path::PathBuf,
    lock: std::path::PathBuf,
    child: Option<std::process::Child>,
    launched: bool,
    #[cfg(target_os = "macos")]
    managed: Option<crate::LaunchAgent>,
}

impl Default for Lifetime {
    fn default() -> Self {
        let paths = crate::ServicePaths::current();
        Self {
            socket: paths.socket(),
            lock: paths.daemon_lock(),
            child: None,
            launched: false,
            #[cfg(target_os = "macos")]
            managed: if crate::ServicePaths::build_profile() == "release"
                && !vmux_profile::SessionEnvironment::requires_inherited_service_environment()
            {
                Some(crate::LaunchAgent::for_profile("release"))
            } else {
                None
            },
        }
    }
}

struct LifetimeShutdown<'a>(&'a mut Lifetime);

impl LifetimeShutdown<'_> {
    fn stop(&mut self) -> std::io::Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.0.launched && (!self.0.socket.exists() || !self.0.lock.exists()) {
            if let Some(child) = &mut self.0.child
                && matches!(child.try_wait(), Ok(Some(_)))
            {
                self.0.child = None;
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let ready = self.0.socket.exists() && self.0.lock.exists();
        let result = if self.0.launched && !ready {
            Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Vmux service did not finish startup before shutdown",
            ))
        } else {
            crate::RuntimeHandoff::shutdown_runtime(
                &self.0.socket,
                &self.0.lock,
                deadline.saturating_duration_since(std::time::Instant::now()),
            )
        };
        #[cfg(target_os = "macos")]
        let result = if self.0.child.is_none()
            && let Some(agent) = &self.0.managed
            && let Err(error) = &result
            && matches!(
                error.kind(),
                std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::BrokenPipe
            ) {
            agent.bootout()?;
            crate::RuntimeHandoff::shutdown_runtime(
                &self.0.socket,
                &self.0.lock,
                std::time::Duration::from_secs(3),
            )
        } else {
            result
        };
        if let Some(mut child) = self.0.child.take() {
            while matches!(child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            if let Err(error) = child.wait()
                && result.is_ok()
            {
                return Err(error);
            }
        }
        result
    }
}

impl Drop for Lifetime {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let _ = vmux_spawn::Reaper::start(child);
        }
    }
}

impl Plugin for ServicePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<crate::Feature>::default(),
            super::control_delivery::ControlDeliveryPlugin,
        ))
        .init_resource::<Lifetime>()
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
    }
}

fn shutdown(
    mut exits: MessageReader<AppExit>,
    restarting: Option<Res<Restarting>>,
    mut lifetime: ResMut<Lifetime>,
) {
    if exits.read().count() == 0 || restarting.is_some() {
        return;
    }
    if let Err(error) = LifetimeShutdown(&mut lifetime).stop() {
        tracing::error!(%error, "application service shutdown failed");
    }
}

fn start(mut commands: Commands, wake: Option<Res<JobWake>>) {
    let wake = wake.map(|wake| {
        let waker = vmux_ecs::JobWakeOps(&wake).waker();
        Arc::new(move || {
            waker.wake_by_ref();
        }) as ServiceWake
    });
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
    mut lifetime: ResMut<Lifetime>,
) {
    for (entity, binary, registration) in &registrations {
        #[cfg(target_os = "macos")]
        let result = {
            let mut result = Ok(());
            for step in registration.0.registration_steps() {
                let step_result = match step {
                    RegistrationStep::CleanupLegacy => {
                        match crate::cleanup::LegacyRegistrations::current()
                            .and_then(crate::cleanup::LegacyRegistrations::cleanup)
                        {
                            Ok(0) => {}
                            Ok(count) => {
                                tracing::info!(removed = count, "removed legacy launchd plists")
                            }
                            Err(error) => tracing::warn!(
                                %error,
                                "legacy plist cleanup failed (continuing)"
                            ),
                        }
                        Ok(())
                    }
                    RegistrationStep::UnregisterMainApp => {
                        if let Err(error) = crate::sm_app_service::MainAppService::unregister() {
                            tracing::debug!(
                                %error,
                                "unregister main app login item (ignored)"
                            );
                        }
                        Ok(())
                    }
                    RegistrationStep::UnregisterEmbeddedAgent => {
                        if let Err(error) = crate::sm_app_service::AgentService::new(
                            crate::bundle::EMBEDDED_AGENT_PLIST,
                        )
                        .unregister()
                        {
                            tracing::debug!(%error, "unregister embedded agent (ignored)");
                        }
                        Ok(())
                    }
                    RegistrationStep::RegisterEmbeddedAgent => {
                        crate::sm_app_service::AgentService::new(
                            crate::bundle::EMBEDDED_AGENT_PLIST,
                        )
                        .register()
                        .map_err(RegistrationError::from)
                    }
                    RegistrationStep::KickstartEmbeddedAgent => {
                        crate::LaunchAgent::for_profile("release")
                            .kickstart()
                            .map_err(RegistrationError::from)
                    }
                    RegistrationStep::EnsureLaunchAgent => {
                        crate::LaunchAgent::for_profile(crate::ServicePaths::build_profile())
                            .ensure_running(&binary.0)
                            .map_err(RegistrationError::from)
                    }
                };
                if step_result.is_err() {
                    result = step_result;
                    break;
                }
            }
            result
        };
        #[cfg(not(target_os = "macos"))]
        let result: Result<(), RegistrationError> = {
            let _ = (binary, &registration.0);
            Ok(())
        };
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

#[cfg(unix)]
fn launch_detached(
    launches: Query<(Entity, &DaemonBinary), With<DetachedServiceLaunch>>,
    mut commands: Commands,
    mut lifetime: ResMut<Lifetime>,
) {
    for (entity, binary) in &launches {
        Backend::prepare_detached_spawn(binary);
        let result = crate::driver::service::ServiceFsIo::spawn_detached(&binary.0);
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
    mut lifetime: Option<ResMut<Lifetime>>,
    mut commands: Commands,
) {
    let delta = real_time.map_or_else(
        || virtual_time.map_or(std::time::Duration::ZERO, |time| time.delta()),
        |time| time.delta(),
    );
    for (entity, mut retry, wake, binary) in &mut runtimes {
        retry.timer.tick(delta);
        if !retry.timer.just_finished() {
            RetryBackoff(&mut retry).poll_wake(job_wake.as_deref());
            continue;
        }
        if crate::ServicePaths::current().socket().exists() {
            let (sender, receiver) = crossbeam_channel::bounded(1);
            let wake = wake.0.clone();
            if std::thread::Builder::new()
                .name("service-connect-worker".into())
                .spawn(move || {
                    let _ = sender.send(ServiceHandle::connect(wake.clone()));
                    if let Some(wake) = &wake {
                        wake();
                    }
                })
                .is_ok()
            {
                commands.entity(entity).insert(ServiceConnectTask(receiver));
                continue;
            }
        } else if let (Some(binary), Some(lifetime)) = (binary, lifetime.as_deref_mut())
            && lifetime
                .child
                .as_mut()
                .is_none_or(|child| child.try_wait().ok().flatten().is_some())
            && !ServiceHandle::service_running()
        {
            let requires_registration =
                Backend::requires_registration(binary, crate::ServicePaths::build_profile());
            if !(requires_registration && lifetime.launched) {
                lifetime.child = None;
                if requires_registration {
                    commands
                        .entity(entity)
                        .insert(ServiceRegistration(Backend::for_binary(binary)));
                } else {
                    commands.entity(entity).insert(DetachedServiceLaunch);
                }
            }
        }
        if let Some(message) = RetryBackoff(&mut retry).failed(job_wake.as_deref()) {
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
                    .insert((ServiceClient(handle), ServiceConnected));
            }
            Err(crossbeam_channel::TryRecvError::Empty) => {}
            Ok(None) | Err(crossbeam_channel::TryRecvError::Disconnected) => {
                let mut service = commands.entity(entity);
                service.remove::<ServiceConnectTask>();
                if let Some(message) = RetryBackoff(&mut retry).failed(job_wake.as_deref()) {
                    tracing::error!(message);
                    service.insert(ServiceUnavailable(message.to_string()));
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
        wake();
    }
}

fn reconnect_disconnected(
    disconnected: Query<Entity, Added<ServiceDisconnected>>,
    job_wake: Option<Res<JobWake>>,
    mut lifetime: Option<ResMut<Lifetime>>,
    mut commands: Commands,
) {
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
        vmux_ecs::JobWakeOps::wake_if(job_wake.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitting_during_daemon_startup_waits_for_and_stops_the_owned_child() {
        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("own.sock");
        let lock = directory.path().join("own.lock");
        let child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut app = App::new();
        app.add_plugins(ServicePlugin).add_message::<AppExit>();
        app.insert_resource(Lifetime {
            socket: socket.clone(),
            lock: lock.clone(),
            child: Some(child),
            launched: true,
            #[cfg(target_os = "macos")]
            managed: None,
        });
        let server = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let lease = std::fs::File::create(lock).unwrap();
            lease.lock().unwrap();
            let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            let payload = vmux_transport::service::ServiceCodec::read_raw_blocking(&mut stream)
                .unwrap()
                .unwrap();
            assert!(matches!(
                rkyv::from_bytes::<ClientMessage, rkyv::rancor::Error>(&payload).unwrap(),
                ClientMessage::Shutdown
            ));
            assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) }, 0);
        });
        app.world_mut().write_message(AppExit::Success);
        app.world_mut().run_schedule(Last);
        server.join().unwrap();
        assert!(app.world().resource::<Lifetime>().child.is_none());
        assert_eq!(unsafe { libc::kill(pid as libc::pid_t, 0) }, -1);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }

    #[test]
    fn final_application_frame_stops_its_service_while_restart_preserves_it() {
        for restarting in [false, true] {
            let directory = tempfile::tempdir().unwrap();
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
                    let payload =
                        vmux_transport::service::ServiceCodec::read_raw_blocking(&mut stream)
                            .unwrap()
                            .unwrap();
                    let message =
                        rkyv::from_bytes::<ClientMessage, rkyv::rancor::Error>(&payload).unwrap();
                    assert!(matches!(message, ClientMessage::Shutdown));
                }
            });
            let mut app = App::new();
            app.add_plugins(ServicePlugin).add_message::<AppExit>();
            app.insert_resource(Lifetime {
                socket,
                lock: directory.path().join("own.lock"),
                child: None,
                launched: false,
                #[cfg(target_os = "macos")]
                managed: None,
            });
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

    struct CountingWake {
        count: std::sync::atomic::AtomicUsize,
        notify: crossbeam_channel::Sender<()>,
    }

    impl std::task::Wake for CountingWake {
        fn wake(self: Arc<Self>) {
            self.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = self.notify.try_send(());
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = self.notify.try_send(());
        }
    }

    #[test]
    #[serial_test::serial]
    fn connect_worker_wakes_bevy_promptly_after_sending_connect_result() {
        let directory = tempfile::tempdir().unwrap();
        let _guard = DataDirGuard::set(directory.path());
        let socket = crate::ServicePaths::current().socket();
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        std::fs::write(&socket, b"").unwrap();

        let (wake_tx, wake_rx) = crossbeam_channel::bounded(4);
        let counter = Arc::new(CountingWake {
            count: std::sync::atomic::AtomicUsize::new(0),
            notify: wake_tx,
        });
        let waker = std::task::Waker::from(counter.clone());
        let service_wake: ServiceWake = Arc::new(move || {
            waker.wake_by_ref();
        });

        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(100));
        app.insert_resource(time)
            .add_systems(Update, (finish_connection, start_connection).chain());
        let initial_retry = ServiceConnectRetry::default();
        let initial_attempts = initial_retry.remaining_attempts;
        let runtime = app
            .world_mut()
            .spawn((initial_retry, ServiceWakeCallback(Some(service_wake))))
            .id();

        app.update();
        assert!(app.world().get::<ServiceConnectTask>(runtime).is_some());

        wake_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("connect worker must wake Bevy after sending result");
        assert!(counter.count.load(std::sync::atomic::Ordering::SeqCst) >= 1);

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
        let directory = tempfile::tempdir().unwrap();
        let _guard = DataDirGuard::set(directory.path());

        let mut app = App::new();
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(60));
        app.insert_resource(time)
            .insert_resource(Lifetime {
                socket: directory.path().join("missing.sock"),
                lock: directory.path().join("missing.lock"),
                child: None,
                launched: false,
                #[cfg(target_os = "macos")]
                managed: None,
            })
            .add_systems(Update, start_connection);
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
