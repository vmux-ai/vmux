use std::io::{Read, Write};
use std::net::TcpListener;

use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{Add, Commands, Entity, Name, On, Query, Res, ResMut, Resource, With};
use vmux_artifact::activation::{Request as Activation, RestoreFailed};
use vmux_artifact::activation_io::{Activate, Backup, Restore};
use vmux_artifact::http::Get;
use vmux_ecs::{Operation, OperationRetained};
use vmux_job::{JobRequest, JobResult};

use super::super::registry::{BinaryTarget, Distribution, PackageDist};
use super::*;
use crate::driver::package::{Staging, StagingTransfer};

mod activation;
mod preparation;

#[derive(Clone)]
struct Held {
    started: std::sync::mpsc::Sender<()>,
    release: std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<()>>>,
    staging: Staging,
}

impl vmux_job::Job for Held {
    type Output = ();

    fn run(self) -> Self::Output {
        let _staging = self.staging;
        self.started.send(()).unwrap();
        self.release
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
    }
}

struct Fixture {
    app: App,
    directory: tempfile::TempDir,
    operation: Entity,
}

#[derive(Resource)]
struct ActivationFault(bool);

struct WakeChannel(std::sync::mpsc::SyncSender<()>);

impl std::task::Wake for WakeChannel {
    fn wake(self: std::sync::Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

struct ActivationFaultPlugin;

impl Plugin for ActivationFaultPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(cancel_after_backup)
            .add_observer(refuse_activation);
    }
}

fn cancel_after_backup(
    trigger: On<Add<JobResult<Backup>>>,
    activations: Query<(&Activation, &JobResult<Backup>)>,
    fault: Res<ActivationFault>,
    mut commands: Commands,
) {
    if !fault.0 {
        return;
    }
    let Ok((activation, JobResult(Ok(Ok(moved))))) = activations.get(trigger.event_target()) else {
        return;
    };
    if moved.0 {
        commands
            .entity(activation.owner)
            .insert(OperationState::Canceled);
    }
}

fn refuse_activation(
    trigger: On<Add<JobRequest<Activate>>>,
    fault: Res<ActivationFault>,
    mut commands: Commands,
) {
    if fault.0 {
        return;
    }
    commands
        .entity(trigger.event_target())
        .remove::<JobRequest<Activate>>()
        .insert(JobResult::<Activate>(Err(
            "fixture activation refused".into()
        )));
}

#[derive(Resource)]
struct RestoreObstruction(bool);

struct RestoreFaultPlugin;

impl Plugin for RestoreFaultPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_job::JobPlugin<Restore>>() {
            app.add_plugins(vmux_job::JobPlugin::<Restore>::default());
        }
        app.add_observer(obstruct_restore);
    }
}

fn obstruct_restore(
    trigger: On<Add<JobRequest<Restore>>>,
    requests: Query<&JobRequest<Restore>>,
    mut fault: ResMut<RestoreObstruction>,
) {
    if !fault.0 {
        return;
    }
    let request = requests.get(trigger.event_target()).unwrap();
    std::fs::write(&request.0.target, b"external replacement").unwrap();
    fault.0 = false;
}

impl Fixture {
    fn binary(url: String) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((
            vmux_tool::io::ObservationIoPlugin,
            vmux_artifact::activation::PackageActivationPlugin,
            PackagePreparationPlugin,
        ));
        let agent = RegistryAgent {
            id: "agent".into(), name: "Agent".into(), version: Some("1".into()), description: None, icon: None,
            distribution: Distribution {
                binary: Some([(crate::host::acp::registry_target::RegistryAgentOps::host_target().unwrap().into(), BinaryTarget {
                    archive: url, cmd: "agent".into(), sha256: Some(Sha256Digest::parse("ed16a0c68a7df1e55597fcb7c884140ce292def6116cbaab1fc05045433494b9").unwrap()), args: vec!["--acp".into()], env: Default::default(),
                })].into_iter().collect()),
                npx: None, uvx: None,
            },
        };
        let operation = app
            .world_mut()
            .spawn((
                Name::new("Test package"),
                Operation::bundle("test.acp.package").unwrap(),
                OperationRetained,
                Request {
                    agent,
                    version: None,
                    store: PackageStore::at(directory.path()),
                },
            ))
            .id();
        Self {
            app,
            directory,
            operation,
        }
    }

    fn notifications(&mut self) -> std::sync::mpsc::Receiver<()> {
        let (wake, events) = std::sync::mpsc::sync_channel(64);
        self.app
            .insert_resource(vmux_ecs::JobWake(std::task::Waker::from(
                std::sync::Arc::new(WakeChannel(wake)),
            )));
        events
    }

    fn finish(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.app.world().get::<Released>(self.operation).is_none()
            && self.app.world().get_entity(self.operation).is_ok()
        {
            self.app.update();
            assert!(
                std::time::Instant::now() < deadline,
                "ACP preparation did not drain"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

fn unexpected_checksum(trigger: On<Add<JobRequest<Get>>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .remove::<JobRequest<Get>>()
        .insert(JobResult::<Get>(Err("unexpected runtime download".into())));
}

struct ChecksumFixturePlugin;

impl Plugin for ChecksumFixturePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_job::JobPlugin<Get>>() {
            app.add_plugins(vmux_job::JobPlugin::<Get>::default());
        }
        app.add_observer(unexpected_checksum);
    }
}
