use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::MessageWriter;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Query, Res};
use vmux_ecs::time::Clock;
use vmux_ecs::{OperationRetained, OperationState};
use vmux_ui::i18n::translate;

use super::{
    ActiveConnectionHandle, AuthStage, CatalogRefresh, ConnectionAttempt, ConnectionAttemptOrigin,
    ConnectionCloseOp, ConnectionNotice, ConnectionOps, ConnectionPairing, ConnectionReachable,
    ConnectionSource, CredentialsLoadOp, PairDraft, PostConnectReadsSynced, RefreshDeadline,
    SourceEpoch,
};
use crate::client::MaterializeAdoptSet;
use crate::client::catalog::ReconcileSessions;
use crate::client::credentials::CredentialsPath;
use crate::client::io::{
    CloseConnectionReceipt, LoadCredentialsReceipt, OpenConnectionReceipt, ReadSessionsJob,
    ReadSessionsReceipt, UpgradedPairCredentials,
};
use crate::driver::remote::ApiError;

pub(super) struct ConnectionHandshakePlugin;

impl BevyPlugin for ConnectionHandshakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                adopt_loaded_credentials,
                adopt_opened,
                adopt_attempt_sessions,
                retire_closed,
            )
                .in_set(MaterializeAdoptSet),
        );
    }
}

fn adopt_loaded_credentials(
    mut ops: Query<(Entity, &CredentialsLoadOp, &mut LoadCredentialsReceipt)>,
    mut sources: Query<
        (
            &mut SourceEpoch,
            &mut AuthStage,
            &mut PairDraft,
            &mut ConnectionNotice,
        ),
        With<ConnectionSource>,
    >,
    mut ops_cmd: ConnectionOps,
) {
    for (entity, op, receipt) in &mut ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<LoadCredentialsReceipt>()
            .remove::<OperationRetained>()
            .insert(OperationState::Succeeded);
        let Ok((mut epoch, mut auth, mut draft, mut notice)) = sources.get_mut(op.source) else {
            continue;
        };
        if epoch.0 != op.epoch {
            continue;
        }
        match &receipt.0 {
            Ok(Some(credentials)) => {
                draft.0 = credentials.pairing_url();
                let next_epoch = ConnectionOps::advance_epoch(&mut epoch);
                ops_cmd.spawn_attempt(
                    op.source,
                    next_epoch,
                    ConnectionAttemptOrigin::Restore,
                    credentials.clone(),
                );
            }
            Ok(None) => {
                *auth = AuthStage::Unpaired;
            }
            Err(error) => {
                *auth = AuthStage::Unpaired;
                notice.0 = error.clone();
            }
        }
    }
}

fn adopt_opened(
    mut ops: Query<(Entity, &mut ConnectionAttempt, &OpenConnectionReceipt)>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut AuthStage,
            &mut ConnectionPairing,
            &mut ConnectionNotice,
            &CredentialsPath,
        ),
        With<ConnectionSource>,
    >,
    mut ops_cmd: ConnectionOps,
) {
    for (entity, mut attempt, receipt) in &mut ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<OpenConnectionReceipt>();
        let Ok((epoch, mut auth, mut pairing, mut notice, path)) = sources.get_mut(attempt.source)
        else {
            if let Ok(handle) = &receipt.0 {
                ops_cmd.schedule_close(handle.clone());
            }
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        };
        if epoch.0 != attempt.epoch {
            if let Ok(handle) = &receipt.0 {
                ops_cmd.schedule_close(handle.clone());
            }
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        }
        match &receipt.0 {
            Ok(handle) => {
                attempt.handle = Some(handle.clone());
                ops_cmd.commands.entity(entity).insert(ReadSessionsJob {
                    handle: handle.clone(),
                });
            }
            Err(error) => {
                pairing.0 = false;
                *auth = AuthStage::Unpaired;
                notice.0 = error.to_string();
                if attempt.origin == ConnectionAttemptOrigin::Restore {
                    ops_cmd.schedule_remove_credentials(
                        attempt.source,
                        attempt.epoch,
                        path.clone(),
                    );
                }
                ops_cmd.retire(entity, OperationState::Failed);
            }
        }
    }
}

type AttemptSourceQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static SourceEpoch,
        &'static mut AuthStage,
        &'static mut PairDraft,
        &'static mut ConnectionNotice,
        &'static mut ConnectionReachable,
        &'static mut PostConnectReadsSynced,
        &'static mut ConnectionPairing,
        &'static mut ActiveConnectionHandle,
        &'static CredentialsPath,
    ),
    With<ConnectionSource>,
>;

