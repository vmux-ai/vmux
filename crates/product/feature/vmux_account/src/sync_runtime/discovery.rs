use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::{Deleted, Record};
use vmux_ecs::{JobWake, Operation, OperationBundle, Revision, Uuid as Id};

use super::inventory::OutboxLoading;
use super::settlement::{PendingSaveConflict, SaveConflict};
use super::{
    Busy, Conflict, Context, DiscoveryDelayed, DiscoveryPause, Enumerated, Outbound, Refresh,
    RemoteProfile, Seed, SentOn, SyncPhase,
};
use crate::cloud::transport::Reply;
use crate::mutations::{RemoteRenameRequest, Target};
use crate::sync::{CheckpointChange, ListRequest, Origin};
use crate::wire::Response;
use crate::{Location, Root};

pub(super) struct DiscoveryPlugin;

impl bevy_app::Plugin for DiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                seed.run_if(any_with_component::<Seed>),
                enumerate.run_if(any_with_component::<Root>),
                receive_list
                    .run_if(any_with_component::<Reading>)
                    .run_if(any_with_component::<Reply>),
                reconcile.run_if(any_with_component::<Incoming>),
            )
                .chain()
                .in_set(SyncPhase::Discovery),
        );
    }
}

#[derive(Component)]
struct PageCursor(Option<Uuid>);

#[derive(Component)]
struct Reading;

#[derive(Component)]
struct Incoming(Record);

