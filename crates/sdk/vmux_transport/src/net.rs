use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, Resource, SystemSet};

pub use device_sync::{
    DeviceKeyRotateRequest, DeviceKeyRotated, DeviceListApplied, DeviceListApplyRequest,
    DeviceSyncPlugin, DeviceSyncRejected, DeviceSyncRejection, DeviceSyncState,
    SyncedDeviceDescriptor, TrustedDevice,
};
pub use link_watcher::{LinkWatcherConfig, LinkWatcherPlugin, LinkWatcherState, RawLinkEvent};
use model::NextSessionSeq;
pub use model::{
    ActivePath, AdvanceNetClock, CandidatePath, LocalNode, NearestRelay, NearestRelaySelected,
    NetClockMs, NetworkGeneration, NetworkLinkChanged, NodeDeviceId, PathKind, PathUpgraded, Peer,
    PeerConnectRequested, PeerListSynced, PeerPathDegraded, PeerPresence, PeerPublicKey,
    PeerRevokeRequested, PeerRevoked, ProbeOutcome, ProbeSampleRecorded, ProbeState, RegionRtt,
    RelayProbeRecorded, RelayRegion, RelayRegionId, ReprobeRequested, Revoked, RttSample,
    SwitchCooldown, SyncedCandidateDescriptor, SyncedPeerDescriptor,
};
use reconcile::ReconcilePlugin;
use relay::RelayPlugin;
use route::RoutePlugin;
pub use tunnel_frame::{MAX_TCP443_FRAME_BYTES, Tcp443Frame, Tcp443FrameError};

mod device_sync;
mod link_watcher;
mod model;
mod reconcile;
mod relay;
mod route;
mod tunnel_frame;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NetSet {
    Ingest,
    Reconcile,
    Route,
}

#[derive(Resource, Default)]
struct NetInstalled;

pub struct NetPlugin;

impl Plugin for NetPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<NetInstalled>() {
            return;
        }
        app.init_resource::<NetInstalled>()
            .init_resource::<NextSessionSeq>()
            .add_message::<AdvanceNetClock>()
            .add_message::<NetworkLinkChanged>()
            .add_message::<PeerListSynced>()
            .add_message::<PeerConnectRequested>()
            .add_message::<PeerRevokeRequested>()
            .add_message::<ProbeSampleRecorded>()
            .add_message::<RelayProbeRecorded>()
            .add_message::<PathUpgraded>()
            .add_message::<PeerPathDegraded>()
            .add_message::<PeerRevoked>()
            .add_message::<NearestRelaySelected>()
            .add_message::<ReprobeRequested>()
            .configure_sets(
                Update,
                (NetSet::Ingest, NetSet::Reconcile, NetSet::Route).chain(),
            )
            .add_plugins((ReconcilePlugin, RoutePlugin, RelayPlugin));
    }
}
