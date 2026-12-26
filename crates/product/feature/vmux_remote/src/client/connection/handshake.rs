use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::MessageWriter;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Populated, Query, Res};
use vmux_ecs::time::Clock;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState};
use vmux_ui::i18n::translate;

use super::{
    ActiveConnectionHandle, AuthStage, CatalogRefresh, CloseConnectionRequest, ConnectionAttempt,
    ConnectionAttemptOrigin, ConnectionCloseOp, ConnectionNotice, ConnectionPairing,
    ConnectionReachable, ConnectionSource, CredentialsLoadOp, PairDraft, PostConnectReadsSynced,
    RefreshDeadline, RemoveCredentialsRequest, SourceEpoch, SpawnConnectionAttempt,
    SpawnPostConnectReads,
};
use crate::client::MaterializeAdoptSet;
use crate::client::catalog::ReconcileSessions;
use crate::client::credentials::CredentialsPath;
use crate::client::io::{
    ApiError, CloseConnectionReceipt, LoadCredentialsReceipt, OpenConnectionReceipt,
    ReadSessionsJob, ReadSessionsReceipt, UpgradedPairCredentials,
};

pub(super) struct ConnectionHandshakePlugin;

impl BevyPlugin for ConnectionHandshakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                adopt_loaded_credentials,
                adopt_opened,
                adopt_attempt_success,
                adopt_attempt_failure,
                retire_closed,
            )
                .in_set(MaterializeAdoptSet),
        );
    }
}

