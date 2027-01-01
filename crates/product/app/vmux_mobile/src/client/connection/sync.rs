use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::MessageWriter;
use bevy_ecs::query::With;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, If, Populated, Query, Res, Single};
use vmux_ecs::time::{Clock, Instant};
use vmux_ecs::{OperationBundle, OperationError, OperationRetained, OperationState};

use super::{
    ActiveConnectionHandle, AuthStage, CatalogAgentsOp, CatalogRefresh, CatalogRefreshOp,
    ConnectionNotice, ConnectionReachable, ConnectionSource, CredentialPersistOp,
    CredentialPersistence, CredentialRemoveOp, CredentialUpgradeOp, PostConnectReadsSynced,
    RefreshDeadline, SourceEpoch, SourceUnauthorized, SpawnPostConnectReads,
};
use crate::client::catalog::{ReconcileAgents, ReconcileSessions};
use crate::client::credentials::CredentialsPath;
use crate::client::io::{
    ApiError, PersistCredentialsJob, PersistCredentialsReceipt, ReadAgentsReceipt, ReadSessionsJob,
    ReadSessionsReceipt, ReadUpgradedCredentialReceipt, RemoveCredentialsReceipt,
};
use crate::client::{DecideSet, MaterializeAdoptSet};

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
                .in_set(MaterializeAdoptSet),
        )
        .add_systems(PreUpdate, schedule_refresh.in_set(DecideSet));
    }
}

fn schedule_refresh(
    If(source): If<
        Single<
            (
                Entity,
                &AuthStage,
                &SourceEpoch,
                Option<&RefreshDeadline>,
                &ActiveConnectionHandle,
            ),
            With<ConnectionSource>,
        >,
    >,
    refreshes: Query<&CatalogRefreshOp, With<OperationRetained>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let (source, auth, epoch, deadline, active_handle) = source.into_inner();
    if *auth != AuthStage::Paired
        || deadline.is_some_and(|deadline| Instant::from(&*clock) < deadline.at)
    {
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
        OperationBundle::named("mobile.catalog.refresh").running(),
        OperationRetained,
        CatalogRefreshOp {
            source,
            epoch: epoch.0,
        },
        ReadSessionsJob { handle },
    ));
}

