use std::future::IntoFuture;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{
    AgentCommandResult, AgentListAgents, AgentListModels, AgentListTeam, AgentNewChat,
    AgentPayload, AgentRequest, AgentRequestId, AgentSelectModel, AgentSetEffort, SharedFailure,
    SharedResponse,
};
use vmux_api::session::ClientOpId;
use vmux_contract::service::Operations;
use vmux_ecs::{EntityTarget, EntityTargetOps, OperationTarget, Uuid};

use super::remote::{Live, RemoteSet, Response, Waiting};
use super::service::broker::DispatchCommand;
use super::service::runtime::AcpService;
use super::service::task::{Accepted, Joined, JoinedResult, Loan, Output, RemoteNativeTask};

pub(super) struct RemoteBrokerPlugin;

impl Plugin for RemoteBrokerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (collect_claims, collect_broker, collect_release)
                .chain()
                .in_set(RemoteSet::Collect),
        )
        .add_systems(
            Update,
            (
                claim,
                submit::<AgentNewChat>,
                submit::<AgentListModels>,
                submit::<AgentSelectModel>,
                submit::<AgentSetEffort>,
                submit::<AgentListAgents>,
                submit::<AgentListTeam>,
                release,
            )
                .in_set(RemoteSet::Submit),
        )
        .add_systems(
            Update,
            (
                discard::<AgentNewChat>,
                discard::<AgentListModels>,
                discard::<AgentSelectModel>,
                discard::<AgentSetEffort>,
                discard::<AgentListAgents>,
                discard::<AgentListTeam>,
            )
                .in_set(RemoteSet::Clean),
        );
    }
}

#[derive(Component)]
#[component(immutable)]
pub(super) struct Broker<T: Send + Sync + 'static>(pub T);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct NeedsClaim;