fn adopt_attempt_sessions(
    mut ops: Query<(
        Entity,
        &mut ConnectionAttempt,
        &ReadSessionsReceipt,
        Option<&UpgradedPairCredentials>,
    )>,
    mut sources: AttemptSourceQuery,
    clock: Res<Clock>,
    mut reconcile: MessageWriter<ReconcileSessions>,
    mut ops_cmd: ConnectionOps,
) {
    for (entity, mut attempt, receipt, upgraded) in &mut ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<(ReadSessionsReceipt, UpgradedPairCredentials)>();
        let candidate = attempt.handle.take();
        let source = match sources.get_mut(attempt.source) {
            Ok(source) if source.0.0 == attempt.epoch => source,
            _ => {
                if let Some(handle) = candidate {
                    ops_cmd.schedule_close(handle);
                }
                ops_cmd.retire(entity, OperationState::Canceled);
                continue;
            }
        };
        let (
            _,
            mut auth,
            mut draft,
            mut notice,
            mut reachable,
            mut post_connect_synced,
            mut pairing,
            mut active_handle,
            path,
        ) = source;
        pairing.0 = false;
        let Some(handle) = candidate else {
            ops_cmd.retire(entity, OperationState::Failed);
            continue;
        };
        post_connect_synced.0 = false;
        match &receipt.0 {
            Ok(sessions) => {
                if let Some(displaced) = active_handle.0.replace(handle.clone()) {
                    ops_cmd.schedule_close(displaced);
                }
                *auth = AuthStage::Paired;
                draft.0.clear();
                notice.0.clear();
                reachable.0 = true;
                post_connect_synced.0 = true;
                ops_cmd
                    .commands
                    .entity(attempt.source)
                    .insert(RefreshDeadline::after(&clock, CatalogRefresh::INTERVAL));
                reconcile.write(ReconcileSessions {
                    source: attempt.source,
                    epoch: attempt.epoch,
                    sessions: sessions.clone(),
                });
                ops_cmd.spawn_post_connect_reads(attempt.source, attempt.epoch, handle);
                ops_cmd.retire(entity, OperationState::Succeeded);
            }
            Err(ApiError::Unauthorized) => {
                ops_cmd.schedule_close(handle);
                ops_cmd.schedule_remove_credentials(attempt.source, attempt.epoch, path.clone());
                *auth = AuthStage::Unpaired;
                notice.0 = match attempt.origin {
                    ConnectionAttemptOrigin::Restore => translate("mobile-error-pairing-expired"),
                    ConnectionAttemptOrigin::Pair => translate("mobile-error-token-rejected"),
                };
                ops_cmd.retire(entity, OperationState::Failed);
            }
            Err(error) => match attempt.origin {
                ConnectionAttemptOrigin::Restore => {
                    if let Some(displaced) = active_handle.0.replace(handle) {
                        ops_cmd.schedule_close(displaced);
                    }
                    *auth = AuthStage::Paired;
                    reachable.0 = false;
                    notice.0 = error.to_string();
                    ops_cmd
                        .commands
                        .entity(attempt.source)
                        .insert(RefreshDeadline::after(&clock, CatalogRefresh::INTERVAL));
                    ops_cmd.retire(entity, OperationState::Failed);
                }
                ConnectionAttemptOrigin::Pair => {
                    if let Some(upgraded) = upgraded {
                        if let Some(displaced) = active_handle.0.replace(handle) {
                            ops_cmd.schedule_close(displaced);
                        }
                        ops_cmd.commands.spawn((
                            Operation::bundle("mobile.credentials.persist")
                                .unwrap()
                                .running(),
                            OperationRetained,
                            super::CredentialPersistOp {
                                source: attempt.source,
                                epoch: attempt.epoch,
                            },
                            crate::client::io::PersistCredentialsJob {
                                path: path.0.clone(),
                                credentials: upgraded.0.clone(),
                            },
                        ));
                        *auth = AuthStage::Paired;
                        draft.0.clear();
                        reachable.0 = false;
                        notice.0 = error.to_string();
                        ops_cmd
                            .commands
                            .entity(attempt.source)
                            .insert(RefreshDeadline::after(&clock, CatalogRefresh::INTERVAL));
                    } else {
                        ops_cmd.schedule_close(handle);
                        *auth = AuthStage::Unpaired;
                        notice.0 = error.to_string();
                    }
                    ops_cmd.retire(entity, OperationState::Failed);
                }
            },
        }
    }
}

fn retire_closed(
    ops: Query<Entity, (With<ConnectionCloseOp>, With<CloseConnectionReceipt>)>,
    mut ops_cmd: ConnectionOps,
) {
    for entity in &ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<CloseConnectionReceipt>();
        ops_cmd.retire(entity, OperationState::Succeeded);
    }
}