fn adopt_loaded_credentials(
    mut ops: Populated<(Entity, &CredentialsLoadOp, &mut LoadCredentialsReceipt)>,
    mut sources: Query<
        (
            &mut SourceEpoch,
            &mut AuthStage,
            &mut PairDraft,
            &mut ConnectionNotice,
        ),
        With<ConnectionSource>,
    >,
    mut commands: Commands,
) {
    for (entity, op, receipt) in &mut ops {
        commands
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
                epoch.0 = epoch.0.wrapping_add(1).max(1);
                commands.trigger(SpawnConnectionAttempt {
                    source: op.source,
                    epoch: epoch.0,
                    origin: ConnectionAttemptOrigin::Restore,
                    credentials: credentials.clone(),
                });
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
    mut ops: Populated<(Entity, &mut ConnectionAttempt, &OpenConnectionReceipt)>,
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
    mut commands: Commands,
) {
    for (entity, mut attempt, receipt) in &mut ops {
        commands.entity(entity).remove::<OpenConnectionReceipt>();
        let Ok((epoch, mut auth, mut pairing, mut notice, path)) = sources.get_mut(attempt.source)
        else {
            if let Ok(handle) = &receipt.0 {
                commands.trigger(CloseConnectionRequest(handle.clone()));
            }
            commands
                .entity(entity)
                .remove::<OperationRetained>()
                .insert(OperationState::Canceled);
            continue;
        };
        if epoch.0 != attempt.epoch {
            if let Ok(handle) = &receipt.0 {
                commands.trigger(CloseConnectionRequest(handle.clone()));
            }
            commands
                .entity(entity)
                .remove::<OperationRetained>()
                .insert(OperationState::Canceled);
            continue;
        }
        match &receipt.0 {
            Ok(handle) => {
                attempt.handle = Some(handle.clone());
                commands.entity(entity).insert(ReadSessionsJob {
                    handle: handle.clone(),
                });
            }
            Err(error) => {
                pairing.0 = false;
                *auth = AuthStage::Unpaired;
                notice.0 = error.to_string();
                if attempt.origin == ConnectionAttemptOrigin::Restore {
                    commands.trigger(RemoveCredentialsRequest {
                        source: attempt.source,
                        epoch: attempt.epoch,
                        path: path.clone(),
                    });
                }
                commands
                    .entity(entity)
                    .remove::<OperationRetained>()
                    .insert(OperationState::Failed);
            }
        }
    }
}

fn adopt_attempt_success(
    mut ops: Populated<(Entity, &mut ConnectionAttempt, &ReadSessionsReceipt)>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut AuthStage,
            &mut PairDraft,
            &mut ConnectionNotice,
            &mut ConnectionReachable,
            &mut PostConnectReadsSynced,
            &mut ConnectionPairing,
            &mut ActiveConnectionHandle,
            &CredentialsPath,
        ),
        With<ConnectionSource>,
    >,
    clock: Res<Clock>,
    mut reconcile: MessageWriter<ReconcileSessions>,
    mut commands: Commands,
) {
    for (entity, mut attempt, receipt) in &mut ops {
        let Ok(sessions) = &receipt.0 else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(ReadSessionsReceipt, UpgradedPairCredentials)>();
        let candidate = attempt.handle.take();
        let source = match sources.get_mut(attempt.source) {
            Ok(source) if source.0.0 == attempt.epoch => source,
            _ => {
                if let Some(handle) = candidate {
                    commands.trigger(CloseConnectionRequest(handle));
                }
                commands
                    .entity(entity)
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
        };
        let (_, mut auth, mut draft, mut notice, mut reach, mut sync, mut pair, mut active, _) =
            source;
        pair.0 = false;
        let Some(handle) = candidate else {
            commands
                .entity(entity)
                .remove::<OperationRetained>()
                .insert(OperationState::Failed);
            continue;
        };
        if let Some(displaced) = active.0.replace(handle.clone()) {
            commands.trigger(CloseConnectionRequest(displaced));
        }
        *auth = AuthStage::Paired;
        draft.0.clear();
        notice.0.clear();
        reach.0 = true;
        sync.0 = true;
        commands
            .entity(attempt.source)
            .insert(RefreshDeadline::after(&clock, CatalogRefresh::INTERVAL));
        reconcile.write(ReconcileSessions {
            source: attempt.source,
            epoch: attempt.epoch,
            sessions: sessions.clone(),
        });
        commands.trigger(SpawnPostConnectReads {
            source: attempt.source,
            epoch: attempt.epoch,
            handle,
        });
        commands
            .entity(entity)
            .remove::<OperationRetained>()
            .insert(OperationState::Succeeded);
    }
}

fn adopt_attempt_failure(
    mut ops: Populated<(
        Entity,
        &mut ConnectionAttempt,
        &ReadSessionsReceipt,
        Option<&UpgradedPairCredentials>,
    )>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut AuthStage,
            &mut PairDraft,
            &mut ConnectionNotice,
            &mut ConnectionReachable,
            &mut PostConnectReadsSynced,
            &mut ConnectionPairing,
            &mut ActiveConnectionHandle,
            &CredentialsPath,
        ),
        With<ConnectionSource>,
    >,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (entity, mut attempt, receipt, upgraded) in &mut ops {
        let Err(error) = &receipt.0 else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(ReadSessionsReceipt, UpgradedPairCredentials)>();
        let candidate = attempt.handle.take();
        let source = match sources.get_mut(attempt.source) {
            Ok(source) if source.0.0 == attempt.epoch => source,
            _ => {
                if let Some(handle) = candidate {
                    commands.trigger(CloseConnectionRequest(handle));
                }
                commands
                    .entity(entity)
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
        };
        let (_, mut auth, mut draft, mut notice, mut reach, mut sync, mut pair, mut active, path) =
            source;
        pair.0 = false;
        sync.0 = false;
        let Some(handle) = candidate else {
            commands
                .entity(entity)
                .remove::<OperationRetained>()
                .insert(OperationState::Failed);
            continue;
        };
        if matches!(error, ApiError::Unauthorized) {
            commands.trigger(CloseConnectionRequest(handle));
            commands.trigger(RemoveCredentialsRequest {
                source: attempt.source,
                epoch: attempt.epoch,
                path: path.clone(),
            });
            *auth = AuthStage::Unpaired;
            notice.0 = match attempt.origin {
                ConnectionAttemptOrigin::Restore => translate("mobile-error-pairing-expired"),
                ConnectionAttemptOrigin::Pair => translate("mobile-error-token-rejected"),
            };
        } else {
            if attempt.origin == ConnectionAttemptOrigin::Restore || upgraded.is_some() {
                if let Some(displaced) = active.0.replace(handle) {
                    commands.trigger(CloseConnectionRequest(displaced));
                }
                if let Some(upgraded) = upgraded {
                    commands.spawn((
                        OperationBundle::try_new("mobile.credentials.persist")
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
                    draft.0.clear();
                }
                *auth = AuthStage::Paired;
                reach.0 = false;
                commands
                    .entity(attempt.source)
                    .insert(RefreshDeadline::after(&clock, CatalogRefresh::INTERVAL));
            } else {
                commands.trigger(CloseConnectionRequest(handle));
                *auth = AuthStage::Unpaired;
            }
            notice.0 = error.to_string();
        }
        commands
            .entity(entity)
            .remove::<OperationRetained>()
            .insert(OperationState::Failed);
    }
}

fn retire_closed(
    ops: Populated<Entity, (With<ConnectionCloseOp>, With<CloseConnectionReceipt>)>,
    mut commands: Commands,
) {
    for entity in &ops {
        commands
            .entity(entity)
            .remove::<CloseConnectionReceipt>()
            .remove::<OperationRetained>()
            .insert(OperationState::Succeeded);
    }
}