#[derive(Component, Clone)]
#[component(storage = "SparseSet")]
pub(super) struct ClaimLease {
    id: ClientOpId,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ClaimIo;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct BrokerIo;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReleaseIo;

fn discard<T: Send + Sync + 'static>(
    requests: Query<
        Entity,
        (
            With<Response>,
            Without<Waiting>,
            Without<ClaimLease>,
            With<Broker<T>>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &requests {
        commands.entity(entity).remove::<Broker<T>>();
    }
}

fn claim(
    requests: Populated<
        (
            Entity,
            &Broker<AgentNewChat>,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
        ),
        (With<NeedsClaim>, Without<Waiting>, Without<Response>),
    >,
    stores: Query<&Operations, With<AcpService>>,
    mut commands: Commands,
) {
    for (entity, request, owner, uuid, loan) in &requests {
        let id = &request.0.client_op_id;
        if id.as_str().trim().is_empty() || id.as_str().len() > 256 {
            commands
                .entity(entity)
                .insert(Response(SharedResponse::Failed(SharedFailure::Invalid)));
            continue;
        }
        let Ok(store) = stores.get(EntityTargetOps(*owner).entity()) else {
            continue;
        };
        let lease = ClaimLease { id: id.clone() };
        let operations = store.clone();
        let store = store.0.clone();
        let id = lease.id.clone();
        let native = commands
            .spawn((
                RemoteNativeTask::from((
                    loan,
                    Accepted {
                        owner: EntityTargetOps(*owner).entity(),
                        uuid: uuid.clone(),
                    },
                    async move { store.claim(id).await },
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert((ClaimIo, lease, operations));
        commands.entity(entity).insert(Waiting(native));
    }
}

fn submit<T>(
    requests: Query<
        (
            Entity,
            &Broker<T>,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
            Option<&ClaimLease>,
            Option<&Operations>,
        ),
        (Without<NeedsClaim>, Without<Waiting>, Without<Response>),
    >,
    services: Query<&AcpService>,
    mut commands: Commands,
) where
    T: vmux_api::AgentRequestContract + serde::Serialize + Send + Sync + 'static,
{
    for (entity, request, owner, uuid, loan, lease, operations) in &requests {
        let Ok(service) = services.get(EntityTargetOps(*owner).entity()) else {
            continue;
        };
        let request = match AgentRequest::try_from(AgentPayload(&request.0)) {
            Ok(request) => request,
            Err(_) => {
                commands
                    .entity(entity)
                    .insert(Response(SharedResponse::Failed(SharedFailure::Invalid)));
                continue;
            }
        };
        let broker = service.broker.clone();
        let native = commands
            .spawn((
                RemoteNativeTask::from((
                    loan,
                    Accepted {
                        owner: EntityTargetOps(*owner).entity(),
                        uuid: uuid.clone(),
                    },
                    DispatchCommand {
                        broker,
                        request_id: AgentRequestId::new(),
                        anchor: None,
                        request,
                    }
                    .into_future(),
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(BrokerIo);
        if let Some(lease) = lease {
            commands.entity(native).insert(lease.clone());
        }
        if let Some(operations) = operations {
            commands.entity(native).insert(operations.clone());
        }
        commands.entity(entity).insert(Waiting(native));
    }
}

fn collect_claims(
    mut native: Populated<
        (
            Entity,
            &mut Output<bool>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
            &ClaimLease,
            &Operations,
            &Loan,
        ),
        With<ClaimIo>,
    >,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target, lease, store, loan) in &mut native {
        let claimed = match JoinedResult::from((&mut *output, joined)).0 {
            Ok(claimed) => claimed,
            Err(_) => {
                live.fail_stale(entity, accepted, target);
                live.commands.entity(entity).despawn();
                continue;
            }
        };
        if let Some(target) = live.accepts(entity, accepted, target) {
            let mut target = live.commands.entity(target);
            target.remove::<Waiting>().remove::<NeedsClaim>();
            if claimed {
                target.insert((lease.clone(), store.clone()));
            } else {
                target.insert(Response(SharedResponse::AlreadyApplied));
            }
        } else if claimed {
            let target = live.matching(entity, accepted, target);
            let store = store.0.clone();
            let id = lease.id.clone();
            let release = live
                .commands
                .spawn(RemoteNativeTask::from((
                    loan,
                    accepted.clone(),
                    async move { store.release(id).await },
                )))
                .id();
            live.commands.entity(release).insert(ReleaseIo);
            if let Some(target) = target {
                live.commands
                    .entity(release)
                    .insert(OperationTarget::new(target));
                live.commands
                    .entity(target)
                    .remove::<(ClaimLease, Operations)>()
                    .insert((
                        Waiting(release),
                        Response(SharedResponse::Failed(SharedFailure::NoDesktop)),
                    ));
            }
        } else {
            live.fail_stale(entity, accepted, target);
        }
        live.commands.entity(entity).despawn();
    }
}

fn collect_broker(
    mut native: Populated<
        (
            Entity,
            &mut Output<Result<AgentCommandResult, String>>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
            Option<&ClaimLease>,
            Option<&Operations>,
            &Loan,
        ),
        With<BrokerIo>,
    >,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target, lease, store, loan) in &mut native {
        let response = match JoinedResult::from((&mut *output, joined)).0 {
            Ok(Ok(AgentCommandResult::Text(json))) => SharedResponse::BrokerJson(json),
            Ok(Ok(AgentCommandResult::Ok)) => SharedResponse::Ok,
            Ok(Ok(AgentCommandResult::Error(message))) => {
                tracing::warn!(%message, "remote quic: the GUI refused a brokered command");
                SharedResponse::Failed(SharedFailure::Invalid)
            }
            _ => SharedResponse::Failed(SharedFailure::NoDesktop),
        };
        if let Some(target) = live.accepts(entity, accepted, target) {
            live.commands
                .entity(target)
                .remove::<Waiting>()
                .insert(Response(response));
        } else {
            let target = live.matching(entity, accepted, target);
            if matches!(response, SharedResponse::Failed(_))
                && let Some(lease) = lease
                && let Some(store) = store
            {
                let store = store.0.clone();
                let id = lease.id.clone();
                let release = live
                    .commands
                    .spawn(RemoteNativeTask::from((
                        loan,
                        accepted.clone(),
                        async move { store.release(id).await },
                    )))
                    .id();
                live.commands.entity(release).insert(ReleaseIo);
                if let Some(target) = target {
                    live.commands
                        .entity(release)
                        .insert(OperationTarget::new(target));
                    live.commands
                        .entity(target)
                        .remove::<(ClaimLease, Operations)>()
                        .insert((
                            Waiting(release),
                            Response(SharedResponse::Failed(SharedFailure::NoDesktop)),
                        ));
                }
            } else if let Some(target) = target {
                live.commands
                    .entity(target)
                    .remove::<Waiting>()
                    .remove::<(ClaimLease, Operations)>()
                    .insert(Response(SharedResponse::Failed(SharedFailure::NoDesktop)));
            }
        }
        live.commands.entity(entity).despawn();
    }
}

fn release(
    operations: Populated<
        (
            Entity,
            &Response,
            &ClaimLease,
            &Operations,
            &EntityTarget<AcpService>,
            &Uuid,
            &Loan,
        ),
        Without<Waiting>,
    >,
    mut commands: Commands,
) {
    for (entity, response, lease, store, owner, uuid, loan) in &operations {
        if !matches!(response.0, SharedResponse::Failed(_)) {
            commands.entity(entity).remove::<(ClaimLease, Operations)>();
            continue;
        }
        let store = store.0.clone();
        let id = lease.id.clone();
        let native = commands
            .spawn((
                RemoteNativeTask::from((
                    loan,
                    Accepted {
                        owner: EntityTargetOps(*owner).entity(),
                        uuid: uuid.clone(),
                    },
                    async move { store.release(id).await },
                )),
                OperationTarget::new(entity),
            ))
            .id();
        commands.entity(native).insert(ReleaseIo);
        commands
            .entity(entity)
            .remove::<(ClaimLease, Operations)>()
            .insert(Waiting(native));
    }
}

fn collect_release(
    mut native: Populated<
        (
            Entity,
            &mut Output<()>,
            &Joined,
            &Accepted,
            Option<&OperationTarget>,
        ),
        With<ReleaseIo>,
    >,
    mut live: Live,
) {
    for (entity, mut output, joined, accepted, target) in &mut native {
        let result = JoinedResult::from((&mut *output, joined)).0;
        if let Some(target) = live.matching(entity, accepted, target) {
            let mut target = live.commands.entity(target);
            target.remove::<Waiting>();
            if result.is_err() {
                target.insert(Response(SharedResponse::Failed(SharedFailure::Internal)));
            }
        }
        live.commands.entity(entity).despawn();
    }
}
