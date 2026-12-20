use bevy_app::{App, Plugin as BevyPlugin, PreUpdate, Startup};
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use vmux_ecs::time::Clock;
use vmux_ecs::{Operation, OperationRetained};
use vmux_ui::i18n::translate;

use super::{
    ActiveConnectionHandle, ActiveScan, AuthStage, CancelScan, CatalogRefresh,
    ClientOperationSequence, ConnectionAttemptOrigin, ConnectionInvalidateSet, ConnectionNotice,
    ConnectionOps, ConnectionPairing, ConnectionReachable, ConnectionSource, CredentialPersistence,
    CredentialsLoadOp, DisconnectRequest, MobileRoot, PairDraft, PairLinkChanged, PairRequest,
    PairingFailure, PostConnectReadsSynced, RefreshDeadline, ScanCanceled, ScanCompleted,
    ScanGeneration, ScanOpened, ScanRequest, ScanTicket, SourceEpoch, SourceInvalidated,
    SourceUnauthorized,
};
use crate::client::actions::{
    ComposerDraft, ComposerEffectRevision, MediaQueryState, ModelPollState, TeamPollState,
};
use crate::client::credentials::{Credentials, CredentialsPath};
use crate::client::io::LoadCredentialsJob;
use crate::client::presentation::{PublishedConnectionState, PublishedSessionState};
use crate::client::session::{LeaveSession, MobileRoute, SessionGeneration, StreamConnected};
use crate::client::{AdmitSet, InvalidateSet};

pub(super) struct ConnectionLifecyclePlugin;

impl BevyPlugin for ConnectionLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_root)
            .add_systems(
                PreUpdate,
                (change_link, admit_scan, admit_scan_completed, admit_failure)
                    .chain()
                    .in_set(AdmitSet),
            )
            .add_systems(
                PreUpdate,
                (
                    admit_pair,
                    admit_disconnect,
                    handle_unauthorized,
                    cancel_scan,
                )
                    .chain()
                    .in_set(InvalidateSet)
                    .in_set(ConnectionInvalidateSet),
            );
    }
}

fn spawn_root(
    roots: Query<Entity, With<MobileRoot>>,
    sources: Query<(Entity, &SourceEpoch, &CredentialsPath), With<ConnectionSource>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let root =
        match roots.single() {
            Ok(entity) => entity,
            Err(_) => commands
                .spawn((
                    MobileRoot,
                    ClientOperationSequence::default(),
                    MobileRoute::default(),
                    vmux_ui::nav::NavigationSnapshot::<
                        crate::client::presentation::MobileScreenRoute,
                    >::default(),
                    SessionGeneration::default(),
                    StreamConnected::default(),
                    PublishedConnectionState::default(),
                    PublishedSessionState::default(),
                    ComposerDraft::default(),
                    ComposerEffectRevision::default(),
                    MediaQueryState::default(),
                    ModelPollState::default(),
                    TeamPollState::default(),
                ))
                .id(),
        };
    let (source, epoch, path) = match sources.single() {
        Ok((entity, epoch, path)) => (entity, epoch.0, path.clone()),
        Err(_) => {
            let path = CredentialsPath::default();
            let source = commands
                .spawn((
                    ChildOf(root),
                    ConnectionSource,
                    AuthStage::Loading,
                    SourceEpoch(1),
                    PairDraft::default(),
                    ConnectionReachable::default(),
                    PostConnectReadsSynced::default(),
                    ConnectionPairing::default(),
                    ConnectionNotice::default(),
                    CredentialPersistence::Unknown,
                    RefreshDeadline::after(&clock, CatalogRefresh::INTERVAL),
                    ActiveConnectionHandle::default(),
                    ScanGeneration::default(),
                    ActiveScan::default(),
                    path.clone(),
                ))
                .id();
            (source, 1, path)
        }
    };
    commands.spawn((
        Operation::bundle("mobile.credentials.load")
            .unwrap()
            .running(),
        OperationRetained,
        CredentialsLoadOp { source, epoch },
        LoadCredentialsJob { path: path.0 },
    ));
}

fn change_link(
    mut requests: MessageReader<PairLinkChanged>,
    mut sources: Query<(&mut PairDraft, &mut ConnectionNotice), With<ConnectionSource>>,
) {
    let Ok((mut draft, mut notice)) = sources.single_mut() else {
        return;
    };
    for request in requests.read() {
        draft.0.clone_from(&request.0);
        notice.0.clear();
    }
}

