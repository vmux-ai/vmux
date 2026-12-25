use std::time::Duration;

use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::event::Event;
use bevy_ecs::message::Message;
use bevy_ecs::observer::On;
use bevy_ecs::query::QueryData;
use bevy_ecs::schedule::SystemSet;
use bevy_ecs::system::Commands;
use vmux_ecs::time::{Deadline, DeadlinePlugin};
use vmux_ecs::{OperationBundle, OperationRetained};

use crate::client::credentials::{Credentials, CredentialsPath};
use crate::client::io::{
    CloseConnectionJob, ConnectionHandle, OpenConnectionJob, ReadAgentsJob,
    ReadUpgradedCredentialJob, RemoveCredentialsJob,
};
use crate::client::session::MobileRoute;
use handshake::ConnectionHandshakePlugin;
use lifecycle::ConnectionLifecyclePlugin;
use sync::ConnectionSyncPlugin;

mod handshake;
mod lifecycle;
mod sync;

pub(crate) struct MobileConnectionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ConnectionInvalidateSet;

impl BevyPlugin for MobileConnectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<CatalogRefresh>::default(),
            ConnectionLifecyclePlugin,
            ConnectionHandshakePlugin,
            ConnectionSyncPlugin,
        ))
        .add_message::<PairLinkChanged>()
        .add_message::<PairRequest>()
        .add_message::<ScanRequest>()
        .add_message::<ScanOpened>()
        .add_message::<ScanCompleted>()
        .add_message::<CancelScan>()
        .add_message::<ScanCanceled>()
        .add_message::<PairingFailure>()
        .add_message::<DisconnectRequest>()
        .add_message::<SourceUnauthorized>()
        .add_message::<SourceInvalidated>()
        .add_observer(spawn_attempt)
        .add_observer(spawn_post_connect_reads)
        .add_observer(schedule_close)
        .add_observer(schedule_remove_credentials);
    }
}

#[derive(Component)]
#[require(MobileRoute)]
pub(crate) struct MobileRoot;

