use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::{Deleted, Record};
use vmux_ecs::{JobWake, Operation, OperationBundle, Revision, Uuid as Id};

use super::inventory::OutboxLoading;
use super::settlement::{PendingSaveConflict, SaveConflict};
use super::{
    Busy, Conflict, DiscoveryDelayed, DiscoveryPause, Enumerated, Outbound, ProfileContext,
    Refresh, RemoteProfile, RemoteProfileRecord, Seed, SentOn, SyncPhase, SyncSession,
};
use crate::cloud::transport::Reply;
use crate::mutations::{Proposal, RemoteRenameRequest, Target};
use crate::sync::{CheckpointChange, ListRequest, Origin};
use crate::wire::Response;
use crate::{Location, Profile, Root, SyncEnabled};

pub(super) struct DiscoveryPlugin;

impl bevy_app::Plugin for DiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (seed, enumerate, receive_list, reconcile)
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
    roots: Populated<
        (Entity, &SyncSession),
        (
            With<Root>,
            With<Seed>,
            Without<OutboxLoading>,
            Without<Refresh>,
        ),
    >,
    profiles: Query<ProfileContext, (With<Profile>, Without<Proposal>)>,
    pending: Query<(&ChildOf, &Target, &Origin), With<Outbound>>,
    mutations: Query<(&ChildOf, &Target), (With<Operation>, Without<Outbound>)>,
    mut requests: MessageWriter<crate::SyncRequest>,
    mut commands: Commands,
    wake: Option<Res<JobWake>>,
) {
    for (root, session) in &roots {
        if mutations.iter().any(|(parent, _)| parent.parent() == root) {
            continue;
        }
        let Some(scope) = session.scope.as_ref() else {
            continue;
        };
        if session.connection.is_none() {
            continue;
        }
        for profile in &profiles {
            if profile.owner.0 != session.account || !profile.enabled.is_some_and(|e| e.0) {
                continue;
            }
            if profile.origin == Some(&scope.origin) && profile.deleted {
                continue;
            }
            let Ok(id) = profile.id.0.parse() else {
                continue;
            };
            let synced = if profile.origin == Some(&scope.origin) {
                profile.synced.map_or(0, |value| value.0)
            } else {
                0
            };
            if profile.revision.0 <= synced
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
    roots: Populated<
        (Entity, Option<&Enumerated>, Option<&SyncSession>),
        (With<Root>, Without<DiscoveryDelayed>),
    >,
    mut requests: MessageWriter<ListRequest>,
    mut commands: Commands,
    reading: Query<(&ChildOf, &Origin), With<Reading>>,
    wake: Option<Res<JobWake>>,
) {
    for (root, previous, session) in &roots {
        let Some((connection, origin, revision)) = session.and_then(|s| {
            s.connection
                .map(|c| (c, s.origin.clone(), s.binding_revision))
        }) else {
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
                OperationBundle::named("account.profile-list"),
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
    mut pending: Populated<
        (
            Entity,
            &ChildOf,
            &Origin,
            &SentOn,
            &mut PageCursor,
            &mut Reply,
        ),
        With<Reading>,
    >,
    roots: Query<(Option<&Enumerated>, Option<&SyncSession>), With<Root>>,
    remote: Query<(Entity, &Id, &ChildOf, &Origin, &Revision), With<RemoteProfile>>,
    mut requests: MessageWriter<ListRequest>,
    mut commands: Commands,
    wake: Option<Res<JobWake>>,
) {
    for (entity, parent, origin, sent, mut cursor, mut reply) in &mut pending {
        let root = parent.parent();
        let (enumerated, session) = roots.get(root).unwrap_or((None, None));
        let valid = session.is_some_and(|s| {
            s.connection == Some(sent.connection)
                && s.origin == *origin
                && s.binding_revision == sent.binding_revision
        });
        if !valid {
            if enumerated.is_some_and(|current| current.0 == sent.connection) {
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
        if !bool::from(super::RemoteProfilePage {
            records: &entities,
            after: cursor.0,
            next,
            scope: origin.account,
        }) {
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
            let Ok(name) = Option::<String>::try_from(RemoteProfileRecord(&record, origin.account))
            else {
                continue;
            };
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
    incoming: Populated<(Entity, &ChildOf, &Origin, &Incoming), With<RemoteProfile>>,
    profiles: Query<ProfileContext, (With<Profile>, Without<Proposal>)>,
    mutations: Query<
        (&ChildOf, &Target, Option<&SyncEnabled>),
        (With<Operation>, Without<Outbound>),
    >,
    pending: Query<(Entity, &ChildOf, &Target, &Origin, &Id, Has<Busy>), With<Outbound>>,
    roots: Query<(&Location, Option<&SyncSession>), With<Root>>,
    mut requests: MessageWriter<RemoteRenameRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, origin, record) in &incoming {
        let root = parent.parent();
        let active = roots.get(root).ok().and_then(|(location, session)| {
            let session = session.filter(|s| s.connection.is_some())?;
            let scope = session.scope.clone().filter(|s| s.origin == *origin)?;
            Some((location, session.account, scope))
        });
        let Some((location, account, scope)) = active else {
            commands.entity(entity).remove::<Incoming>();
            continue;
        };
        let target_id = record.0.id.to_string();
        let deselected = mutations
            .iter()
            .any(|(p, t, e)| p.parent() == root && t.0 == record.0.id && e.is_some_and(|e| !e.0));
        let Some(profile) = (!deselected).then_some(()).and_then(|()| {
            profiles.iter().find(|p| {
                p.id.0 == target_id
                    && p.owner.0 == account
                    && p.enabled.is_some_and(|e| e.0)
                    && (p.origin != Some(origin) || !p.deleted)
            })
        }) else {
            commands.entity(entity).remove::<Incoming>();
            continue;
        };
        let (remote, synced) = if profile.origin == Some(origin) {
            (
                profile.remote.map_or(0, |r| r.0),
                profile.synced.map_or(0, |v| v.0),
            )
        } else {
            (0, 0)
        };
        if record.0.revision <= remote {
            commands.entity(entity).remove::<Incoming>();
            continue;
        }
        if mutations
            .iter()
            .any(|(p, t, _)| p.parent() == root && t.0 == record.0.id)
            || pending.iter().any(|(_, p, t, c, _, busy)| {
                p.parent() == root && t.0 == record.0.id && *c == *origin && busy
            })
        {
            continue;
        }
        if profile.revision.0 > synced {
            let Some((outbound, _, _, _, id, _)) = pending.iter().find(|(_, p, t, c, _, _)| {
                p.parent() == root && t.0 == record.0.id && **c == *origin
            }) else {
                commands.entity(root).insert(Refresh);
                continue;
            };
            let Ok(operation) = id.0.parse() else {
                continue;
            };
            commands.entity(outbound).insert((
                Busy,
                Conflict(Some(record.0.clone())),
                SaveConflict {
                    data: location.0.clone(),
                    origin: origin.clone(),
                    operation,
                    current: Some(record.0.clone()),
                },
                PendingSaveConflict,
            ));
        } else {
            let Ok(name) =
                Option::<String>::try_from(RemoteProfileRecord(&record.0, origin.account))
            else {
                commands.entity(entity).remove::<Incoming>();
                continue;
            };
            let deleted = name.is_none();
            requests.write(RemoteRenameRequest {
                root,
                operation_id: Uuid::new_v4(),
                profile_id: record.0.id,
                name: name.unwrap_or_else(|| profile.name.as_str().into()),
                scope,
                checkpoint: CheckpointChange {
                    remote_revision: record.0.revision,
                    through_local_revision: profile.revision.0,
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
