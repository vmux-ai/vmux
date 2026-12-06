use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::MessageWriter;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use vmux_ecs::time::Clock;
use vmux_ecs::{Operation, OperationError, OperationRetained, OperationState};

use super::{
    ActiveConnectionHandle, AuthStage, CatalogAgentsOp, CatalogRefresh, CatalogRefreshOp,
    ConnectionNotice, ConnectionOps, ConnectionReachable, ConnectionSource, CredentialPersistOp,
    CredentialPersistence, CredentialRemoveOp, CredentialUpgradeOp, RefreshDeadline, SourceEpoch,
    SourceUnauthorized,
};
use crate::client::catalog::{ReconcileAgents, ReconcileSessions};
use crate::client::credentials::CredentialsPath;
use crate::client::io::{
    PersistCredentialsJob, PersistCredentialsReceipt, ReadAgentsReceipt, ReadSessionsJob,
    ReadSessionsReceipt, ReadUpgradedCredentialReceipt, RemoveCredentialsReceipt,
};
use crate::client::{DecideSet, MaterializeSet};
use crate::driver::remote::ApiError;

pub(super) struct ConnectionSyncPlugin;

impl BevyPlugin for ConnectionSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                adopt_refresh_sessions,
                adopt_agents,
                adopt_upgraded_credential,
                adopt_persisted_credentials,
                adopt_removed_credentials,
            )
                .in_set(MaterializeSet),
        )
        .add_systems(PreUpdate, schedule_refresh.in_set(DecideSet));
    }
}

type RefreshSourceQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static AuthStage,
        &'static SourceEpoch,
        Option<&'static RefreshDeadline>,
        &'static ActiveConnectionHandle,
    ),
    With<ConnectionSource>,
>;

fn schedule_refresh(
    sources: RefreshSourceQuery,
    refreshes: Query<&CatalogRefreshOp>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let Ok((source, auth, epoch, deadline, active_handle)) = sources.single() else {
        return;
    };
    if *auth != AuthStage::Paired || deadline.is_some_and(|deadline| !deadline.is_due(&clock)) {
        return;
    }
    if refreshes
        .iter()
        .any(|refresh| refresh.source == source && refresh.epoch == epoch.0)
    {
        return;
    }
    let Some(handle) = active_handle.0.clone() else {
        return;
    };
    commands.spawn((
        Operation::bundle("mobile.catalog.refresh")
            .unwrap()
            .running(),
        OperationRetained,
        CatalogRefreshOp {
            source,
            epoch: epoch.0,
        },
        ReadSessionsJob { handle },
    ));
}

fn adopt_refresh_sessions(
    mut ops: Query<(Entity, &CatalogRefreshOp, &ReadSessionsReceipt)>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut ConnectionReachable,
            &mut ConnectionNotice,
        ),
        With<ConnectionSource>,
    >,
    clock: Res<Clock>,
    mut reconcile: MessageWriter<ReconcileSessions>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut ops_cmd: ConnectionOps,
) {
    for (entity, op, receipt) in &mut ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<ReadSessionsReceipt>();
        let Ok((epoch, mut reachable, mut notice)) = sources.get_mut(op.source) else {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        }
        ops_cmd
            .commands
            .entity(op.source)
            .insert(RefreshDeadline::after(&clock, CatalogRefresh::INTERVAL));
        match &receipt.0 {
            Ok(sessions) => {
                reachable.0 = true;
                notice.0.clear();
                reconcile.write(ReconcileSessions {
                    source: op.source,
                    epoch: op.epoch,
                    sessions: sessions.clone(),
                });
                ops_cmd.retire(entity, OperationState::Succeeded);
            }
            Err(ApiError::Unauthorized) => {
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.epoch,
                });
                ops_cmd.retire(entity, OperationState::Failed);
            }
            Err(error) => {
                reachable.0 = false;
                notice.0 = error.to_string();
                ops_cmd.retire(entity, OperationState::Failed);
            }
        }
    }
}

fn adopt_agents(
    mut ops: Query<(Entity, &CatalogAgentsOp, &ReadAgentsReceipt)>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    mut reconcile: MessageWriter<ReconcileAgents>,
    mut ops_cmd: ConnectionOps,
) {
    for (entity, op, receipt) in &mut ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<ReadAgentsReceipt>();
        let Ok(epoch) = sources.get(op.source) else {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        }
        if let Ok(agents) = &receipt.0 {
            reconcile.write(ReconcileAgents {
                source: op.source,
                epoch: op.epoch,
                agents: agents.clone(),
            });
            ops_cmd.retire(entity, OperationState::Succeeded);
        } else {
            ops_cmd.retire(entity, OperationState::Failed);
        }
    }
}

fn adopt_upgraded_credential(
    mut ops: Query<(Entity, &CredentialUpgradeOp, &ReadUpgradedCredentialReceipt)>,
    sources: Query<(&SourceEpoch, &CredentialsPath), With<ConnectionSource>>,
    mut ops_cmd: ConnectionOps,
) {
    for (entity, op, receipt) in &mut ops {
        ops_cmd
            .commands
            .entity(entity)
            .remove::<ReadUpgradedCredentialReceipt>();
        let Ok((epoch, path)) = sources.get(op.source) else {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        }
        if let Some(credentials) = &receipt.0 {
            ops_cmd.commands.spawn((
                Operation::bundle("mobile.credentials.persist")
                    .unwrap()
                    .running(),
                OperationRetained,
                CredentialPersistOp {
                    source: op.source,
                    epoch: op.epoch,
                },
                PersistCredentialsJob {
                    path: path.0.clone(),
                    credentials: credentials.clone(),
                },
            ));
        }
        ops_cmd.retire(entity, OperationState::Succeeded);
    }
}

fn adopt_persisted_credentials(
    mut ops: Query<(Entity, &CredentialPersistOp, &PersistCredentialsReceipt)>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut CredentialPersistence,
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
            .remove::<PersistCredentialsReceipt>();
        let Ok((epoch, mut persistence, mut notice)) = sources.get_mut(op.source) else {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        }
        match &receipt.0 {
            Ok(()) => {
                *persistence = CredentialPersistence::Persisted;
                ops_cmd.retire(entity, OperationState::Succeeded);
            }
            Err(error) => {
                *persistence = CredentialPersistence::Failed;
                notice.0 = error.clone();
                if let Ok(op_error) = OperationError::new(error.clone()) {
                    ops_cmd.commands.entity(entity).insert(op_error);
                }
                ops_cmd.retire(entity, OperationState::Failed);
            }
        }
    }
}

fn adopt_removed_credentials(
    mut ops: Query<(Entity, &CredentialRemoveOp, &RemoveCredentialsReceipt)>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut CredentialPersistence,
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
            .remove::<RemoveCredentialsReceipt>();
        let Ok((epoch, mut persistence, mut notice)) = sources.get_mut(op.source) else {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            ops_cmd.retire(entity, OperationState::Canceled);
            continue;
        }
        match &receipt.0 {
            Ok(()) => {
                ops_cmd.retire(entity, OperationState::Succeeded);
            }
            Err(error) => {
                *persistence = CredentialPersistence::Failed;
                if notice.0.is_empty() {
                    notice.0 = error.clone();
                }
                if let Ok(op_error) = OperationError::new(error.clone()) {
                    ops_cmd.commands.entity(entity).insert(op_error);
                }
                ops_cmd.retire(entity, OperationState::Failed);
            }
        }
    }
}