fn adopt_refresh_sessions(
    mut ops: Populated<(Entity, &CatalogRefreshOp, &ReadSessionsReceipt)>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut ConnectionReachable,
            &mut ConnectionNotice,
            &ActiveConnectionHandle,
            &mut PostConnectReadsSynced,
        ),
        With<ConnectionSource>,
    >,
    clock: Res<Clock>,
    mut reconcile: MessageWriter<ReconcileSessions>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    for (entity, op, receipt) in &mut ops {
        commands
            .entity(entity)
            .remove::<ReadSessionsReceipt>()
            .remove::<OperationRetained>();
        let Ok((epoch, mut reachable, mut notice, active_handle, mut post_connect_synced)) =
            sources.get_mut(op.source)
        else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        commands
            .entity(op.source)
            .insert(RefreshDeadline::from((&*clock, CatalogRefresh::INTERVAL)));
        match &receipt.0 {
            Ok(sessions) => {
                reachable.0 = true;
                notice.0.clear();
                reconcile.write(ReconcileSessions {
                    source: op.source,
                    epoch: op.epoch,
                    sessions: sessions.clone(),
                });
                if !post_connect_synced.0
                    && let Some(handle) = active_handle.0.clone()
                {
                    post_connect_synced.0 = true;
                    commands.trigger(SpawnPostConnectReads {
                        source: op.source,
                        epoch: op.epoch,
                        handle,
                    });
                }
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            Err(ApiError::Unauthorized) => {
                unauthorized.write(SourceUnauthorized {
                    source: op.source,
                    epoch: op.epoch,
                });
                commands.entity(entity).insert(OperationState::Failed);
            }
            Err(error) => {
                reachable.0 = false;
                notice.0 = error.to_string();
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}

fn adopt_agents(
    mut ops: Populated<(Entity, &CatalogAgentsOp, &ReadAgentsReceipt)>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    mut reconcile: MessageWriter<ReconcileAgents>,
    mut commands: Commands,
) {
    for (entity, op, receipt) in &mut ops {
        commands
            .entity(entity)
            .remove::<ReadAgentsReceipt>()
            .remove::<OperationRetained>();
        let Ok(epoch) = sources.get(op.source) else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        if let Ok(agents) = &receipt.0 {
            reconcile.write(ReconcileAgents {
                source: op.source,
                epoch: op.epoch,
                agents: agents.clone(),
            });
            commands.entity(entity).insert(OperationState::Succeeded);
        } else {
            commands.entity(entity).insert(OperationState::Failed);
        }
    }
}

fn adopt_upgraded_credential(
    mut ops: Populated<(Entity, &CredentialUpgradeOp, &ReadUpgradedCredentialReceipt)>,
    sources: Query<(&SourceEpoch, &CredentialsPath), With<ConnectionSource>>,
    mut commands: Commands,
) {
    for (entity, op, receipt) in &mut ops {
        commands
            .entity(entity)
            .remove::<ReadUpgradedCredentialReceipt>()
            .remove::<OperationRetained>();
        let Ok((epoch, path)) = sources.get(op.source) else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        if let Some(credentials) = &receipt.0 {
            commands.spawn((
                OperationBundle::named("mobile.credentials.persist").running(),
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
        commands.entity(entity).insert(OperationState::Succeeded);
    }
}

fn adopt_persisted_credentials(
    mut ops: Populated<(Entity, &CredentialPersistOp, &PersistCredentialsReceipt)>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut CredentialPersistence,
            &mut ConnectionNotice,
        ),
        With<ConnectionSource>,
    >,
    mut commands: Commands,
) {
    for (entity, op, receipt) in &mut ops {
        commands
            .entity(entity)
            .remove::<PersistCredentialsReceipt>()
            .remove::<OperationRetained>();
        let Ok((epoch, mut persistence, mut notice)) = sources.get_mut(op.source) else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        match &receipt.0 {
            Ok(()) => {
                *persistence = CredentialPersistence::Persisted;
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            Err(error) => {
                *persistence = CredentialPersistence::Failed;
                notice.0 = error.clone();
                if let Ok(op_error) = OperationError::try_from(error.clone()) {
                    commands.entity(entity).insert(op_error);
                }
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}

fn adopt_removed_credentials(
    mut ops: Populated<(Entity, &CredentialRemoveOp, &RemoveCredentialsReceipt)>,
    mut sources: Query<
        (
            &SourceEpoch,
            &mut CredentialPersistence,
            &mut ConnectionNotice,
        ),
        With<ConnectionSource>,
    >,
    mut commands: Commands,
) {
    for (entity, op, receipt) in &mut ops {
        commands
            .entity(entity)
            .remove::<RemoveCredentialsReceipt>()
            .remove::<OperationRetained>();
        let Ok((epoch, mut persistence, mut notice)) = sources.get_mut(op.source) else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        if epoch.0 != op.epoch {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        match &receipt.0 {
            Ok(()) => {
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            Err(error) => {
                *persistence = CredentialPersistence::Failed;
                if notice.0.is_empty() {
                    notice.0 = error.clone();
                }
                if let Ok(op_error) = OperationError::try_from(error.clone()) {
                    commands.entity(entity).insert(op_error);
                }
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::component::Component;
    use vmux_transport::{ClientCredential, DeviceId};

    use super::*;
    use crate::client::connection::MobileConnectionPlugin;
    use crate::client::credentials::Credentials;
    use crate::client::io::{
        ConnectionHandle, LoadCredentialsJob, LoadCredentialsReceipt, OpenConnectionJob,
        OpenConnectionReceipt, ReadAgentsJob, ReadUpgradedCredentialJob,
    };
    use crate::client::session::LeaveSession;
    use crate::client::{
        AdmitSet, CollectSet, DecideSet, InvalidateSet, MaterializeAdoptSet, MaterializeCatalogSet,
        MaterializeSet, ProjectSet, SubmitSet,
    };
    use vmux_ecs::time::ClockAdvanced;

    fn pending_jobs<T: Component>(app: &mut App) -> Vec<Entity> {
        let mut query = app.world_mut().query_filtered::<Entity, With<T>>();
        query.iter(app.world()).collect()
    }

    #[test]
    fn offline_restore_runs_post_connect_reads_once_upon_reconnection() {
        let clock = Clock::from(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((
                vmux_ecs::PrimitivesPlugin,
                vmux_ecs::OperationPlugin,
                MobileConnectionPlugin,
            ))
            .add_message::<LeaveSession>()
            .add_message::<ReconcileSessions>()
            .add_message::<ReconcileAgents>()
            .configure_sets(
                PreUpdate,
                (
                    AdmitSet,
                    InvalidateSet,
                    CollectSet,
                    MaterializeSet,
                    DecideSet,
                    SubmitSet,
                    ProjectSet,
                )
                    .chain(),
            )
            .configure_sets(
                PreUpdate,
                (MaterializeAdoptSet, MaterializeCatalogSet)
                    .chain()
                    .in_set(MaterializeSet),
            );
        app.update();

        let credentials = Credentials {
            base_url: "https://mac.example.ts.net".to_string(),
            relay_token: "relay-1".to_string(),
            credential: Some(ClientCredential::Device("device-1".to_string())),
            client_id: DeviceId::from("phone-1"),
            fingerprint: "abcdef".to_string(),
            device: "mac-1".to_string(),
        };
        let load = pending_jobs::<LoadCredentialsJob>(&mut app)[0];
        app.world_mut()
            .entity_mut(load)
            .remove::<LoadCredentialsJob>()
            .insert(LoadCredentialsReceipt(Ok(Some(credentials))));
        app.update();

        let open = pending_jobs::<OpenConnectionJob>(&mut app)[0];
        app.world_mut()
            .entity_mut(open)
            .remove::<OpenConnectionJob>()
            .insert(OpenConnectionReceipt(Ok(ConnectionHandle::fake(10))));
        app.update();

        let initial_read = pending_jobs::<ReadSessionsJob>(&mut app)[0];
        app.world_mut()
            .entity_mut(initial_read)
            .remove::<ReadSessionsJob>()
            .insert(ReadSessionsReceipt(Err(ApiError::Message(
                "offline".to_string(),
            ))));
        app.update();

        let (auth, reachable) = {
            let mut q = app
                .world_mut()
                .query::<(&AuthStage, &ConnectionReachable)>();
            let (auth, reachable) = q.single(app.world()).unwrap();
            (*auth, reachable.0)
        };
        assert_eq!(auth, AuthStage::Paired);
        assert!(!reachable);
        assert!(pending_jobs::<ReadAgentsJob>(&mut app).is_empty());
        assert!(pending_jobs::<ReadUpgradedCredentialJob>(&mut app).is_empty());

        let _ = ClockAdvanced::from((&*clock, CatalogRefresh::INTERVAL));
        app.update();
        let reconnect_read = pending_jobs::<ReadSessionsJob>(&mut app)[0];
        app.world_mut()
            .entity_mut(reconnect_read)
            .remove::<ReadSessionsJob>()
            .insert(ReadSessionsReceipt(Ok(Vec::new())));
        app.update();

        let reachable_now = app
            .world_mut()
            .query::<&ConnectionReachable>()
            .single(app.world())
            .unwrap()
            .0;
        assert!(reachable_now);
        let agents_jobs = pending_jobs::<ReadAgentsJob>(&mut app);
        let upgrade_jobs = pending_jobs::<ReadUpgradedCredentialJob>(&mut app);
        assert_eq!(agents_jobs.len(), 1);
        assert_eq!(upgrade_jobs.len(), 1);

        app.world_mut()
            .entity_mut(agents_jobs[0])
            .remove::<ReadAgentsJob>()
            .insert(ReadAgentsReceipt(Ok(Vec::new())));
        app.world_mut()
            .entity_mut(upgrade_jobs[0])
            .remove::<ReadUpgradedCredentialJob>()
            .insert(ReadUpgradedCredentialReceipt(None));
        app.update();

        let _ = ClockAdvanced::from((&*clock, CatalogRefresh::INTERVAL));
        app.update();
        let next_read = pending_jobs::<ReadSessionsJob>(&mut app)[0];
        app.world_mut()
            .entity_mut(next_read)
            .remove::<ReadSessionsJob>()
            .insert(ReadSessionsReceipt(Ok(Vec::new())));
        app.update();

        assert!(pending_jobs::<ReadAgentsJob>(&mut app).is_empty());
        assert!(pending_jobs::<ReadUpgradedCredentialJob>(&mut app).is_empty());
    }
}