fn seed(
    roots: Query<
        '_,
        '_,
        Entity,
        (
            With<Root>,
            With<Seed>,
            Without<OutboxLoading>,
            Without<Refresh>,
        ),
    >,
    context: Context,
    pending: Query<(&ChildOf, &Target, &Origin), With<Outbound>>,
    mutations: Query<
        '_,
        '_,
        (&'static ChildOf, &'static Target),
        (With<Operation>, Without<Outbound>),
    >,
    mut requests: MessageWriter<crate::SyncRequest>,
    mut commands: Commands,
    wake: Option<Res<JobWake>>,
) {
    for root in &roots {
        if mutations.iter().any(|(parent, _)| parent.parent() == root) {
            continue;
        }
        let Some(scope) = context.scope(root) else {
            continue;
        };
        if !context.accepts_scope(root, &scope) {
            continue;
        }
        for profile in &context.profiles {
            let Ok(id) = profile.id.0.parse() else {
                continue;
            };
            let Some((_, _, revision, synced, _)) = context.replica(root, id, &scope.origin) else {
                continue;
            };
            if revision <= synced
                || pending.iter().any(|(parent, target, origin)| {
                    parent.parent() == root && target.0 == id && *origin == scope.origin
                })
            {
                continue;
            }
            requests.write(crate::SyncRequest {
                root,
                operation_id: Uuid::new_v4(),
                account_id: scope.account_id,
                binding_revision: scope.binding_revision,
                profile_id: id,
                enabled: true,
            });
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
        commands.entity(root).remove::<Seed>();
    }
}

fn enumerate(
    roots: Query<
        '_,
        '_,
        (Entity, Option<&'static Enumerated>),
        (With<Root>, Without<DiscoveryDelayed>),
    >,
    context: Context,
    mut requests: MessageWriter<ListRequest>,
    mut commands: Commands,
    reading: Query<(&ChildOf, &Origin), With<Reading>>,
    wake: Option<Res<JobWake>>,
) {
    for (root, previous) in &roots {
        let Some((connection, origin, revision)) = context.connection(root) else {
            if previous.is_some() {
                commands.entity(root).remove::<Enumerated>();
            }
            continue;
        };
        if previous.is_some_and(|previous| previous.0 == connection) {
            continue;
        }
        if reading
            .iter()
            .any(|(parent, current)| parent.parent() == root && *current == origin)
        {
            continue;
        }
        let entity = commands
            .spawn((
                OperationBundle::try_new("account.profile-list").unwrap(),
                Reading,
                origin,
                SentOn {
                    connection,
                    binding_revision: revision,
                },
                PageCursor(None),
                ChildOf(root),
            ))
            .id();
        requests.write(ListRequest {
            entity,
            connection,
            after: None,
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
        commands.entity(root).insert(Enumerated(connection));
    }
}

fn receive_list(
    mut pending: Query<
        '_,
        '_,
        (
            Entity,
            &'static ChildOf,
            &'static Origin,
            &'static SentOn,
            &'static mut PageCursor,
            &'static mut Reply,
        ),
        With<Reading>,
    >,
    context: Context,
    remote: Query<(Entity, &Id, &ChildOf, &Origin, &Revision), With<RemoteProfile>>,
    mut requests: MessageWriter<ListRequest>,
    mut commands: Commands,
    wake: Option<Res<JobWake>>,
    enumerated: Query<&Enumerated, With<Root>>,
) {
    for (entity, parent, origin, sent, mut cursor, mut reply) in &mut pending {
        let root = parent.parent();
        if !context
            .connection(root)
            .is_some_and(|(connection, current, revision)| {
                connection == sent.connection
                    && current == *origin
                    && revision == sent.binding_revision
            })
        {
            if enumerated
                .get(root)
                .is_ok_and(|current| current.0 == sent.connection)
            {
                commands.entity(root).remove::<Enumerated>();
            }
            commands.entity(entity).despawn();
            continue;
        }
        let Some(Ok(Response::Entities { entities, next })) = reply.0.take() else {
            commands.entity(entity).despawn();
            commands
                .entity(root)
                .remove::<Enumerated>()
                .insert(DiscoveryPause {
                    duration: Duration::from_secs(1),
                });
            continue;
        };
        if !super::RemoteProfilePage(&entities).accepts(cursor.0, next, origin.account) {
            commands.entity(entity).despawn();
            commands
                .entity(root)
                .remove::<Enumerated>()
                .insert(DiscoveryPause {
                    duration: Duration::from_secs(1),
                });
            continue;
        }
        for record in entities {
            let name = super::RemoteProfileRecord(&record)
                .name(origin.account)
                .unwrap();
            let existing = remote
                .iter()
                .find(|(_, id, parent, _, _)| {
                    parent.parent() == root && id.0 == record.id.to_string()
                })
                .map(|value| value.0);
            if existing.is_some_and(|entity| {
                remote
                    .get(entity)
                    .is_ok_and(|(_, _, _, previous, revision)| {
                        *previous == *origin && revision.0 > record.revision
                    })
            }) {
                continue;
            }
            let target = match existing {
                Some(entity) => entity,
                None => commands
                    .spawn((RemoteProfile, Id(record.id.to_string()), ChildOf(root)))
                    .id(),
            };
            let mut profile = commands.entity(target);
            profile.insert((Revision(record.revision), origin.clone(), Incoming(record)));
            if let Some(name) = name {
                profile.insert(Name::new(name)).remove::<Deleted>();
            } else {
                profile.insert((Name::new("Deleted profile"), Deleted));
            }
        }
        if let Some(next) = next {
            cursor.0 = Some(next);
            requests.write(ListRequest {
                entity,
                connection: sent.connection,
                after: Some(next),
            });
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
            commands.entity(entity).remove::<Reply>();
        } else {
            commands.entity(entity).despawn();
            commands.entity(root).insert(DiscoveryPause {
                duration: Duration::from_secs(5),
            });
        }
    }
}

fn reconcile(
    incoming: Query<(Entity, &ChildOf, &Origin, &Incoming), With<RemoteProfile>>,
    context: Context,
    mutations: Query<
        '_,
        '_,
        (&'static ChildOf, &'static Target),
        (With<Operation>, Without<Outbound>),
    >,
    pending: Query<
        '_,
        '_,
        (
            Entity,
            &'static ChildOf,
            &'static Target,
            &'static Origin,
            &'static Id,
            Has<Busy>,
        ),
        With<Outbound>,
    >,
    locations: Query<&Location, With<Root>>,
    mut requests: MessageWriter<RemoteRenameRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, origin, record) in &incoming {
        let root = parent.parent();
        let Some(scope) = context.scope(root) else {
            commands.entity(entity).remove::<Incoming>();
            continue;
        };
        if scope.origin != *origin || !context.accepts_scope(root, &scope) {
            commands.entity(entity).remove::<Incoming>();
            continue;
        }
        let Some((_, local_name, local_revision, synced, remote)) =
            context.replica(root, record.0.id, origin)
        else {
            commands.entity(entity).remove::<Incoming>();
            continue;
        };
        if record.0.revision <= remote {
            commands.entity(entity).remove::<Incoming>();
            continue;
        }
        if mutations
            .iter()
            .any(|(parent, target)| parent.parent() == root && target.0 == record.0.id)
            || pending.iter().any(|(_, parent, target, current, _, busy)| {
                parent.parent() == root && target.0 == record.0.id && *current == *origin && busy
            })
        {
            continue;
        }
        if local_revision > synced {
            let Some((outbound, _, _, _, id, _)) =
                pending.iter().find(|(_, parent, target, current, _, _)| {
                    parent.parent() == root && target.0 == record.0.id && **current == *origin
                })
            else {
                commands.entity(root).insert(Refresh);
                continue;
            };
            let Ok(location) = locations.get(root) else {
                continue;
            };
            let Ok(operation) = id.0.parse() else {
                continue;
            };
            let request = SaveConflict {
                data: location.0.clone(),
                origin: origin.clone(),
                operation,
                current: Some(record.0.clone()),
            };
            commands.entity(outbound).insert((
                Busy,
                Conflict(Some(record.0.clone())),
                request,
                PendingSaveConflict,
            ));
        } else {
            let Ok(name) = super::RemoteProfileRecord(&record.0).name(origin.account) else {
                commands.entity(entity).remove::<Incoming>();
                continue;
            };
            let deleted = name.is_none();
            requests.write(RemoteRenameRequest {
                root,
                operation_id: Uuid::new_v4(),
                profile_id: record.0.id,
                name: name.unwrap_or(local_name),
                scope,
                checkpoint: CheckpointChange {
                    remote_revision: record.0.revision,
                    through_local_revision: local_revision,
                    deleted,
                    resolves: None,
                },
            });
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
        }
        commands.entity(entity).remove::<Incoming>();
    }
}
