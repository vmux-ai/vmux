use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::not;
use vmux_ecs::Uuid as Id;
use vmux_ecs::time::DeadlineReached;
use vmux_flag::Definition;
use vmux_job::{BlockingTaskFailed, BlockingTaskRunning};

pub(super) use super::settlement_jobs::{
    Acknowledge, AcknowledgeOutcome, PendingAcknowledge, PendingSaveConflict, SaveConflict,
    SaveConflictOutcome, SettlementJobsPlugin,
};
#[cfg(test)]
pub(super) use super::settlement_jobs::{run_acknowledge_for_test, run_save_conflict_for_test};
use super::{
    Attempts, Busy, Context, Delayed, DiscoveryDelayed, DiscoverySyncPause, Enumerated, Outbound,
    Pause, ProfileSyncToggle, Refresh, RemoteDeleted, RemoteRevision, SyncPause, SyncPhase,
    SyncedRevision, TaskOwner, TaskResultFilter,
};
use crate::mutations::{NoUpload, WriteRequest};
use crate::sync::{Origin, Pending};
use crate::{Account, Owner, Profile, Root, Set, SyncEnabled};

pub(super) struct SettlementPlugin;

impl bevy_app::Plugin for SettlementPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SettlementJobsPlugin)
            .add_observer(on_sync_pause)
            .add_observer(on_discovery_pause)
            .add_systems(
                Update,
                define
                    .before(vmux_flag::Set::Accept)
                    .run_if(not(any_with_component::<ProfileSyncToggle>)),
            )
            .add_systems(
                Update,
                outbox
                    .after(Set::Write)
                    .before(Set::Dispatch)
                    .run_if(on_message::<WriteRequest>),
            )
            .add_systems(
                Update,
                (
                    reset
                        .run_if(any_with_component::<Root>)
                        .run_if(any_with_component::<Origin>),
                    receive_ack.run_if(
                        any_with_component::<AcknowledgeOutcome>
                            .or_else(any_with_component::<BlockingTaskFailed<AcknowledgeOutcome>>),
                    ),
                    retry_ack.run_if(any_with_component::<Acknowledge>),
                    receive_conflict
                        .run_if(any_with_component::<SaveConflictOutcome>.or_else(
                            any_with_component::<BlockingTaskFailed<SaveConflictOutcome>>,
                        )),
                    retry_conflict.run_if(any_with_component::<SaveConflict>),
                )
                    .chain()
                    .in_set(SyncPhase::Settlement),
            );
    }
}

fn define(
    providers: Query<Entity, With<vmux_flag::ReleaseProvider>>,
    scopes: Query<Entity, With<vmux_flag::InstallationScope>>,
    sources: Query<
        (Entity, &vmux_feature::manifest::FeatureManifest),
        With<vmux_feature::manifest::FeatureManifestOwner<crate::Feature>>,
    >,
    mut commands: Commands,
) {
    let Ok(provider) = providers.single() else {
        return;
    };
    let Ok(scope) = scopes.single() else {
        return;
    };
    let Ok((source, manifest)) = sources.single() else {
        return;
    };
    let (index, declaration) = manifest
        .flags
        .iter()
        .enumerate()
        .find(|(_, declaration)| declaration.key == crate::PROFILE_SYNC_FLAG)
        .expect("Profile sync declaration");
    commands.spawn((
        ProfileSyncToggle,
        crate::flag_registry::BridgedToggle,
        Definition::bundle(provider, source, index, scope, declaration),
    ));
}

fn outbox(
    mut requests: MessageMutator<WriteRequest>,
    context: Context,
    profiles: Query<(&Id, &Owner, Option<&SyncEnabled>), With<Profile>>,
    accounts: Query<&ChildOf, With<Account>>,
    excluded: Query<(), With<NoUpload>>,
) {
    for request in requests.read() {
        if excluded.contains(request.entity) {
            continue;
        }
        let Some((origin, _)) = context.origin(request.root) else {
            continue;
        };
        let Some(record) = request
            .records
            .iter()
            .find(|record| record.id == request.target_id)
        else {
            continue;
        };
        if !record
            .components
            .iter()
            .any(|component| component.key == "profile")
        {
            continue;
        }
        let enabled = record
            .components
            .iter()
            .find(|component| component.key == "profile_sync")
            .and_then(|component| component.value.as_bool());
        let mut consent = enabled.unwrap_or(false);
        for (id, owner, sync) in &profiles {
            if id.0 == request.target_id.to_string()
                && accounts
                    .get(owner.0)
                    .is_ok_and(|account| account.parent() == request.root)
            {
                consent = enabled.unwrap_or(sync.is_some_and(|sync| sync.0));
            }
        }
        if !consent {
            continue;
        }
        let name = record
            .components
            .iter()
            .find(|component| component.key == "name")
            .and_then(|component| component.value.as_str())
            .map(str::to_string);
        if !record.deleted
            && name
                .as_ref()
                .is_none_or(|name| name.len() > 256 || name.trim().is_empty())
        {
            continue;
        }
        request.outbound = Some(Pending {
            operation_id: request.operation_id,
            profile_id: record.id,
            origin,
            local_revision: record.revision,
            name,
            base_revision: None,
            conflict: None,
            conflicted: false,
        });
    }
}

