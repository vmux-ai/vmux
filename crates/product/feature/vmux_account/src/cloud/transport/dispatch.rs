use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::time::{Clock, Deadline};
use vmux_job::JobRequest;
use vmux_transport::quic::endpoint::Trust;

use super::{
    CloseRequest, LocalCertificate, NativePeer, Open, PollDelay, Reply, RoundTrip, Transport,
};
use crate::connection::{OpenRequest, PollReady, PollRequest, Rejected, SendRequest};
use crate::sync::{ListRequest, UploadRequest};
use crate::wire::Request;
use crate::{Connection, Failure, Set};

pub(super) struct DispatchPlugin;

impl bevy_app::Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                close.run_if(on_message::<CloseRequest>),
                open.run_if(on_message::<OpenRequest>),
                send.run_if(on_message::<SendRequest>),
                list.run_if(on_message::<ListRequest>),
                upload.run_if(on_message::<UploadRequest>),
                delay.run_if(on_message::<PollRequest>),
            )
                .in_set(Set::Dispatch),
        );
    }
}

fn close(
    mut requests: MessageReader<CloseRequest>,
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
    mut requests: MessageReader<OpenRequest>,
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
                        .insert(Rejected(Failure::storage(
                            "local Account certificate scope changed".into(),
                        )));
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
        commands
            .entity(request.entity)
            .insert((operation.clone(), JobRequest(operation)));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn send(
    mut requests: MessageReader<SendRequest>,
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
        commands
            .entity(request.entity)
            .insert((operation.clone(), JobRequest(operation)));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn list(
    mut requests: MessageReader<ListRequest>,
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
        commands
            .entity(request.entity)
            .insert((operation.clone(), JobRequest(operation)));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn upload(
    mut requests: MessageReader<UploadRequest>,
    #[cfg(feature = "profile-sync")] peers: Query<&Transport, With<Connection>>,
    #[cfg(feature = "profile-sync")] wake: Option<Res<JobWake>>,
    #[cfg(feature = "profile-sync")] context: crate::sync_runtime::Context,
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
            if !context.permits(request.entity, request.connection, &request.change) {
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
            commands
                .entity(request.entity)
                .insert((operation.clone(), JobRequest(operation)));
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
    }
}

fn delay(
    mut requests: MessageReader<PollRequest>,
    active: Query<(), With<NativePeer>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if active.contains(request.entity) {
            let mut entity = commands.entity(request.entity);
            entity.remove::<PollReady>();
            if let Some(clock) = clock.as_deref() {
                entity.insert(Deadline::<PollDelay>::after(
                    clock,
                    Duration::from_secs(request.seconds.min(60)),
                ));
            } else {
                entity.insert(PollReady);
            }
        }
    }
}
