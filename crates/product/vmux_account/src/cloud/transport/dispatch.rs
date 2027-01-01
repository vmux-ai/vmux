use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::time::{Clock, Deadline};
use vmux_transport::quic::endpoint::Trust;

use super::{
    CloseRequest, LocalCertificate, NativePeer, Open, PollDelay, Reply, RoundTrip, Transport,
};
use crate::connection::{OpenRequest, PollReady, PollRequest, Rejected, SendRequest};
use crate::sync::{ListRequest, UploadRequest};
use crate::wire::Request;
use crate::{Connection, Failure, FailureKind, Set};

pub(super) struct DispatchPlugin;

impl bevy_app::Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (close, open, send, list, upload, delay).in_set(Set::Dispatch),
        );
    }
}

fn close(
    mut requests: PopulatedMessageReader<CloseRequest>,
    peers: Query<(), With<NativePeer>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if peers.contains(request.entity) {
            commands.entity(request.entity).remove::<Transport>();
        }
    }
}

fn open(
    mut requests: PopulatedMessageReader<OpenRequest>,
    active: Query<Option<&LocalCertificate>, With<NativePeer>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(certificate) = active.get(request.entity) else {
            continue;
        };
        let trust = match certificate {
            Some(certificate) => {
                if certificate.authority != request.server.to_string() {
                    commands
                        .entity(request.entity)
                        .insert(Rejected(Failure::from((
                            FailureKind::Storage,
                            "local Account certificate scope changed".into(),
                        ))));
                    continue;
                }
                Trust::Desktop {
                    fingerprint: certificate.fingerprint.clone(),
                }
            }
            None => Trust::Relay,
        };
        let operation = Open {
            trust,
            local_only: certificate.is_some(),
            host: request.server.host.clone(),
            port: request.server.port,
            wake: wake.as_ref().map(|wake| wake.0.clone()),
        };
        commands.entity(request.entity).insert(operation);
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn send(
    mut requests: PopulatedMessageReader<SendRequest>,
    peers: Query<&Transport, With<NativePeer>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(peer) = peers.get(request.entity) else {
            continue;
        };
        let operation = RoundTrip {
            runtime: peer.runtime.clone(),
            connection: peer.connection.clone(),
            request: request.request.clone(),
        };
        commands.entity(request.entity).insert(operation);
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn list(
    mut requests: PopulatedMessageReader<ListRequest>,
    peers: Query<&Transport, With<Connection>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(peer) = peers.get(request.connection) else {
            if let Ok(mut entity) = commands.get_entity(request.entity) {
                entity.insert(Reply(Some(Err("Account connection disappeared".into()))));
            }
            continue;
        };
        let operation = RoundTrip {
            runtime: peer.runtime.clone(),
            connection: peer.connection.clone(),
            request: Request::Profiles {
                after: request.after,
            },
        };
        commands.entity(request.entity).insert(operation);
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn upload(
    mut requests: PopulatedMessageReader<UploadRequest>,
    #[cfg(feature = "profile-sync")] peers: Query<&Transport, With<Connection>>,
    #[cfg(feature = "profile-sync")] wake: Option<Res<JobWake>>,
    #[cfg(feature = "profile-sync")] sessions: Query<
        &crate::sync_runtime::SyncSession,
        With<crate::Root>,
    >,
    #[cfg(feature = "profile-sync")] dispatches: Query<
        crate::sync_runtime::DispatchContext,
        With<crate::sync_runtime::Outbound>,
    >,
    #[cfg(feature = "profile-sync")] profiles: Query<
        crate::sync_runtime::ProfileContext,
        (With<crate::Profile>, Without<crate::mutations::Proposal>),
    >,
    #[cfg(feature = "profile-sync")] selections: Query<
        (&ChildOf, &crate::mutations::Target, &crate::SyncEnabled),
        With<vmux_ecs::Operation>,
    >,
    mut commands: Commands,
) {
    for request in requests.read() {
        #[cfg(not(feature = "profile-sync"))]
        if let Ok(mut entity) = commands.get_entity(request.entity) {
            entity.insert(Reply(Some(Err(
                "Profile synchronization is unavailable".into()
            ))));
        }
        #[cfg(feature = "profile-sync")]
        {
            let permitted = dispatches.get(request.entity).is_ok_and(|pending| {
                let root = pending.parent.parent();
                let change = &request.change;
                let matches = pending.id.0 == change.operation_id.to_string()
                    && pending.target.0 == change.id
                    && pending.base.0 == Some(change.base_revision)
                    && pending.sent.connection == request.connection
                    && pending.deleted == change.name.is_none()
                    && (pending.deleted
                        || pending.name.map(|name| name.as_str()) == change.name.as_deref());
                matches
                    && sessions.get(root).is_ok_and(|session| {
                        session.connection == Some(request.connection)
                            && session.origin == *pending.origin
                            && session.binding_revision == pending.sent.binding_revision
                            && !selections.iter().any(|(parent, target, enabled)| {
                                parent.parent() == root && target.0 == change.id && !enabled.0
                            })
                            && profiles.iter().any(|profile| {
                                profile.id.0 == change.id.to_string()
                                    && profile.enabled.is_some_and(|enabled| enabled.0)
                                    && profile.owner.0 == session.account
                                    && (profile.origin != Some(&session.origin) || !profile.deleted)
                            })
                    })
            });
            if !permitted {
                if let Ok(mut entity) = commands.get_entity(request.entity) {
                    entity.insert(Reply(Some(Err(
                        "Profile synchronization context changed".into()
                    ))));
                }
                continue;
            }
            let Ok(peer) = peers.get(request.connection) else {
                if let Ok(mut entity) = commands.get_entity(request.entity) {
                    entity.insert(Reply(Some(Err("Account connection disappeared".into()))));
                }
                continue;
            };
            let operation = RoundTrip {
                runtime: peer.runtime.clone(),
                connection: peer.connection.clone(),
                request: Request::ChangeProfile(request.change.clone()),
            };
            commands.entity(request.entity).insert(operation);
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
    }
}

fn delay(
    mut requests: PopulatedMessageReader<PollRequest>,
    active: Query<(), With<NativePeer>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if active.contains(request.entity) {
            let mut entity = commands.entity(request.entity);
            entity.remove::<PollReady>();
            if let Some(clock) = clock.as_deref() {
                entity.insert(Deadline::<PollDelay>::from((
                    clock,
                    Duration::from_secs(request.seconds.min(60)),
                )));
            } else {
                entity.insert(PollReady);
            }
        }
    }
}