#[derive(Component)]
#[require(AuthStage, CredentialPersistence, PostConnectReadsSynced)]
pub(crate) struct ConnectionSource;

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum AuthStage {
    #[default]
    Loading,
    Paired,
    Unpaired,
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SourceEpoch(pub(crate) u64);

#[derive(Component, Default)]
pub(crate) struct PairDraft(pub(crate) String);

#[derive(Component, Default)]
pub(crate) struct ConnectionReachable(pub(crate) bool);

#[derive(Component, Default)]
pub(crate) struct PostConnectReadsSynced(pub(crate) bool);

#[derive(Component, Default)]
pub(crate) struct ConnectionPairing(pub(crate) bool);

#[derive(Component, Default)]
pub(crate) struct ConnectionNotice(pub(crate) String);

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum CredentialPersistence {
    #[default]
    Unknown,
    Persisted,
    Failed,
}

pub(crate) struct CatalogRefresh;

impl CatalogRefresh {
    pub(crate) const INTERVAL: Duration = Duration::from_secs(3);
}

pub(crate) type RefreshDeadline = Deadline<CatalogRefresh>;

#[derive(Component, Default)]
pub(crate) struct ActiveConnectionHandle(pub(crate) Option<ConnectionHandle>);

#[derive(QueryData)]
pub(crate) struct ActiveConnectionSource {
    pub(crate) entity: Entity,
    pub(crate) epoch: &'static SourceEpoch,
    pub(crate) handle: &'static ActiveConnectionHandle,
}

#[derive(Component, Default)]
pub(crate) struct ScanGeneration(pub(crate) u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScanTicket {
    pub source_epoch: u64,
    pub scan_generation: u64,
}

impl ScanTicket {
    pub fn pack(self) -> u64 {
        (self.source_epoch << 32) | (self.scan_generation & 0xffff_ffff)
    }

    pub fn unpack(ticket_id: u64) -> Self {
        Self {
            source_epoch: ticket_id >> 32,
            scan_generation: ticket_id & 0xffff_ffff,
        }
    }
}

#[derive(Component, Default)]
pub(crate) struct ActiveScan(pub(crate) Option<ScanTicket>);

#[derive(Component, Default)]
pub(crate) struct ClientOperationSequence(pub(crate) u64);

#[derive(Message)]
pub struct PairLinkChanged(pub String);

#[derive(Message)]
pub struct PairRequest(pub String);

#[derive(Message)]
pub struct ScanRequest;

#[derive(Message, Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScanOpened {
    pub source: Entity,
    pub ticket: ScanTicket,
}

#[derive(Message)]
pub struct ScanCompleted {
    pub ticket: ScanTicket,
    pub result: Result<String, String>,
}

#[derive(Message)]
pub struct CancelScan;

#[derive(Message, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScanCanceled;

#[derive(Message)]
pub(crate) struct PairingFailure(pub(crate) String);

#[derive(Message)]
pub struct DisconnectRequest;

#[derive(Message)]
pub(crate) struct SourceUnauthorized {
    pub(crate) source: Entity,
    pub(crate) epoch: u64,
}

#[derive(Message)]
pub(crate) struct SourceInvalidated {
    pub(crate) source: Entity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ConnectionAttemptOrigin {
    Restore,
    Pair,
}

#[derive(Component)]
struct CredentialsLoadOp {
    source: Entity,
    epoch: u64,
}

#[derive(Component)]
struct ConnectionAttempt {
    source: Entity,
    epoch: u64,
    origin: ConnectionAttemptOrigin,
    handle: Option<ConnectionHandle>,
}

#[derive(Component)]
struct CatalogRefreshOp {
    source: Entity,
    epoch: u64,
}

#[derive(Component)]
struct CatalogAgentsOp {
    source: Entity,
    epoch: u64,
}

#[derive(Component)]
struct CredentialUpgradeOp {
    source: Entity,
    epoch: u64,
}

#[derive(Component)]
struct CredentialPersistOp {
    source: Entity,
    epoch: u64,
}

#[derive(Component)]
struct CredentialRemoveOp {
    source: Entity,
    epoch: u64,
}

#[derive(Component)]
struct ConnectionCloseOp;

#[derive(Event)]
pub(super) struct SpawnConnectionAttempt {
    pub(super) source: Entity,
    pub(super) epoch: u64,
    pub(super) origin: ConnectionAttemptOrigin,
    pub(super) credentials: Credentials,
}

#[derive(Event)]
pub(super) struct SpawnPostConnectReads {
    pub(super) source: Entity,
    pub(super) epoch: u64,
    pub(super) handle: ConnectionHandle,
}

#[derive(Event)]
pub(super) struct CloseConnectionRequest(pub(super) ConnectionHandle);

#[derive(Event)]
pub(super) struct RemoveCredentialsRequest {
    pub(super) source: Entity,
    pub(super) epoch: u64,
    pub(super) path: CredentialsPath,
}

fn spawn_attempt(trigger: On<SpawnConnectionAttempt>, mut commands: Commands) {
    let request = trigger.event();
    commands.spawn((
        OperationBundle::try_new("mobile.connection.open")
            .unwrap()
            .running(),
        OperationRetained,
        ConnectionAttempt {
            source: request.source,
            epoch: request.epoch,
            origin: request.origin,
            handle: None,
        },
        OpenConnectionJob {
            credentials: request.credentials.clone(),
        },
    ));
}

fn spawn_post_connect_reads(trigger: On<SpawnPostConnectReads>, mut commands: Commands) {
    let request = trigger.event();
    commands.spawn((
        OperationBundle::try_new("mobile.catalog.agents")
            .unwrap()
            .running(),
        OperationRetained,
        CatalogAgentsOp {
            source: request.source,
            epoch: request.epoch,
        },
        ReadAgentsJob {
            handle: request.handle.clone(),
        },
    ));
    commands.spawn((
        OperationBundle::try_new("mobile.credentials.upgrade")
            .unwrap()
            .running(),
        OperationRetained,
        CredentialUpgradeOp {
            source: request.source,
            epoch: request.epoch,
        },
        ReadUpgradedCredentialJob {
            handle: request.handle.clone(),
        },
    ));
}

fn schedule_close(trigger: On<CloseConnectionRequest>, mut commands: Commands) {
    let handle = trigger.event().0.clone();
    handle.seal();
    commands.spawn((
        OperationBundle::try_new("mobile.connection.close")
            .unwrap()
            .running(),
        OperationRetained,
        ConnectionCloseOp,
        CloseConnectionJob { handle },
    ));
}

fn schedule_remove_credentials(trigger: On<RemoveCredentialsRequest>, mut commands: Commands) {
    let request = trigger.event();
    let bundle = OperationBundle::try_new("mobile.credentials.remove")
        .unwrap()
        .running();
    commands.spawn((
        bundle,
        OperationRetained,
        CredentialRemoveOp {
            source: request.source,
            epoch: request.epoch,
        },
        RemoveCredentialsJob {
            path: request.path.0.clone(),
        },
    ));
}
