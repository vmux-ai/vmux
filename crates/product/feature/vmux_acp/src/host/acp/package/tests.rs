use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{
    Add, Commands, Component, Entity, Name, On, Query, Res, ResMut, Resource, With,
};
use vmux_ecs::{OperationBundle, OperationRetained};
use vmux_job::{BlockingRuntime, BlockingTaskPlugin, BlockingTaskSpawned, JobWake, Lane};
use vmux_os::installer::activation::{Activation, PackageActivationPlugin, RestoreFailed};
use vmux_os::installer::activation_io::{
    Activate, ActivateOutcome, ActivationIoPlugin, BackupOutcome, Restore,
};
use vmux_os::installer::http::{ArtifactHttpPlugin, Get, GetOutcome};
use vmux_os::installer::store::{
    BinLinkRequest, BinLinked, PackageDir, PackageLayout, ReceiptWritten, StoredReceipt,
};
use vmux_test::{Driver, JobWake as TestJobWake, TempDir};
use vmux_tool::io::ObservationIoPlugin;

use super::super::registry::{BinaryTarget, Distribution, PackageDist};
use super::jobs::Staging;
use super::*;

mod activation;
mod preparation;

#[derive(Component)]
struct HeldOutcome;

struct Fixture {
    app: App,
    directory: TempDir,
    operation: Entity,
}

#[derive(Resource)]
struct ActivationFault(bool);

struct ActivationFaultPlugin;

impl Plugin for ActivationFaultPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(cancel_after_backup)
            .add_observer(refuse_activation);
    }
}

fn cancel_after_backup(
    trigger: On<Add<BackupOutcome>>,
    activations: Query<(&Activation, &BackupOutcome)>,
    fault: Res<ActivationFault>,
    mut commands: Commands,
) {
    if !fault.0 {
        return;
    }
    let Ok((activation, BackupOutcome(Ok(moved)))) = activations.get(trigger.event_target()) else {
        return;
    };
    if moved.0 {
        commands
            .entity(activation.owner)
            .insert(OperationState::Canceled);
    }
}

fn refuse_activation(
    trigger: On<Add<Activate>>,
    fault: Res<ActivationFault>,
    mut commands: Commands,
) {
    if fault.0 {
        return;
    }
    commands
        .entity(trigger.event_target())
        .remove::<Activate>()
        .insert(ActivateOutcome(Err("fixture activation refused".into())));
}

#[derive(Resource)]
struct RestoreObstruction(bool);

struct RestoreFaultPlugin;

impl Plugin for RestoreFaultPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ActivationIoPlugin)
            .add_observer(obstruct_restore);
    }
}

fn obstruct_restore(
    trigger: On<Add<Restore>>,
    requests: Query<&Restore>,
    mut fault: ResMut<RestoreObstruction>,
) {
    if !fault.0 {
        return;
    }
    let request = requests.get(trigger.event_target()).unwrap();
    fs::write(&request.target, b"external replacement").unwrap();
    fault.0 = false;
}

impl Fixture {
    fn binary(url: String) -> Self {
        let directory = TempDir::new("vmux-acp-package").unwrap();
        let mut app = App::new();
        app.add_plugins((
            vmux_job::JobsPlugin,
            ObservationIoPlugin,
            PackageActivationPlugin,
            PackagePreparationPlugin,
        ));
        let agent = RegistryAgent {
            id: "agent".into(), name: "Agent".into(), version: Some("1".into()), description: None, icon: None,
            distribution: Distribution {
                binary: Some([(Distribution::host_target().unwrap().into(), BinaryTarget {
                    archive: url, cmd: "agent".into(), sha256: Some(Sha256Digest::try_from("ed16a0c68a7df1e55597fcb7c884140ce292def6116cbaab1fc05045433494b9").unwrap()), args: vec!["--acp".into()], env: Default::default(),
                })].into_iter().collect()),
                npx: None, uvx: None,
            },
        };
        let operation = app
            .world_mut()
            .spawn((
                Name::new("Test package"),
                OperationBundle::try_new("test.acp.package").unwrap(),
                OperationRetained,
                PendingInstall {
                    agent,
                    version: None,
                    store: PackageStore::from(directory.path()),
                },
            ))
            .id();
        Self {
            app,
            directory,
            operation,
        }
    }

    fn notifications(&mut self) -> mpsc::Receiver<()> {
        let (wake, events) = TestJobWake::channel(64);
        self.app.insert_resource(wake);
        events
    }

    fn finish(&mut self) {
        let operation = self.operation;
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(10), |world| {
                world.get::<Released>(operation).is_some() || world.get_entity(operation).is_err()
            })
            .expect("ACP preparation did not drain");
    }
}

fn unexpected_checksum(trigger: On<Add<Get>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .remove::<Get>()
        .insert(GetOutcome(Err("unexpected runtime download".into())));
}

struct ChecksumFixturePlugin;

impl Plugin for ChecksumFixturePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ArtifactHttpPlugin)
            .add_observer(unexpected_checksum);
    }
}
