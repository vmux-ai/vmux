use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use tokio::sync::oneshot;
use vmux_api::protocol::ClientMessage;
use vmux_ecs::time::DeadlinePlugin;
use vmux_job::process::Reaper;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_profile::Product;
use vmux_transport::{Restarting, ServiceInbound, ServiceRequest, ShutdownSet};

use super::client::{ServiceHandle, ServiceWake};
use super::registry::Backend;
use crate::platform::{DefaultManagedAgent, ManagedAgent, ManagedAgentBootedOut};
use crate::storage::handoff::RuntimeShutdown;
use connect::ConnectPlugin;
use launch::LaunchPlugin;

mod connect;
mod launch;
#[cfg(test)]
mod tests;

#[derive(Component)]
pub(super) struct ServiceWakeCallback(pub(super) Option<ServiceWake>);

pub(super) struct ConnectRetryWake;

#[derive(Component)]
pub(super) struct ServiceConnectTask(pub(super) oneshot::Receiver<Option<ServiceHandle>>);

#[derive(Component, Default)]
pub(super) struct PendingServiceRequests(pub(super) VecDeque<ClientMessage>);

#[derive(Component)]
pub(super) struct ServiceDisconnected;

#[derive(Component)]
pub(super) struct ServiceRegistration(pub(super) Backend);

#[derive(Component)]
pub(super) struct DetachedServiceLaunch;

#[derive(Component)]
pub(super) struct ServiceLaunchCompleted;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServicePlugin {
    pub client: bool,
    pub daemon: bool,
    pub cli: bool,
}

impl Default for ServicePlugin {
    fn default() -> Self {
        Self {
            client: true,
            daemon: false,
            cli: false,
        }
    }
}

#[derive(Component)]
pub(super) struct Lifetime {
    pub(super) socket: PathBuf,
    pub(super) lock: PathBuf,
    pub(super) child: Option<Child>,
    pub(super) launched: bool,
    pub(super) managed: ManagedAgent,
}

impl Default for Lifetime {
    fn default() -> Self {
        let paths = crate::ServicePaths::current();
        Self {
            socket: paths.socket(),
            lock: paths.daemon_lock(),
            child: None,
            launched: false,
            managed: DefaultManagedAgent::from(()).0,
        }
    }
}

impl Drop for Lifetime {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let _ = <()>::try_from(Reaper(child));
        }
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum ServiceUpdatePhase {
    Connect,
    Launch,
}

impl Plugin for ServicePlugin {
    fn build(&self, app: &mut App) {
        if self.client || self.cli {
            app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        }
        if self.client {
            app.add_plugins((
                DeadlinePlugin::<ConnectRetryWake>::default(),
                super::control_delivery::ControlDeliveryPlugin,
                super::remote_storage::RemoteStoragePlugin,
                LaunchPlugin,
                ConnectPlugin,
            ))
            .add_message::<ServiceRequest>()
            .add_message::<ServiceInbound>()
            .configure_sets(
                Update,
                (ServiceUpdatePhase::Connect, ServiceUpdatePhase::Launch).chain(),
            )
            .configure_sets(Last, vmux_store::AutoSaveSet::Flush.before(ShutdownSet))
            .add_systems(Last, shutdown.in_set(ShutdownSet));
            let world = app.world_mut();
            if world.query::<&Lifetime>().iter(world).next().is_none() {
                world.spawn((Name::new("Service lifetime"), Lifetime::default()));
            }
        }
        if self.daemon {
            app.add_plugins(super::server::ServiceDaemonPlugin);
        }
        if self.cli {
            app.add_plugins(super::cli::ServiceCliPlugin);
        }
    }
}

fn shutdown(
    mut exits: PopulatedMessageReader<AppExit>,
    restarting: Option<Res<Restarting>>,
    If(mut lifetime): If<Single<&mut Lifetime>>,
) {
    exits.clear();
    if restarting.is_some() {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while lifetime.launched && (!lifetime.socket.exists() || !lifetime.lock.exists()) {
        if let Some(child) = &mut lifetime.child
            && matches!(child.try_wait(), Ok(Some(_)))
        {
            lifetime.child = None;
            return;
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let ready = lifetime.socket.exists() && lifetime.lock.exists();
    let result = if lifetime.launched && !ready {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "{} service did not finish startup before shutdown",
                Product::NAME
            ),
        ))
    } else {
        RuntimeShutdown::try_from((
            lifetime.socket.as_path(),
            lifetime.lock.as_path(),
            deadline.saturating_duration_since(Instant::now()),
        ))
        .map(|_| ())
    };
    let mut result = if lifetime.child.is_none()
        && let Err(error) = &result
        && matches!(
            error.kind(),
            io::ErrorKind::TimedOut
                | io::ErrorKind::WouldBlock
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::BrokenPipe
        ) {
        match ManagedAgentBootedOut::try_from(&lifetime.managed).map(|booted| booted.0) {
            Ok(true) => RuntimeShutdown::try_from((
                lifetime.socket.as_path(),
                lifetime.lock.as_path(),
                Duration::from_secs(3),
            ))
            .map(|_| ()),
            Ok(false) => result,
            Err(error) => Err(error),
        }
    } else {
        result
    };
    if let Some(mut child) = lifetime.child.take() {
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(25));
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