fn on_sync_pause(trigger: On<DeadlineReached<SyncPause>>, mut commands: Commands) {
    commands.entity(trigger.entity).remove::<Delayed>();
}

fn on_discovery_pause(trigger: On<DeadlineReached<DiscoverySyncPause>>, mut commands: Commands) {
    commands
        .entity(trigger.entity)
        .remove::<(DiscoveryDelayed, Enumerated)>();
}

fn reset(
    roots: Query<Entity, With<Root>>,
    context: Context,
    profiles: Query<(Entity, &Owner, &Origin), With<Profile>>,
    accounts: Query<&ChildOf, With<Account>>,
    mut commands: Commands,
) {
    for root in &roots {
        let current = context.origin(root);
        for (entity, owner, origin) in &profiles {
            if !accounts
                .get(owner.0)
                .is_ok_and(|parent| parent.parent() == root)
                || current
                    .as_ref()
                    .is_some_and(|(current, _)| current == origin)
            {
                continue;
            }
            commands
                .entity(entity)
                .remove::<Origin>()
                .remove::<RemoteRevision>()
                .remove::<SyncedRevision>()
                .remove::<RemoteDeleted>();
        }
        if current.is_none() {
            commands.entity(root).remove::<Origin>();
        }
    }
}

fn receive_ack(
    mut results: Query<
        (
            Entity,
            Option<&mut AcknowledgeOutcome>,
            Option<&BlockingTaskFailed<AcknowledgeOutcome>>,
            &TaskOwner<AcknowledgeOutcome>,
            Option<&ChildOf>,
        ),
        TaskResultFilter<AcknowledgeOutcome>,
    >,
    requests: Query<&Origin, With<Outbound>>,
    attempts: Query<&Attempts>,
    context: Context,
    profiles: Query<(Entity, &Id, &Owner), With<Profile>>,
    accounts: Query<&ChildOf, With<Account>>,
    mut commands: Commands,
) {
    for (entity, outcome, failed, owner, parent) in &mut results {
        if owner.0 != parent.map(ChildOf::parent) {
            commands.entity(entity).remove::<(
                AcknowledgeOutcome,
                BlockingTaskFailed<AcknowledgeOutcome>,
                TaskOwner<AcknowledgeOutcome>,
                PendingAcknowledge,
            )>();
            continue;
        }
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome.0.take().unwrap_or_else(|| Err("consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Ok(checkpoint) = value {
            if let Some(parent) = parent {
                let root = parent.parent();
                if let Ok(request) = requests.get(entity)
                    && context
                        .origin(root)
                        .is_some_and(|(origin, _)| origin == *request)
                {
                    for (profile, id, owner) in &profiles {
                        if id.0 == checkpoint.profile_id.to_string()
                            && accounts
                                .get(owner.0)
                                .is_ok_and(|parent| parent.parent() == root)
                        {
                            let mut profile = commands.entity(profile);
                            profile.insert((
                                request.clone(),
                                RemoteRevision(checkpoint.remote_revision),
                                SyncedRevision(checkpoint.local_revision),
                            ));
                            if checkpoint.deleted {
                                profile.insert(RemoteDeleted);
                            } else {
                                profile.remove::<RemoteDeleted>();
                            }
                        }
                    }
                }
                commands.entity(root).insert(Refresh);
            }
            commands.entity(entity).despawn();
        } else {
            let count = Attempts(
                attempts
                    .get(entity)
                    .map_or(1, |value| value.0.saturating_add(1)),
            );
            let duration = Duration::from(&count);
            commands
                .entity(entity)
                .remove::<(
                    AcknowledgeOutcome,
                    BlockingTaskFailed<AcknowledgeOutcome>,
                    TaskOwner<AcknowledgeOutcome>,
                    PendingAcknowledge,
                )>()
                .insert((Busy, count, Pause { duration }));
        }
    }
}

fn receive_conflict(
    mut results: Query<
        (
            Entity,
            Option<&mut SaveConflictOutcome>,
            Option<&BlockingTaskFailed<SaveConflictOutcome>>,
            &TaskOwner<SaveConflictOutcome>,
            Option<&ChildOf>,
        ),
        TaskResultFilter<SaveConflictOutcome>,
    >,
    attempts: Query<&Attempts>,
    mut commands: Commands,
) {
    for (entity, outcome, failed, owner, parent) in &mut results {
        if owner.0 != parent.map(ChildOf::parent) {
            commands.entity(entity).remove::<(
                SaveConflictOutcome,
                BlockingTaskFailed<SaveConflictOutcome>,
                TaskOwner<SaveConflictOutcome>,
                PendingSaveConflict,
            )>();
            continue;
        }
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome.0.take().unwrap_or_else(|| Err("consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let mut target = commands.entity(entity);
        target.remove::<(
            SaveConflictOutcome,
            BlockingTaskFailed<SaveConflictOutcome>,
            TaskOwner<SaveConflictOutcome>,
            PendingSaveConflict,
        )>();
        if value.is_ok() {
            target
                .remove::<Busy>()
                .remove::<Attempts>()
                .remove::<SaveConflict>();
        } else {
            let count = Attempts(
                attempts
                    .get(entity)
                    .map_or(1, |value| value.0.saturating_add(1)),
            );
            let duration = Duration::from(&count);
            target.insert((Busy, count, Pause { duration }));
        }
    }
}

fn retry_ack(
    pending: Query<
        '_,
        '_,
        Entity,
        (
            With<Acknowledge>,
            With<Busy>,
            Without<PendingAcknowledge>,
            Without<BlockingTaskRunning<AcknowledgeOutcome>>,
            Without<Delayed>,
            Without<Pause>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &pending {
        commands.entity(entity).insert(PendingAcknowledge);
    }
}

fn retry_conflict(
    pending: Query<
        '_,
        '_,
        Entity,
        (
            With<SaveConflict>,
            With<Busy>,
            Without<PendingSaveConflict>,
            Without<BlockingTaskRunning<SaveConflictOutcome>>,
            Without<Delayed>,
            Without<Pause>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &pending {
        commands.entity(entity).insert(PendingSaveConflict);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use uuid::Uuid;
    use vmux_test::TestDriver;

    use super::*;
    use crate::sync_runtime::Outbound;
    use vmux_ecs::time::Deadline;

    fn sync_app() -> App {
        let mut app = App::new();
        TestDriver(&mut app).init_harness(0);
        app.add_plugins((
            vmux_job::JobsPlugin,
            vmux_flag::RuntimePlugin,
            crate::AccountPlugin {
                local: true,
                ..crate::AccountPlugin::core()
            },
            crate::sync_runtime::ProfileSyncPlugin,
        ));
        app
    }

    #[test]
    fn failed_acknowledge_retries_after_sync_pause_deadline() {
        let mut app = sync_app();
        let root = app.world_mut().spawn(Root).id();
        let ack = Acknowledge {
            data: PathBuf::from("/tmp/nonexistent-ack-test"),
            origin: Origin {
                server: "https://sync.example".into(),
                account: Uuid::new_v4(),
            },
            receipt: vmux_ecs::record::Receipt {
                operation_id: Uuid::new_v4(),
                entity_id: Uuid::new_v4(),
                revision: 1,
            },
        };
        let entity = app
            .world_mut()
            .spawn((
                vmux_ecs::OperationBundle::try_new("account.profile-transfer").unwrap(),
                ChildOf(root),
                Outbound,
                Busy,
                ack,
                PendingAcknowledge,
            ))
            .id();
        TestDriver(&mut app)
            .drive_until(Duration::from_secs(5), |world| {
                world.entity(entity).contains::<Delayed>()
            })
            .expect("Acknowledge job did not fail into Delayed backoff");
        assert!(app.world().entity(entity).contains::<Busy>());
        assert!(app.world().entity(entity).contains::<Acknowledge>());
        assert!(app.world().entity(entity).contains::<Delayed>());
        assert!(app.world().entity(entity).contains::<Deadline<SyncPause>>());
        assert!(!app.world().entity(entity).contains::<PendingAcknowledge>());

        TestDriver(&mut app).advance(Duration::from_secs(10));
        assert!(app.world().entity(entity).contains::<PendingAcknowledge>());
    }

    #[test]
    fn discovery_pause_does_not_set_inventory_delayed_and_sync_pause_preserves_enumerated() {
        let mut app = sync_app();
        let connection = app.world_mut().spawn_empty().id();
        let root = app
            .world_mut()
            .spawn((
                Root,
                crate::sync_runtime::DiscoveryPause {
                    duration: Duration::from_secs(5),
                },
            ))
            .id();
        app.update();
        app.world_mut()
            .entity_mut(root)
            .insert(Enumerated(connection));

        assert!(
            app.world()
                .entity(root)
                .contains::<crate::sync_runtime::DiscoveryDelayed>()
        );
        assert!(!app.world().entity(root).contains::<Delayed>());

        app.world_mut().entity_mut(root).insert(Pause {
            duration: Duration::from_secs(1),
        });
        app.update();
        assert!(app.world().entity(root).contains::<Delayed>());

        TestDriver(&mut app).advance(Duration::from_secs(2));
        assert!(!app.world().entity(root).contains::<Delayed>());
        assert!(app.world().entity(root).contains::<Enumerated>());
        assert!(
            app.world()
                .entity(root)
                .contains::<crate::sync_runtime::DiscoveryDelayed>()
        );

        TestDriver(&mut app).advance(Duration::from_secs(4));
        assert!(
            !app.world()
                .entity(root)
                .contains::<crate::sync_runtime::DiscoveryDelayed>()
        );
        assert!(!app.world().entity(root).contains::<Enumerated>());
    }
}