fn admit_scan(
    mut requests: MessageReader<ScanRequest>,
    mut sources: Query<
        (Entity, &SourceEpoch, &mut ScanGeneration, &mut ActiveScan),
        With<ConnectionSource>,
    >,
    mut opened: MessageWriter<ScanOpened>,
) {
    let Ok((source, epoch, mut scan_gen, mut active_scan)) = sources.single_mut() else {
        return;
    };
    for _ in requests.read() {
        if active_scan.0.is_some() {
            continue;
        }
        let ticket = ScanTicket {
            source_epoch: epoch.0,
            scan_generation: ConnectionOps::advance_scan(&mut scan_gen),
        };
        active_scan.0 = Some(ticket);
        opened.write(ScanOpened { source, ticket });
    }
}

fn admit_scan_completed(
    mut completed: MessageReader<ScanCompleted>,
    mut sources: Query<(&SourceEpoch, &mut ActiveScan), With<ConnectionSource>>,
    mut pairs: MessageWriter<PairRequest>,
    mut failures: MessageWriter<PairingFailure>,
) {
    let Ok((epoch, mut active_scan)) = sources.single_mut() else {
        return;
    };
    for event in completed.read() {
        let valid = active_scan.0 == Some(event.ticket) && event.ticket.source_epoch == epoch.0;
        if !valid {
            continue;
        }
        active_scan.0 = None;
        match &event.result {
            Ok(link) => {
                pairs.write(PairRequest(link.clone()));
            }
            Err(message) => {
                failures.write(PairingFailure(message.clone()));
            }
        }
    }
}

fn cancel_scan(
    mut cancels: MessageReader<CancelScan>,
    mut sources: Query<(&mut ScanGeneration, &mut ActiveScan), With<ConnectionSource>>,
    mut scan_canceled: MessageWriter<ScanCanceled>,
) {
    if cancels.read().count() == 0 {
        return;
    }
    let Ok((mut scan_gen, mut active_scan)) = sources.single_mut() else {
        return;
    };
    ConnectionOps::advance_scan(&mut scan_gen);
    active_scan.0 = None;
    scan_canceled.write(ScanCanceled);
}

fn admit_failure(
    mut failures: MessageReader<PairingFailure>,
    mut sources: Query<(&mut ConnectionNotice, &mut ConnectionPairing), With<ConnectionSource>>,
) {
    let Ok((mut notice, mut pairing)) = sources.single_mut() else {
        return;
    };
    for failure in failures.read() {
        notice.0.clone_from(&failure.0);
        pairing.0 = false;
    }
}

type PairSourceQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut SourceEpoch,
        &'static mut AuthStage,
        &'static mut PairDraft,
        &'static mut ConnectionNotice,
        &'static mut ConnectionReachable,
        &'static mut PostConnectReadsSynced,
        &'static mut ConnectionPairing,
        &'static mut CredentialPersistence,
        &'static mut ActiveConnectionHandle,
        &'static mut ScanGeneration,
        &'static mut ActiveScan,
    ),
    With<ConnectionSource>,
>;

fn admit_pair(
    mut requests: MessageReader<PairRequest>,
    mut sources: PairSourceQuery,
    mut leaves: MessageWriter<LeaveSession>,
    mut invalidated: MessageWriter<SourceInvalidated>,
    mut scan_canceled: MessageWriter<ScanCanceled>,
    mut ops_cmd: ConnectionOps,
) {
    let Ok((
        source,
        mut epoch,
        mut auth,
        mut draft,
        mut notice,
        mut reachable,
        mut post_connect_synced,
        mut pairing,
        mut persistence,
        mut handle,
        mut scan_gen,
        mut active_scan,
    )) = sources.single_mut()
    else {
        return;
    };
    for request in requests.read() {
        let next_epoch = ConnectionOps::advance_epoch(&mut epoch);
        ConnectionOps::advance_scan(&mut scan_gen);
        active_scan.0 = None;
        scan_canceled.write(ScanCanceled);
        leaves.write(LeaveSession);
        invalidated.write(SourceInvalidated { source });
        if let Some(displaced) = handle.0.take() {
            ops_cmd.schedule_close(displaced);
        }
        *auth = AuthStage::Unpaired;
        draft.0.clone_from(&request.0);
        notice.0.clear();
        reachable.0 = false;
        post_connect_synced.0 = false;
        *persistence = CredentialPersistence::Unknown;
        let credentials = match Credentials::parse(&request.0) {
            Ok(credentials) => credentials,
            Err(message) => {
                pairing.0 = false;
                notice.0 = message;
                continue;
            }
        };
        pairing.0 = true;
        ops_cmd.spawn_attempt(
            source,
            next_epoch,
            ConnectionAttemptOrigin::Pair,
            credentials,
        );
    }
}

type DisconnectSourceQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut SourceEpoch,
        &'static mut AuthStage,
        &'static mut PairDraft,
        &'static mut ConnectionNotice,
        &'static mut ConnectionReachable,
        &'static mut PostConnectReadsSynced,
        &'static mut ConnectionPairing,
        &'static mut CredentialPersistence,
        &'static mut ActiveConnectionHandle,
        &'static mut ScanGeneration,
        &'static mut ActiveScan,
        &'static CredentialsPath,
    ),
    With<ConnectionSource>,
>;

fn admit_disconnect(
    mut requests: MessageReader<DisconnectRequest>,
    mut sources: DisconnectSourceQuery,
    mut leaves: MessageWriter<LeaveSession>,
    mut invalidated: MessageWriter<SourceInvalidated>,
    mut scan_canceled: MessageWriter<ScanCanceled>,
    mut ops_cmd: ConnectionOps,
) {
    if requests.read().count() == 0 {
        return;
    }
    let Ok((
        source,
        mut epoch,
        mut auth,
        mut draft,
        mut notice,
        mut reachable,
        mut post_connect_synced,
        mut pairing,
        mut persistence,
        mut handle,
        mut scan_gen,
        mut active_scan,
        path,
    )) = sources.single_mut()
    else {
        return;
    };
    let next_epoch = ConnectionOps::advance_epoch(&mut epoch);
    ConnectionOps::advance_scan(&mut scan_gen);
    active_scan.0 = None;
    scan_canceled.write(ScanCanceled);
    leaves.write(LeaveSession);
    invalidated.write(SourceInvalidated { source });
    if let Some(displaced) = handle.0.take() {
        ops_cmd.schedule_close(displaced);
    }
    *auth = AuthStage::Unpaired;
    draft.0.clear();
    notice.0.clear();
    reachable.0 = false;
    post_connect_synced.0 = false;
    pairing.0 = false;
    *persistence = CredentialPersistence::Unknown;
    ops_cmd.schedule_remove_credentials(source, next_epoch, path.clone());
}

fn handle_unauthorized(
    mut unauthorized: MessageReader<SourceUnauthorized>,
    mut sources: DisconnectSourceQuery,
    mut leaves: MessageWriter<LeaveSession>,
    mut invalidated: MessageWriter<SourceInvalidated>,
    mut scan_canceled: MessageWriter<ScanCanceled>,
    mut ops_cmd: ConnectionOps,
) {
    for event in unauthorized.read() {
        let Ok((
            source,
            mut epoch,
            mut auth,
            mut draft,
            mut notice,
            mut reachable,
            mut post_connect_synced,
            mut pairing,
            mut persistence,
            mut handle,
            mut scan_gen,
            mut active_scan,
            path,
        )) = sources.get_mut(event.source)
        else {
            continue;
        };
        if epoch.0 != event.epoch {
            continue;
        }
        let next_epoch = ConnectionOps::advance_epoch(&mut epoch);
        ConnectionOps::advance_scan(&mut scan_gen);
        active_scan.0 = None;
        scan_canceled.write(ScanCanceled);
        leaves.write(LeaveSession);
        invalidated.write(SourceInvalidated { source });
        if let Some(displaced) = handle.0.take() {
            ops_cmd.schedule_close(displaced);
        }
        *auth = AuthStage::Unpaired;
        draft.0.clear();
        reachable.0 = false;
        post_connect_synced.0 = false;
        pairing.0 = false;
        *persistence = CredentialPersistence::Unknown;
        notice.0 = translate("mobile-error-pairing-expired");
        ops_cmd.schedule_remove_credentials(source, next_epoch, path.clone());
    }
}
